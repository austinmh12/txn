//! Import page: read a CSV file by path, choose how to read it (header,
//! rows to skip) and which columns hold what, load its rows, fix or remove
//! the rows that can't be read, choose a default account, answer for rows
//! still missing an account, then import.
//!
//! The unfinished import is kept in a [`DraftStore`] after every change and
//! restored at launch; Esc offers to save a copy of it as CSV or discard it.
//! Ctrl+E opens Export transactions ([`ExportDialog`]), with or without a
//! file loaded.

use std::path::Path;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use txn_core::bulk::{AmountRule, rows_renamed};
use txn_core::import::{
    Answer, ColumnMap, CsvOptions, CsvTable, Field, ImportDraft, ImportError, ImportSession,
    RowForm, import_exported, read_csv,
};
use txn_core::import_profiles::{ImportProfile, ImportProfileDraft, find_profile};
use txn_core::messages::{self, capitalise, filled_from_history, plural};
use txn_core::{Snapshot, Transaction, names_match};

use crate::command::{Command, Outcome};
use crate::draft::DraftStore;
use crate::fields::handle_autocomplete_key;
use crate::pages::export::{ExportDialog, ExportKey};
use crate::pages::move_selection;
use crate::pages::rename::{RenameDialog, RenameKey};
use crate::reaction::{Confirm, Reaction};
use crate::text::{edit_text, is_plain};

/// Records shown in the file preview of the mapping step.
pub const PREVIEW_ROWS: usize = 5;
/// Error for a non-digit typed into the Skip rows box.
pub const SKIP_ERROR: &str = "Skip rows takes a whole number, e.g. 2";

/// The focused part of the Import page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ImportFocus {
    /// The file path box.
    #[default]
    Path,
    /// The import profile picker: ←→ pick, Enter use it, `d` delete it.
    Profile,
    /// The "First row is a header" check box.
    Header,
    /// The Skip rows box.
    Skip,
    /// The column mapping: ↑↓ pick a field, ←→ its column.
    Columns,
    /// The Load rows button.
    LoadRows,
    /// The rows that can't be read: pick one to fix or remove.
    BadRows,
    /// The default account box.
    Default,
    /// The answer box for the current missing account.
    Answer,
    /// The possible transfers: ↑↓ pick, Enter/k keep one transfer, b keep
    /// both, a keep one for all.
    Transfers,
    /// The preview rows: pick one to edit.
    Rows,
    /// The Import button.
    Import,
}

/// Which row the row editor changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowTarget {
    /// A readable row, by index in [`ImportSession::rows`].
    Row(usize),
    /// A row that can't be read, by index in [`ImportSession::bad_rows`].
    Bad(usize),
}

/// The dialog editing one import row, or fixing one that can't be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowEditor {
    /// The row being edited.
    pub target: RowTarget,
    /// The row's values as typed.
    pub form: RowForm,
    /// Focused field.
    pub focus: Field,
    /// Highlighted suggestion of the focused name field.
    pub suggestion: usize,
}

impl RowEditor {
    /// The text of `field`.
    pub fn value(&self, field: Field) -> &str {
        match field {
            Field::Date => &self.form.date,
            Field::Description => &self.form.memo,
            Field::Amount => &self.form.amount,
            Field::Category => &self.form.category,
            Field::From => &self.form.from,
            Field::To => &self.form.to,
        }
    }

    fn step(&mut self, forward: bool) {
        let all = Field::ALL;
        let at = all.iter().position(|f| *f == self.focus).unwrap_or(0);
        let next = if forward {
            (at + 1) % all.len()
        } else {
            (at + all.len() - 1) % all.len()
        };
        self.focus = all[next];
        self.suggestion = 0;
    }

    /// Handles a key: typing edits, Tab/Shift-Tab move, Enter accepts a
    /// suggestion or moves on (saving on the last field), Ctrl+S saves,
    /// Esc cancels. Returns `Some(true)` to save, `Some(false)` to cancel.
    fn handle_key(&mut self, key: &KeyEvent, data: &Snapshot) -> Option<bool> {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('s') {
            return Some(true);
        }
        match key.code {
            KeyCode::Esc => return Some(false),
            KeyCode::Tab => {
                self.step(true);
                return None;
            }
            KeyCode::BackTab => {
                self.step(false);
                return None;
            }
            _ => {}
        }
        let consumed = match self.focus {
            Field::Date => edit_text(&mut self.form.date, key),
            Field::Description => edit_text(&mut self.form.memo, key),
            Field::Amount => edit_text(&mut self.form.amount, key),
            Field::Category => handle_autocomplete_key(
                &mut self.form.category,
                &mut self.suggestion,
                &data.categories,
                key,
            ),
            Field::From => handle_autocomplete_key(
                &mut self.form.from,
                &mut self.suggestion,
                &data.accounts,
                key,
            ),
            Field::To => handle_autocomplete_key(
                &mut self.form.to,
                &mut self.suggestion,
                &data.accounts,
                key,
            ),
        };
        if !consumed && key.code == KeyCode::Enter {
            if self.focus == Field::To {
                return Some(true);
            }
            self.step(true);
        }
        None
    }
}

/// The loaded file and how it is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    /// The path the file was loaded from, as typed.
    pub name: String,
    /// The file's text.
    pub source: String,
    /// Header and skip options.
    pub options: CsvOptions,
    /// Which column fills each field.
    pub columns: ColumnMap,
    /// The file read with [`SourceFile::options`]; `None` if that failed
    /// (the page's problems say why).
    pub table: Option<CsvTable>,
}

impl SourceFile {
    /// Re-reads [`SourceFile::source`] with the current options.
    fn reread(&mut self) -> Result<(), ImportError> {
        match read_csv(&self.source, &self.options) {
            Ok(table) => {
                self.table = Some(table);
                Ok(())
            }
            Err(error) => {
                self.table = None;
                Err(error)
            }
        }
    }

    /// The name of every column (empty when the file can't be read).
    pub fn column_names(&self) -> Vec<String> {
        self.table
            .as_ref()
            .map(CsvTable::column_names)
            .unwrap_or_default()
    }

    fn column_count(&self) -> usize {
        self.table.as_ref().map_or(0, CsvTable::column_count)
    }
}

/// A change to how the file is read, which discards the loaded rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Load the file at this path instead.
    File(String),
    /// Turn "First row is a header" on or off.
    Header(bool),
    /// Skip this many records after the header.
    Skip(usize),
    /// Map a field to a column (`None` unmaps it).
    Column(Field, Option<usize>),
    /// Read the file with the named import profile (`None`: stop using
    /// one; the file stays as it is read now).
    Profile(Option<String>),
    /// Read the rows again.
    Reload,
}

/// A yes/no question asked by the Import page itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageConfirm {
    /// Apply a change that reloads the rows, losing row edits.
    Change(Change),
    /// Remove this bad row (index in [`ImportSession::bad_rows`]).
    RemoveBadRow(usize),
}

/// The prompt shown by Esc while a file is loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClosePrompt {
    /// Save a copy (`s`), discard (`d`) or cancel (Esc).
    Choose,
    /// Typing the path of the copy.
    SaveAs(String),
}

/// State of the Import page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportPage {
    /// Path typed by the user.
    pub path: String,
    /// The loaded file, once read.
    pub file: Option<SourceFile>,
    /// The Skip rows box as typed; blank means 0.
    pub skip_text: String,
    /// Index in [`Field::ALL`] of the field picked in the column mapping.
    pub column_index: usize,
    /// The loaded rows and the choices made so far.
    pub session: Option<ImportSession>,
    /// Default account typed by the user.
    pub default_account: String,
    /// Account typed for the current question.
    pub answer: String,
    /// Highlighted autocomplete suggestion of the focused account box.
    pub suggestion: usize,
    /// Why the file cannot be read or imported: a summary, then one line
    /// per row.
    pub problems: Vec<String>,
    /// Focused part.
    pub focus: ImportFocus,
    /// First preview row shown.
    pub scroll: usize,
    /// Highlighted preview row while the rows have focus.
    pub selected: usize,
    /// Highlighted bad row.
    pub bad_selected: usize,
    /// Highlighted possible transfer.
    pub transfer_selected: usize,
    /// Open row editor.
    pub row_editor: Option<RowEditor>,
    /// Open description rename dialog (Ctrl+R).
    pub rename: Option<RenameDialog>,
    /// Pending yes/no question.
    pub confirm: Option<PageConfirm>,
    /// Open close prompt (Esc).
    pub close: Option<ClosePrompt>,
    /// Open Export transactions dialog (Ctrl+E).
    pub export: Option<ExportDialog>,
    /// Where the unfinished import is kept; `None` to keep nothing.
    pub drafts: Option<DraftStore>,
    /// The draft as last written to [`ImportPage::drafts`].
    saved: Option<ImportDraft>,
    /// The user's transactions, to fill blank accounts and categories from
    /// (see [`ImportPage::set_history`]).
    history: Vec<Transaction>,
    /// Whether [`ImportPage::set_history`] has run since launch, so a
    /// restored draft is reported once the data first arrives.
    history_set: bool,
    /// Which descriptions only match another with the same amount (the
    /// user's setting, see [`ImportPage::set_amount_rule`]).
    amount_rule: AmountRule,
    /// The user's import profiles (see [`ImportPage::set_profiles`]).
    profiles: Vec<ImportProfile>,
    /// Highlighted entry of the profile picker: 0 is "No profile", then
    /// the profiles in order.
    pub profile_cursor: usize,
    /// Name of the profile in use: it reads every file loaded from now on.
    pub picked: Option<String>,
    /// The "Save as profile" name box (Ctrl+P), while open.
    pub save_profile: Option<String>,
}

impl ImportPage {
    /// The rule set by [`ImportPage::set_amount_rule`].
    #[cfg(test)]
    pub const fn amount_rule(&self) -> &AmountRule {
        &self.amount_rule
    }

    /// Uses `rule` (built from the user's settings) for the loaded session
    /// and every session loaded or restored later. Call it whenever the
    /// settings load or change.
    pub fn set_amount_rule(&mut self, rule: &AmountRule) {
        if self.amount_rule == *rule {
            return;
        }
        self.amount_rule = rule.clone();
        if let Some(session) = &mut self.session {
            session.set_amount_rule(rule.clone());
        }
    }

    /// Remembers the user's current `transactions` and gives them to the
    /// loaded session, so blank accounts and categories are filled from
    /// earlier transactions. Call it after every sync or reload.
    ///
    /// Returns the status to show when this is the first data since launch
    /// and a restored draft got accounts from history.
    pub fn set_history(&mut self, transactions: &[Transaction]) -> Option<String> {
        self.history = transactions.to_vec();
        let first = !std::mem::replace(&mut self.history_set, true);
        let session = self.session.as_mut()?;
        session.set_history(&self.history);
        if first {
            filled_from_history(session.history_filled_count())
        } else {
            None
        }
    }

    /// Keeps the user's import profiles (call it after every sync or
    /// reload). A picked profile that is gone is no longer used.
    pub fn set_profiles(&mut self, profiles: &[ImportProfile]) {
        self.profiles = profiles.to_vec();
        if let Some(name) = &self.picked
            && find_profile(&self.profiles, name).is_none()
        {
            self.picked = None;
        }
        self.profile_cursor = self.picked_index();
    }

    /// The user's import profiles.
    pub fn profiles(&self) -> &[ImportProfile] {
        &self.profiles
    }

    /// The profile under the picker's cursor; `None` for "No profile".
    pub fn highlighted_profile(&self) -> Option<&ImportProfile> {
        self.profile_cursor
            .checked_sub(1)
            .and_then(|i| self.profiles.get(i))
    }

    /// The picker position of the profile in use (0 for none).
    fn picked_index(&self) -> usize {
        self.picked
            .as_deref()
            .and_then(|name| {
                self.profiles
                    .iter()
                    .position(|p| names_match(&p.name, name))
            })
            .map_or(0, |i| i + 1)
    }

    /// After the server saved a profile: closes the name box and uses it.
    pub fn profile_saved(&mut self, outcome: &Outcome) {
        if let Outcome::ImportProfileSaved(saved) = outcome {
            self.save_profile = None;
            self.picked = Some(saved.profile.name.clone());
            self.profile_cursor = self.picked_index();
        }
    }

    /// The focusable parts, in Tab order.
    pub fn focusable(&self) -> Vec<ImportFocus> {
        let mut parts = vec![ImportFocus::Path];
        if self.file.is_none() {
            return parts;
        }
        parts.extend([
            ImportFocus::Profile,
            ImportFocus::Header,
            ImportFocus::Skip,
            ImportFocus::Columns,
            ImportFocus::LoadRows,
        ]);
        let Some(session) = &self.session else {
            return parts;
        };
        if !session.bad_rows().is_empty() {
            parts.push(ImportFocus::BadRows);
        }
        parts.push(ImportFocus::Default);
        if session.next_question().is_some() {
            parts.push(ImportFocus::Answer);
        }
        if !session.transfer_offers().is_empty() {
            parts.push(ImportFocus::Transfers);
        }
        parts.extend([ImportFocus::Rows, ImportFocus::Import]);
        parts
    }

    /// The field picked in the column mapping.
    pub fn column_field(&self) -> Field {
        Field::ALL[self.column_index.min(Field::ALL.len() - 1)]
    }

    /// The unfinished import as a draft; `None` without a file.
    pub fn draft(&self) -> Option<ImportDraft> {
        let file = self.file.as_ref()?;
        Some(ImportDraft::new(
            &file.name,
            &file.source,
            file.options,
            file.columns,
            self.session.clone(),
        ))
    }

    /// Keeps the unfinished import in `store` from now on, first restoring
    /// the one saved there. Returns the status message: what was restored
    /// (`Ok(None)` if nothing), or why the saved draft couldn't be (it is
    /// moved aside so it doesn't fail again).
    pub fn attach_drafts(&mut self, store: DraftStore) -> Result<Option<String>, String> {
        let result = match store.load() {
            Ok(None) => Ok(None),
            Ok(Some(draft)) => {
                let message = draft.restored_message();
                self.restore(&draft);
                self.saved = Some(draft);
                Ok(Some(message))
            }
            Err(error) => Err(store.restore_failed(&error)),
        };
        self.drafts = Some(store);
        result
    }

    /// Puts the page back to the state `draft` describes.
    fn restore(&mut self, draft: &ImportDraft) {
        let mut file = SourceFile {
            name: draft.file_name.clone(),
            source: draft.source.clone(),
            options: draft.options,
            columns: draft.columns,
            table: None,
        };
        self.problems = file
            .reread()
            .err()
            .map(|e| problems(&e))
            .unwrap_or_default();
        self.path.clone_from(&file.name);
        self.skip_text = skip_text(file.options.skip_rows);
        self.file = Some(file);
        self.session.clone_from(&draft.session);
        // History isn't saved in a draft.
        if let Some(session) = &mut self.session {
            session.set_amount_rule(self.amount_rule.clone());
            session.set_history(&self.history);
        }
        self.default_account = self
            .session
            .as_ref()
            .map(|s| s.default_account().to_owned())
            .unwrap_or_default();
        self.focus = self.rows_focus();
    }

    /// Writes the draft if it changed since last written, or deletes it
    /// once there is no file.
    fn sync_draft(&mut self) -> Result<(), String> {
        let Some(store) = &self.drafts else {
            return Ok(());
        };
        let current = self.draft();
        if current == self.saved {
            return Ok(());
        }
        let written = match &current {
            Some(draft) => store.save(draft),
            None => store.delete(),
        };
        written.map_err(|e| format!("Could not keep a copy of the unfinished import: {e}"))?;
        self.saved = current;
        Ok(())
    }

    /// Reads the file at `path`; on failure the current file stays.
    pub fn load_file(&mut self, path: &str) -> Reaction {
        let path = path.trim();
        match std::fs::read_to_string(path) {
            Ok(text) => self.load_text(path, &text),
            Err(error) => {
                self.problems = vec![format!("Could not read \"{path}\": {error}")];
                Reaction::Handled
            }
        }
    }

    /// Reads CSV `text` (from the file `name`) with the default options and
    /// detected columns, ready for choosing columns; or lists its problems,
    /// keeping the current file. With a profile picked, the file is read
    /// its way and the rows loaded (the reaction says how that went).
    pub fn load_text(&mut self, name: &str, text: &str) -> Reaction {
        let options = CsvOptions::default();
        match read_csv(text, &options) {
            Ok(table) => {
                self.reset_rows_view();
                self.file = Some(SourceFile {
                    name: name.to_owned(),
                    source: text.to_owned(),
                    options,
                    columns: table.detect_columns(),
                    table: Some(table),
                });
                self.session = None;
                self.skip_text.clear();
                self.column_index = 0;
                self.problems.clear();
                self.focus = ImportFocus::Columns;
                match self.picked.clone() {
                    Some(profile) => self.use_profile(Some(profile)),
                    None => Reaction::Handled,
                }
            }
            Err(error) => {
                self.problems = problems(&error);
                Reaction::Handled
            }
        }
    }

    /// Reads the file with the profile `name` (options, columns fitted to
    /// the file, default account) and loads the rows when its columns are
    /// all there; `None` stops using a profile.
    fn use_profile(&mut self, name: Option<String>) -> Reaction {
        let profile = name.and_then(|name| find_profile(&self.profiles, &name).cloned());
        self.picked = profile.as_ref().map(|p| p.name.clone());
        self.profile_cursor = self.picked_index();
        let Some(profile) = profile else {
            return Reaction::Handled;
        };
        if self.file.is_none() {
            return Reaction::Handled;
        }
        self.skip_text = skip_text(profile.options.skip_rows);
        self.default_account.clone_from(&profile.default_account);
        self.session = None;
        self.reset_rows_view();
        let Some(file) = &mut self.file else {
            return Reaction::Handled;
        };
        file.options = profile.options;
        let read = file.reread();
        if let Err(error) = read {
            self.problems = problems(&error);
            self.focus = ImportFocus::Columns;
            return Reaction::Error(capitalise(&error.to_string()));
        }
        let (columns, fits) = profile.columns_for(file.column_count());
        file.columns = columns;
        let applied = profile.applied_message(&file.name, fits);
        self.problems.clear();
        if !fits {
            self.focus = ImportFocus::Columns;
            return Reaction::Error(applied);
        }
        match self.load_rows() {
            Reaction::Notice(loaded) => Reaction::Notice(format!("{applied}. {loaded}")),
            other => other,
        }
    }

    /// Reads the file's records through the column mapping into a new
    /// session, replacing any loaded rows.
    pub fn load_rows(&mut self) -> Reaction {
        let Some(file) = &self.file else {
            return Reaction::Error("Choose a CSV file first".to_owned());
        };
        let Some(table) = &file.table else {
            let why = self.problems.first().cloned();
            return Reaction::Error(why.unwrap_or_else(|| "The file can't be read".to_owned()));
        };
        match table.session(&file.columns) {
            Ok(mut session) => {
                session.set_default_account(&self.default_account);
                session.set_amount_rule(self.amount_rule.clone());
                session.set_history(&self.history);
                let message = loaded_message(&session);
                self.session = Some(session);
                self.reset_rows_view();
                self.problems.clear();
                self.focus = self.rows_focus();
                Reaction::Notice(message)
            }
            Err(error) => {
                self.session = None;
                self.problems = problems(&error);
                Reaction::Error(capitalise(&error.to_string()))
            }
        }
    }

    /// Where to go once rows are loaded: the bad rows if any, else the
    /// default account; the column mapping without rows.
    fn rows_focus(&self) -> ImportFocus {
        match &self.session {
            None => ImportFocus::Columns,
            Some(session) if session.bad_rows().is_empty() => ImportFocus::Default,
            Some(_) => ImportFocus::BadRows,
        }
    }

    fn reset_rows_view(&mut self) {
        self.scroll = 0;
        self.selected = 0;
        self.bad_selected = 0;
        self.transfer_selected = 0;
        self.row_editor = None;
        self.rename = None;
        self.answer.clear();
        self.suggestion = 0;
    }

    /// Back to an empty page, keeping the path, the default account, the
    /// draft store and the profiles (and which one is in use).
    fn reset(&mut self) {
        *self = Self {
            path: std::mem::take(&mut self.path),
            default_account: std::mem::take(&mut self.default_account),
            drafts: self.drafts.take(),
            saved: self.saved.take(),
            profiles: std::mem::take(&mut self.profiles),
            profile_cursor: self.profile_cursor,
            picked: self.picked.take(),
            ..Self::default()
        };
    }

    /// Clears the import after it was saved to the store, deleting its
    /// draft.
    ///
    /// # Errors
    ///
    /// Why the draft could not be deleted.
    pub fn imported(&mut self) -> Result<(), String> {
        self.reset();
        self.sync_draft()
    }

    /// Handles a key, then keeps the draft up to date.
    ///
    /// Tab/Shift-Tab move between parts; Enter loads the file, toggles the
    /// header, applies Skip rows, loads the rows, opens a row, uses the
    /// typed account or imports; ←→ change the picked field's column; Ctrl+L
    /// loads the rows; Ctrl+K skips the current row and Ctrl+A skips all
    /// (using descriptions as accounts); Ctrl+R renames descriptions;
    /// Ctrl+S imports; Ctrl+E exports transactions; `d` removes a bad row;
    /// Esc offers to save a copy or
    /// discard the import.
    pub fn handle_key(&mut self, key: &KeyEvent, data: &Snapshot) -> Reaction {
        let reaction = self.route_key(key, data);
        match self.sync_draft() {
            Err(message) if !matches!(reaction, Reaction::Run(_) | Reaction::Error(_)) => {
                Reaction::Error(message)
            }
            _ => reaction,
        }
    }

    fn route_key(&mut self, key: &KeyEvent, data: &Snapshot) -> Reaction {
        if let Some(reaction) = self.handle_dialog_key(key, data) {
            return reaction;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Tab => return self.move_focus(true),
            KeyCode::BackTab => return self.move_focus(false),
            KeyCode::Esc if self.file.is_some() => {
                self.close = Some(ClosePrompt::Choose);
                return Reaction::Handled;
            }
            KeyCode::Char('s') if ctrl => return self.import(data),
            KeyCode::Char('e') if ctrl => {
                self.export = Some(ExportDialog::default());
                return Reaction::Handled;
            }
            KeyCode::Char('l') if ctrl => return self.request(Change::Reload),
            KeyCode::Char('p') if ctrl && self.file.is_some() => {
                self.save_profile = Some(self.picked.clone().unwrap_or_default());
                return Reaction::Handled;
            }
            KeyCode::Char('r') if ctrl => {
                if self.session.is_some() {
                    self.rename = Some(RenameDialog::default());
                }
                return Reaction::Handled;
            }
            KeyCode::Char('k') if ctrl => return self.answer_current(Answer::Memo),
            KeyCode::Char('a') if ctrl => {
                if let Some(session) = &mut self.session {
                    session.skip_all();
                    self.answer.clear();
                    self.after_answer();
                }
                return Reaction::Handled;
            }
            _ => {}
        }
        if let Some(reaction) = self.handle_focus_key(key, data) {
            return reaction;
        }
        let rows = self.session.as_ref().map_or(0, |s| s.rows().len());
        if self.session.is_some() && move_selection(&mut self.scroll, rows, key) {
            return Reaction::Handled;
        }
        Reaction::Ignored
    }

    /// Keys for the focused part; `None` when it doesn't use the key.
    fn handle_focus_key(&mut self, key: &KeyEvent, data: &Snapshot) -> Option<Reaction> {
        let enter = key.code == KeyCode::Enter && is_plain(key);
        match self.focus {
            ImportFocus::Path => {
                if enter {
                    let path = self.path.trim().to_owned();
                    return Some(self.request(Change::File(path)));
                }
                return edit_text(&mut self.path, key).then_some(Reaction::Handled);
            }
            ImportFocus::Profile => return self.profile_key(key),
            ImportFocus::Header => {
                if enter || (key.code == KeyCode::Char(' ') && is_plain(key)) {
                    let on = self.file.as_ref().is_some_and(|f| f.options.has_header);
                    return Some(self.request(Change::Header(!on)));
                }
            }
            ImportFocus::Skip => return self.skip_key(key),
            ImportFocus::Columns => return self.columns_key(key),
            ImportFocus::LoadRows => {
                if enter {
                    return Some(self.request(Change::Reload));
                }
            }
            ImportFocus::BadRows => return self.bad_rows_key(key),
            ImportFocus::Transfers => return self.transfers_key(key),
            ImportFocus::Default => {
                if handle_autocomplete_key(
                    &mut self.default_account,
                    &mut self.suggestion,
                    &data.accounts,
                    key,
                ) {
                    if let Some(session) = &mut self.session {
                        session.set_default_account(&self.default_account);
                    }
                    return Some(Reaction::Handled);
                }
                if key.code == KeyCode::Enter {
                    return Some(self.move_focus(true));
                }
            }
            ImportFocus::Answer => {
                if handle_autocomplete_key(
                    &mut self.answer,
                    &mut self.suggestion,
                    &data.accounts,
                    key,
                ) {
                    return Some(Reaction::Handled);
                }
                if key.code == KeyCode::Enter {
                    let typed = Answer::Account(self.answer.clone());
                    return Some(self.answer_current(typed));
                }
            }
            ImportFocus::Rows => {
                let rows = self.session.as_ref().map_or(0, |s| s.rows().len());
                if move_selection(&mut self.selected, rows, key) {
                    return Some(Reaction::Handled);
                }
                if matches!(key.code, KeyCode::Enter | KeyCode::Char('e')) && is_plain(key) {
                    self.open_row_editor();
                    return Some(Reaction::Handled);
                }
            }
            ImportFocus::Import => {
                if key.code == KeyCode::Enter {
                    return Some(self.import(data));
                }
            }
        }
        None
    }

    /// The profile picker: ←→ pick, Enter reads the file with it, `d` or
    /// Delete deletes it (asking first).
    fn profile_key(&mut self, key: &KeyEvent) -> Option<Reaction> {
        let count = self.profiles.len() + 1;
        match key.code {
            KeyCode::Left => self.profile_cursor = (self.profile_cursor + count - 1) % count,
            KeyCode::Right => self.profile_cursor = (self.profile_cursor + 1) % count,
            KeyCode::Enter => {
                let name = self.highlighted_profile().map(|p| p.name.clone());
                return Some(self.request(Change::Profile(name)));
            }
            KeyCode::Char('d') | KeyCode::Delete if is_plain(key) => {
                let profile = self.highlighted_profile()?.clone();
                return Some(Reaction::Confirm(Confirm {
                    message: messages::confirm_delete_profile(&profile.name),
                    command: Command::DeleteImportProfile(profile),
                }));
            }
            _ => return None,
        }
        Some(Reaction::Handled)
    }

    /// The "Save as profile" name box: typing edits, Enter saves the
    /// current options, columns and default account under the name (asking
    /// before replacing one), Esc closes.
    fn save_profile_key(&mut self, key: &KeyEvent) -> Reaction {
        let Some(name) = &mut self.save_profile else {
            return Reaction::Handled;
        };
        match key.code {
            KeyCode::Esc => {
                self.save_profile = None;
                Reaction::Handled
            }
            KeyCode::Enter => {
                let Some(file) = &self.file else {
                    return Reaction::Handled;
                };
                let draft = ImportProfileDraft::new(
                    name,
                    file.options,
                    file.columns,
                    &self.default_account,
                );
                if let Err(error) = draft.validate() {
                    return Reaction::Error(error.to_string());
                }
                match draft.replace_prompt(&self.profiles) {
                    Some(message) => Reaction::Confirm(Confirm {
                        message,
                        command: Command::SaveImportProfile(draft),
                    }),
                    None => Reaction::Run(Command::SaveImportProfile(draft)),
                }
            }
            _ => {
                edit_text(name, key);
                Reaction::Handled
            }
        }
    }

    /// The Skip rows box: digits only. Without loaded rows the value
    /// applies as typed; with rows, Enter asks before applying it.
    fn skip_key(&mut self, key: &KeyEvent) -> Option<Reaction> {
        match key.code {
            KeyCode::Char(c) if is_plain(key) && !c.is_ascii_digit() => {
                return Some(Reaction::Error(SKIP_ERROR.to_owned()));
            }
            KeyCode::Char(c) if is_plain(key) => {
                if parse_skip(&format!("{}{c}", self.skip_text)).is_none() {
                    return Some(Reaction::Error("That's too many rows to skip".to_owned()));
                }
            }
            KeyCode::Enter => {
                return Some(match self.pending_skip() {
                    Some(skip) if self.session.is_some() => self.request(Change::Skip(skip)),
                    _ => self.move_focus(true),
                });
            }
            _ => {}
        }
        if !edit_text(&mut self.skip_text, key) {
            return None;
        }
        if self.session.is_none()
            && let Some(skip) = self.pending_skip()
        {
            return Some(self.apply(Change::Skip(skip)));
        }
        Some(Reaction::Handled)
    }

    /// The typed Skip rows value when it differs from the one in use.
    pub fn pending_skip(&self) -> Option<usize> {
        let typed = parse_skip(&self.skip_text)?;
        let current = self.file.as_ref().map_or(0, |f| f.options.skip_rows);
        (typed != current).then_some(typed)
    }

    /// The column mapping: ↑↓ pick a field, ←→ change its column, Enter
    /// loads the rows.
    fn columns_key(&mut self, key: &KeyEvent) -> Option<Reaction> {
        let last = Field::ALL.len() - 1;
        match key.code {
            KeyCode::Up => self.column_index = self.column_index.saturating_sub(1),
            KeyCode::Down => self.column_index = (self.column_index + 1).min(last),
            KeyCode::Left | KeyCode::Right => {
                let file = self.file.as_ref()?;
                let field = self.column_field();
                let current = file.columns.get(field);
                let next = cycle_column(
                    current,
                    file.column_count(),
                    field.is_required(),
                    key.code == KeyCode::Right,
                );
                if next == current {
                    return Some(Reaction::Handled);
                }
                return Some(self.request(Change::Column(field, next)));
            }
            KeyCode::Enter => return Some(self.request(Change::Reload)),
            _ => return None,
        }
        Some(Reaction::Handled)
    }

    /// The bad rows list: ↑↓ pick, Enter/`e` fix, `d`/Delete remove.
    fn bad_rows_key(&mut self, key: &KeyEvent) -> Option<Reaction> {
        let count = self.session.as_ref().map_or(0, |s| s.bad_rows().len());
        if move_selection(&mut self.bad_selected, count, key) {
            return Some(Reaction::Handled);
        }
        if self.bad_selected >= count {
            return None;
        }
        match key.code {
            KeyCode::Enter | KeyCode::Char('e') if is_plain(key) => self.open_bad_row_editor(),
            KeyCode::Char('d') | KeyCode::Delete if is_plain(key) => {
                self.confirm = Some(PageConfirm::RemoveBadRow(self.bad_selected));
            }
            _ => return None,
        }
        Some(Reaction::Handled)
    }

    /// Keys of the possible transfers list.
    fn transfers_key(&mut self, key: &KeyEvent) -> Option<Reaction> {
        let session = self.session.as_mut()?;
        let offers = session.transfer_offers();
        if move_selection(&mut self.transfer_selected, offers.len(), key) {
            return Some(Reaction::Handled);
        }
        if !is_plain(key) {
            return None;
        }
        if key.code == KeyCode::Char('a') {
            let kept = session.keep_all_transfers();
            return Some(Reaction::Notice(messages::transfers_kept(kept)));
        }
        let offer = offers.get(self.transfer_selected)?;
        let reaction = match key.code {
            KeyCode::Enter | KeyCode::Char('k') => {
                session.keep_one_transfer(offer.key);
                Reaction::Notice(messages::transfer_kept(
                    &offer.from_account,
                    &offer.to_account,
                ))
            }
            KeyCode::Char('b') | KeyCode::Delete => {
                session.keep_both(offer.key);
                Reaction::Notice(messages::BOTH_KEPT.to_owned())
            }
            _ => return None,
        };
        let left = session.transfer_offers().len();
        self.transfer_selected = self.transfer_selected.min(left.saturating_sub(1));
        if left == 0 {
            self.focus = ImportFocus::Rows;
        }
        Some(reaction)
    }

    /// Applies `change` now, or asks first when it would discard loaded
    /// rows.
    fn request(&mut self, change: Change) -> Reaction {
        // Dropping the profile changes nothing already read.
        if self.session.is_some() && change != Change::Profile(None) {
            self.confirm = Some(PageConfirm::Change(change));
            return Reaction::Handled;
        }
        self.apply(change)
    }

    /// Applies `change`, reading the rows again if they were loaded.
    fn apply(&mut self, change: Change) -> Reaction {
        let reload = self.session.is_some();
        match change {
            Change::File(path) => return self.load_file(&path),
            Change::Profile(name) => return self.use_profile(name),
            _ => {}
        }
        let Some(file) = &mut self.file else {
            return Reaction::Error("Choose a CSV file first".to_owned());
        };
        let read = match change {
            Change::File(_) | Change::Profile(_) => return Reaction::Handled,
            Change::Reload => return self.load_rows(),
            Change::Header(on) => {
                file.options.has_header = on;
                let read = file.reread();
                if on && let Some(table) = &file.table {
                    file.columns = table.detect_columns();
                }
                read
            }
            Change::Skip(skip) => {
                file.options.skip_rows = skip;
                file.reread()
            }
            Change::Column(field, column) => {
                file.columns.set(field, column);
                Ok(())
            }
        };
        if let Err(error) = read {
            self.session = None;
            self.reset_rows_view();
            self.problems = problems(&error);
            self.focus = ImportFocus::Columns;
            return Reaction::Error(capitalise(&error.to_string()));
        }
        self.problems.clear();
        if reload {
            return self.load_rows();
        }
        Reaction::Handled
    }

    /// The question of [`ImportPage::confirm`], if one is pending.
    pub fn confirm_message(&self) -> Option<String> {
        Some(match self.confirm.as_ref()? {
            PageConfirm::Change(Change::File(path)) => format!(
                "Load \"{path}\" instead? The rows loaded now, with your fixes, edits and answers, will be lost."
            ),
            PageConfirm::Change(Change::Profile(Some(name))) => format!(
                "Read the file with profile \"{name}\"? Your fixes, edits and answers will be lost."
            ),
            PageConfirm::Change(_) => {
                "Reload the rows? Your fixes, edits and answers will be lost.".to_owned()
            }
            PageConfirm::RemoveBadRow(index) => {
                let line = self.bad_line(*index).unwrap_or_default();
                format!("Remove row {line} from the import?")
            }
        })
    }

    fn bad_line(&self, index: usize) -> Option<usize> {
        self.session.as_ref()?.bad_rows().get(index).map(|b| b.line)
    }

    /// `y` does what [`ImportPage::confirm`] asks; any other key cancels.
    fn answer_confirm(&mut self, key: &KeyEvent) -> Reaction {
        let Some(confirm) = self.confirm.take() else {
            return Reaction::Handled;
        };
        if !matches!(key.code, KeyCode::Char('y' | 'Y')) {
            if matches!(confirm, PageConfirm::Change(Change::Skip(_))) {
                self.reset_skip_text();
            }
            return Reaction::Handled;
        }
        match confirm {
            PageConfirm::Change(change) => self.apply(change),
            PageConfirm::RemoveBadRow(index) => self.remove_bad_row(index),
        }
    }

    fn reset_skip_text(&mut self) {
        self.skip_text = skip_text(self.file.as_ref().map_or(0, |f| f.options.skip_rows));
    }

    fn remove_bad_row(&mut self, index: usize) -> Reaction {
        let Some(line) = self.bad_line(index) else {
            return Reaction::Handled;
        };
        if let Some(session) = &mut self.session {
            session.remove_bad_row(index);
        }
        self.after_bad_row_change();
        Reaction::Notice(format!("Removed row {line} from the import"))
    }

    /// Keeps the bad row selection in range, moving on once none are left.
    fn after_bad_row_change(&mut self) {
        let count = self.session.as_ref().map_or(0, |s| s.bad_rows().len());
        self.bad_selected = self.bad_selected.min(count.saturating_sub(1));
        if count == 0 && self.focus == ImportFocus::BadRows {
            self.focus = ImportFocus::Default;
        }
    }

    /// Gives every row matching the rename dialog's pattern its new
    /// description, closing the dialog; or says why it can't.
    fn rename_rows(&mut self) -> Reaction {
        let (Some(dialog), Some(session)) = (&self.rename, &mut self.session) else {
            return Reaction::Handled;
        };
        match session.rename_memos(&dialog.rename) {
            Ok(changed) => {
                let message = rows_renamed(changed, &dialog.rename.description);
                self.rename = None;
                Reaction::Notice(message)
            }
            Err(error) => Reaction::Error(capitalise(&error.to_string())),
        }
    }

    /// Opens the row editor on the highlighted preview row.
    pub fn open_row_editor(&mut self) {
        let Some(session) = &self.session else {
            return;
        };
        if self.selected < session.rows().len() {
            self.row_editor = Some(RowEditor {
                target: RowTarget::Row(self.selected),
                form: session.row_form(self.selected),
                focus: Field::Date,
                suggestion: 0,
            });
        }
    }

    /// Opens the row editor on the highlighted bad row, on its first
    /// problem field.
    pub fn open_bad_row_editor(&mut self) {
        let Some(bad) = self
            .session
            .as_ref()
            .and_then(|s| s.bad_rows().get(self.bad_selected))
        else {
            return;
        };
        self.row_editor = Some(RowEditor {
            target: RowTarget::Bad(self.bad_selected),
            form: bad.form.clone(),
            focus: bad.problems.first().map_or(Field::Date, |p| p.field),
            suggestion: 0,
        });
    }

    fn save_row(&mut self) -> Reaction {
        let (Some(editor), Some(session)) = (&self.row_editor, &mut self.session) else {
            return Reaction::Handled;
        };
        match editor.target {
            RowTarget::Row(index) => match session.edit_row(index, &editor.form) {
                Ok(()) => {
                    self.row_editor = None;
                    self.problems.clear();
                    Reaction::Handled
                }
                Err(error) => Reaction::Error(error.to_string()),
            },
            RowTarget::Bad(index) => {
                let line = session.bad_rows().get(index).map_or(0, |b| b.line);
                match session.fix_bad_row(index, &editor.form) {
                    Ok(_) => {
                        self.row_editor = None;
                        self.problems.clear();
                        self.after_bad_row_change();
                        Reaction::Notice(format!("Row {line} fixed"))
                    }
                    Err(problems) => {
                        let messages: Vec<String> =
                            problems.into_iter().map(|p| p.message).collect();
                        Reaction::Error(format!("Row {line}: {}", messages.join("; ")))
                    }
                }
            }
        }
    }

    /// Keys for an open confirmation, close prompt, export dialog, rename
    /// dialog or row editor; `None` when none is open.
    fn handle_dialog_key(&mut self, key: &KeyEvent, data: &Snapshot) -> Option<Reaction> {
        if self.confirm.is_some() {
            return Some(self.answer_confirm(key));
        }
        if self.save_profile.is_some() {
            return Some(self.save_profile_key(key));
        }
        if let Some(dialog) = &mut self.export {
            return Some(match dialog.handle_key(key, &data.transactions) {
                ExportKey::Handled => Reaction::Handled,
                ExportKey::Cancel => {
                    self.export = None;
                    Reaction::Handled
                }
                ExportKey::Error(message) => Reaction::Error(message),
                ExportKey::Exported(message) => {
                    self.export = None;
                    Reaction::Notice(message)
                }
            });
        }
        if self.close.is_some() {
            return Some(self.close_key(key));
        }
        if let Some(dialog) = &mut self.rename {
            return Some(match dialog.handle_key(key) {
                RenameKey::Handled => Reaction::Handled,
                RenameKey::Ignored => Reaction::Ignored,
                RenameKey::Cancel => {
                    self.rename = None;
                    Reaction::Handled
                }
                RenameKey::Submit => self.rename_rows(),
            });
        }
        if let Some(editor) = &mut self.row_editor {
            return Some(match editor.handle_key(key, data) {
                None => Reaction::Handled,
                Some(false) => {
                    self.row_editor = None;
                    Reaction::Handled
                }
                Some(true) => self.save_row(),
            });
        }
        None
    }

    /// The close prompt: `s` saves a copy, `d` discards, Esc cancels; while
    /// typing the copy's path, Enter saves and Esc goes back.
    fn close_key(&mut self, key: &KeyEvent) -> Reaction {
        match &mut self.close {
            None => Reaction::Handled,
            Some(ClosePrompt::Choose) => match key.code {
                KeyCode::Char('s' | 'S') => {
                    let name = self.file.as_ref().map_or("import.csv", |f| f.name.as_str());
                    self.close = Some(ClosePrompt::SaveAs(copy_path(name)));
                    Reaction::Handled
                }
                KeyCode::Char('d' | 'D') => {
                    self.reset();
                    Reaction::Notice("Discarded the unfinished import".to_owned())
                }
                KeyCode::Esc => {
                    self.close = None;
                    Reaction::Handled
                }
                _ => Reaction::Handled,
            },
            Some(ClosePrompt::SaveAs(text)) => match key.code {
                KeyCode::Enter => self.save_copy(),
                KeyCode::Esc => {
                    self.close = Some(ClosePrompt::Choose);
                    Reaction::Handled
                }
                _ => {
                    edit_text(text, key);
                    Reaction::Handled
                }
            },
        }
    }

    /// Writes the unfinished import to the path typed in the close prompt:
    /// the rows as they stand, or the original text before rows are
    /// loaded. Then clears the import.
    fn save_copy(&mut self) -> Reaction {
        let (Some(ClosePrompt::SaveAs(target)), Some(file)) = (&self.close, &self.file) else {
            return Reaction::Handled;
        };
        let target = target.trim();
        if target.is_empty() {
            return Reaction::Error("Type a file path for the copy".to_owned());
        }
        let (text, rows) = match &self.session {
            Some(session) => (
                session.to_csv(),
                session.rows().len() + session.bad_rows().len(),
            ),
            None => (
                file.source.clone(),
                file.table.as_ref().map_or(0, |t| t.records().len()),
            ),
        };
        if let Err(error) = std::fs::write(target, text) {
            return Reaction::Error(format!("Could not save \"{target}\": {error}"));
        }
        let name = Path::new(target)
            .file_name()
            .map_or_else(|| target.to_owned(), |n| n.to_string_lossy().into_owned());
        self.reset();
        Reaction::Notice(import_exported(rows, &name))
    }

    fn move_focus(&mut self, forward: bool) -> Reaction {
        if self.focus == ImportFocus::Skip && self.session.is_some() {
            // Unapplied Skip rows would misdescribe the loaded rows.
            self.reset_skip_text();
        }
        let parts = self.focusable();
        let at = parts.iter().position(|p| *p == self.focus).unwrap_or(0);
        let next = if forward {
            (at + 1) % parts.len()
        } else {
            (at + parts.len() - 1) % parts.len()
        };
        self.focus = parts[next];
        self.suggestion = 0;
        Reaction::Handled
    }

    fn answer_current(&mut self, answer: Answer) -> Reaction {
        let Some(session) = &mut self.session else {
            return Reaction::Handled;
        };
        let Some((index, side)) = session.next_question() else {
            return Reaction::Handled;
        };
        if let Err(error) = session.answer(index, side, answer) {
            return Reaction::Error(capitalise(&error.to_string()));
        }
        self.answer.clear();
        self.after_answer();
        Reaction::Handled
    }

    /// Moves on to the Import button once nothing is left to answer.
    fn after_answer(&mut self) {
        self.suggestion = 0;
        let done = self
            .session
            .as_ref()
            .is_some_and(|s| s.next_question().is_none());
        if done && self.focus == ImportFocus::Answer {
            self.focus = ImportFocus::Import;
        }
    }

    fn import(&mut self, data: &Snapshot) -> Reaction {
        let Some(file) = &self.file else {
            return Reaction::Error("Choose a CSV file first".to_owned());
        };
        let Some(session) = &self.session else {
            return Reaction::Error("Load the rows first".to_owned());
        };
        match session.plan(&data.transactions) {
            Ok(plan) => {
                self.problems.clear();
                Reaction::Run(Command::ImportTransactions {
                    batch: plan.batch.with_file_name(&file.name),
                    duplicates: plan.duplicates,
                })
            }
            Err(error) => {
                self.problems = problems(&error);
                Reaction::Error(capitalise(&error.to_string()))
            }
        }
    }
}

/// The column after (`forward`) or before `current` among `count` columns,
/// wrapping; optional fields also offer no column. A field without a
/// column starts from the first or last choice.
pub fn cycle_column(
    current: Option<usize>,
    count: usize,
    required: bool,
    forward: bool,
) -> Option<usize> {
    let choices: Vec<Option<usize>> = (!required)
        .then_some(None)
        .into_iter()
        .chain((0..count).map(Some))
        .collect();
    let Some(last) = choices.len().checked_sub(1) else {
        return current;
    };
    let next = match choices.iter().position(|c| *c == current) {
        Some(at) if forward => (at + 1) % choices.len(),
        Some(at) => (at + last) % choices.len(),
        None if forward => 0,
        None => last,
    };
    choices[next]
}

/// The Skip rows box value: blank is 0; `None` unless digits that fit.
fn parse_skip(text: &str) -> Option<usize> {
    if text.is_empty() {
        return Some(0);
    }
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// The Skip rows box text for `skip`: blank for 0.
fn skip_text(skip: usize) -> String {
    if skip == 0 {
        String::new()
    } else {
        skip.to_string()
    }
}

/// The suggested path for a copy of the unfinished import of `original`:
/// `bank (unfinished).csv` beside it.
pub fn copy_path(original: &str) -> String {
    let original = Path::new(original);
    let stem = original
        .file_stem()
        .map_or_else(|| "import".into(), |s| s.to_string_lossy());
    let name = format!("{stem} (unfinished).csv");
    match original.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join(name).display().to_string(),
        _ => name,
    }
}

/// Status after loading rows: `Loaded 3 rows; 1 needs fixing`, then
/// `. Filled 2 accounts from earlier transactions` when history helped.
fn loaded_message(session: &ImportSession) -> String {
    let bad = session.bad_rows().len();
    let loaded = format!("Loaded {}", plural(session.rows().len() + bad, "row"));
    let loaded = match bad {
        0 => loaded,
        1 => format!("{loaded}; 1 needs fixing"),
        _ => format!("{loaded}; {bad} need fixing"),
    };
    let loaded = match filled_from_history(session.history_filled_count()) {
        Some(filled) => format!("{loaded}. {filled}"),
        None => loaded,
    };
    match messages::transfers_found(session.open_transfer_count()) {
        Some(found) => format!("{loaded}. {found}"),
        None => loaded,
    }
}

/// The error as lines: the summary, then each problem row.
fn problems(error: &ImportError) -> Vec<String> {
    std::iter::once(capitalise(&error.to_string()))
        .chain(error.rows().iter().map(ToString::to_string))
        .collect()
}

#[cfg(test)]
mod tests {
    use txn_core::import::{Filled, Side};

    use super::*;
    use crate::test_support::{ch, ctrl, data, key};

    const BANK: &str = "Date,Description,Amount,Balance\n\
        11/3/2026,STARBUCKS,-5.40,100.00\n\
        11/4/2026,PAYROLL,1500.00,1600.00\n";

    /// One readable row and one with a bad date (line 3).
    const ONE_BAD: &str = "Date,Description,Amount\n\
        11/3/2026,STARBUCKS,-5.40\n\
        soon,PAYROLL,1500\n";

    fn press(page: &mut ImportPage, key_event: KeyEvent) -> Reaction {
        page.handle_key(&key_event, &data())
    }

    fn typed(page: &mut ImportPage, text: &str) {
        for c in text.chars() {
            press(page, ch(c));
        }
    }

    /// `text` loaded as `bank.csv`, still on the mapping step.
    fn mapping(text: &str) -> ImportPage {
        let mut page = ImportPage::default();
        page.load_text("bank.csv", text);
        page
    }

    /// `text` loaded with its rows read.
    fn rows_of(text: &str) -> ImportPage {
        let mut page = mapping(text);
        page.load_rows();
        page
    }

    fn loaded() -> ImportPage {
        rows_of(BANK)
    }

    fn with_default() -> ImportPage {
        let mut page = loaded();
        page.focus = ImportFocus::Default;
        typed(&mut page, "Checking");
        page
    }

    /// A Starbucks purchase from Checking, to fill the file's blank side.
    fn starbucks_history() -> Vec<Transaction> {
        let checking = crate::test_support::account(1, "Empower Checking", true);
        let shop = crate::test_support::account(9, "Starbucks", false);
        vec![crate::test_support::transaction(
            50,
            crate::test_support::date(2026, 10, 1),
            "STARBUCKS",
            540,
            &checking,
            &shop,
        )]
    }

    fn row_count(page: &ImportPage) -> Option<usize> {
        page.session.as_ref().map(|s| s.rows().len())
    }

    fn bad_count(page: &ImportPage) -> Option<usize> {
        page.session.as_ref().map(|s| s.bad_rows().len())
    }

    fn file(page: &ImportPage) -> &SourceFile {
        page.file.as_ref().unwrap()
    }

    mod loading {
        use super::*;

        #[test]
        fn starts_on_the_path_box() {
            assert_eq!(ImportPage::default().focus, ImportFocus::Path);
        }

        #[test]
        fn typing_edits_the_path() {
            let mut page = ImportPage::default();
            typed(&mut page, "a.csv");
            assert_eq!(page.path, "a.csv");
        }

        #[test]
        fn readable_file_goes_to_the_column_mapping() {
            let page = mapping(BANK);
            assert_eq!(
                (page.file.is_some(), page.session.is_none(), page.focus),
                (true, true, ImportFocus::Columns)
            );
        }

        #[test]
        fn header_is_on_by_default() {
            assert!(file(&mapping(BANK)).options.has_header);
        }

        #[test]
        fn columns_are_detected_from_the_header() {
            let columns = file(&mapping(BANK)).columns;
            assert_eq!(
                Field::ALL.map(|f| columns.get(f)),
                [Some(0), Some(1), Some(2), None, None, None]
            );
        }

        #[test]
        fn empty_file_is_a_problem() {
            let page = mapping("");
            assert_eq!(
                (page.file.is_none(), page.problems),
                (true, vec!["The file is empty".to_owned()])
            );
        }

        #[test]
        fn unreadable_path_is_reported() {
            let mut page = ImportPage::default();
            typed(&mut page, "Z:/definitely/not/here.csv");
            press(&mut page, key(KeyCode::Enter));
            assert!(
                page.problems[0].starts_with("Could not read"),
                "{:?}",
                page.problems
            );
        }

        #[test]
        fn enter_reads_the_file_at_the_path() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("bank.csv");
            std::fs::write(&path, BANK).unwrap();
            let mut page = ImportPage::default();
            typed(&mut page, &path.display().to_string());
            press(&mut page, key(KeyCode::Enter));
            assert_eq!(page.file.map(|f| f.source), Some(BANK.to_owned()));
        }
    }

    mod options {
        use super::*;

        fn on(focus: ImportFocus) -> ImportPage {
            let mut page = mapping(BANK);
            page.focus = focus;
            page
        }

        #[test]
        fn space_turns_the_header_off() {
            let mut page = on(ImportFocus::Header);
            press(&mut page, ch(' '));
            assert!(!file(&page).options.has_header);
        }

        #[test]
        fn turning_the_header_off_keeps_the_mapping() {
            let mut page = on(ImportFocus::Header);
            press(&mut page, ch(' '));
            assert_eq!(file(&page).columns.get(Field::Amount), Some(2));
        }

        #[test]
        fn turning_the_header_off_reads_it_as_data() {
            let mut page = on(ImportFocus::Header);
            press(&mut page, key(KeyCode::Enter));
            assert_eq!(
                file(&page).table.as_ref().map(|t| t.records().len()),
                Some(3)
            );
        }

        #[test]
        fn turning_the_header_back_on_detects_columns_again() {
            let mut page = on(ImportFocus::Header);
            press(&mut page, ch(' '));
            page.file.as_mut().unwrap().columns = ColumnMap::default();
            press(&mut page, ch(' '));
            assert_eq!(file(&page).columns.get(Field::Date), Some(0));
        }

        #[test]
        fn typed_skip_rows_apply_to_the_preview() {
            let mut page = on(ImportFocus::Skip);
            typed(&mut page, "1");
            assert_eq!(
                (
                    file(&page).options.skip_rows,
                    file(&page).table.as_ref().map(|t| t.records().len())
                ),
                (1, Some(1))
            );
        }

        #[test]
        fn skip_rows_refuse_letters() {
            let mut page = on(ImportFocus::Skip);
            assert_eq!(
                (press(&mut page, ch('x')), page.skip_text.as_str()),
                (Reaction::Error(SKIP_ERROR.into()), "")
            );
        }

        #[test]
        fn blank_skip_rows_mean_none() {
            let mut page = on(ImportFocus::Skip);
            typed(&mut page, "1");
            press(&mut page, key(KeyCode::Backspace));
            assert_eq!(file(&page).options.skip_rows, 0);
        }
    }

    mod columns {
        use super::*;

        fn on_columns() -> ImportPage {
            mapping(BANK)
        }

        #[test]
        fn right_moves_the_field_to_the_next_column() {
            let mut page = on_columns();
            press(&mut page, key(KeyCode::Right));
            assert_eq!(file(&page).columns.get(Field::Date), Some(1));
        }

        #[test]
        fn a_column_fills_only_one_field() {
            let mut page = on_columns();
            press(&mut page, key(KeyCode::Right));
            assert_eq!(file(&page).columns.get(Field::Description), None);
        }

        #[test]
        fn down_picks_the_next_field() {
            let mut page = on_columns();
            press(&mut page, key(KeyCode::Down));
            assert_eq!(page.column_field(), Field::Description);
        }

        #[test]
        fn optional_field_can_be_unmapped() {
            let mut page = on_columns();
            for _ in 0..3 {
                press(&mut page, key(KeyCode::Down));
            }
            press(&mut page, key(KeyCode::Right));
            press(&mut page, key(KeyCode::Left));
            assert_eq!(file(&page).columns.get(Field::Category), None);
        }

        #[test]
        fn optional_field_starts_with_the_first_column() {
            let mut page = on_columns();
            for _ in 0..3 {
                press(&mut page, key(KeyCode::Down));
            }
            press(&mut page, key(KeyCode::Right));
            assert_eq!(file(&page).columns.get(Field::Category), Some(0));
        }

        #[test]
        fn required_field_wraps_without_none() {
            let mut page = on_columns();
            press(&mut page, key(KeyCode::Left));
            assert_eq!(file(&page).columns.get(Field::Date), Some(3));
        }

        #[test]
        fn cycling_offers_none_only_for_optional_fields() {
            assert_eq!(
                [
                    cycle_column(None, 2, false, true),
                    cycle_column(Some(1), 2, false, true),
                    cycle_column(Some(1), 2, true, true),
                    cycle_column(None, 2, true, false),
                    cycle_column(None, 0, true, true),
                ],
                [Some(0), None, Some(0), Some(1), None]
            );
        }
    }

    mod loading_rows {
        use super::*;

        #[test]
        fn enter_on_the_columns_loads_the_rows() {
            let mut page = mapping(BANK);
            press(&mut page, key(KeyCode::Enter));
            assert_eq!(row_count(&page), Some(2));
        }

        #[test]
        fn ctrl_l_loads_the_rows() {
            let mut page = mapping(BANK);
            page.focus = ImportFocus::Path;
            press(&mut page, ctrl('l'));
            assert_eq!(row_count(&page), Some(2));
        }

        #[test]
        fn loaded_rows_go_to_the_default_box() {
            assert_eq!(loaded().focus, ImportFocus::Default);
        }

        #[test]
        fn loading_reports_the_rows() {
            let mut page = mapping(ONE_BAD);
            assert_eq!(
                page.load_rows(),
                Reaction::Notice("Loaded 2 rows; 1 needs fixing".into())
            );
        }

        #[test]
        fn missing_columns_are_listed_as_problems() {
            let page = rows_of("Date,Amount\n11/3/2026,1\n");
            assert_eq!(
                page.problems,
                [
                    "The file is missing the Description column; it needs Date, Description (or Memo) and Amount"
                ]
            );
        }

        #[test]
        fn header_without_rows_is_a_problem() {
            let page = rows_of("Date,Description,Amount\n");
            assert_eq!(page.problems, ["The file has no transactions"]);
        }

        #[test]
        fn unreadable_rows_become_bad_rows() {
            let page = rows_of(ONE_BAD);
            assert_eq!(
                (row_count(&page), bad_count(&page), page.focus),
                (Some(1), Some(1), ImportFocus::BadRows)
            );
        }

        #[test]
        fn default_account_typed_before_is_kept() {
            let mut page = mapping(BANK);
            page.default_account = "Checking".into();
            page.load_rows();
            assert_eq!(
                page.session.map(|s| s.default_account().to_owned()),
                Some("Checking".into())
            );
        }
    }

    mod changing_after_loading {
        use super::*;

        fn on(focus: ImportFocus) -> ImportPage {
            let mut page = with_default();
            press(&mut page, ctrl('a'));
            page.focus = focus;
            page
        }

        #[test]
        fn header_change_asks_first() {
            let mut page = on(ImportFocus::Header);
            press(&mut page, ch(' '));
            assert_eq!(
                (
                    page.confirm.clone(),
                    file(&page).options.has_header,
                    page.session.as_ref().map(ImportSession::missing_count)
                ),
                (
                    Some(PageConfirm::Change(Change::Header(false))),
                    true,
                    Some(0)
                )
            );
        }

        #[test]
        fn yes_applies_and_reloads_the_rows() {
            let mut page = on(ImportFocus::Header);
            press(&mut page, ch(' '));
            press(&mut page, ch('y'));
            // Without a header, the header row is a bad row.
            assert_eq!(
                (file(&page).options.has_header, bad_count(&page)),
                (false, Some(1))
            );
        }

        #[test]
        fn reloading_starts_a_new_session() {
            let mut page = on(ImportFocus::Columns);
            press(&mut page, key(KeyCode::Enter));
            press(&mut page, ch('y'));
            assert_eq!(
                page.session
                    .map(|s| (s.missing_count(), s.default_account().to_owned())),
                Some((2, "Checking".into()))
            );
        }

        #[test]
        fn no_keeps_everything() {
            let mut page = on(ImportFocus::Columns);
            press(&mut page, key(KeyCode::Right));
            press(&mut page, ch('n'));
            assert_eq!(
                (
                    page.confirm.is_none(),
                    file(&page).columns.get(Field::Date),
                    page.session.map(|s| s.missing_count())
                ),
                (true, Some(0), Some(0))
            );
        }

        #[test]
        fn enter_means_no() {
            let mut page = on(ImportFocus::Header);
            press(&mut page, ch(' '));
            press(&mut page, key(KeyCode::Enter));
            assert!(file(&page).options.has_header);
        }

        #[test]
        fn skip_rows_wait_for_enter() {
            let mut page = on(ImportFocus::Skip);
            typed(&mut page, "1");
            assert_eq!(
                (file(&page).options.skip_rows, page.confirm.is_none()),
                (0, true)
            );
        }

        #[test]
        fn enter_asks_to_apply_skip_rows() {
            let mut page = on(ImportFocus::Skip);
            typed(&mut page, "1");
            press(&mut page, key(KeyCode::Enter));
            press(&mut page, ch('y'));
            assert_eq!(
                (file(&page).options.skip_rows, row_count(&page)),
                (1, Some(1))
            );
        }

        #[test]
        fn declined_skip_rows_are_reset() {
            let mut page = on(ImportFocus::Skip);
            typed(&mut page, "1");
            press(&mut page, key(KeyCode::Enter));
            press(&mut page, key(KeyCode::Esc));
            assert_eq!(page.skip_text, "");
        }

        #[test]
        fn leaving_unapplied_skip_rows_resets_them() {
            let mut page = on(ImportFocus::Skip);
            typed(&mut page, "1");
            press(&mut page, key(KeyCode::Tab));
            assert_eq!(page.skip_text, "");
        }

        #[test]
        fn loading_another_file_asks_first() {
            let mut page = on(ImportFocus::Path);
            press(&mut page, key(KeyCode::Enter));
            assert!(matches!(
                page.confirm,
                Some(PageConfirm::Change(Change::File(_)))
            ));
        }

        #[test]
        fn mapping_step_changes_need_no_confirmation() {
            let mut page = mapping(BANK);
            press(&mut page, key(KeyCode::Right));
            assert_eq!(page.confirm, None);
        }
    }

    mod fixing_bad_rows {
        use super::*;

        fn opened() -> ImportPage {
            let mut page = rows_of(ONE_BAD);
            press(&mut page, key(KeyCode::Enter));
            page
        }

        fn fix_date(page: &mut ImportPage, date: &str) -> Reaction {
            if let Some(editor) = &mut page.row_editor {
                editor.focus = Field::Date;
            }
            press(page, ctrl('u'));
            typed(page, date);
            press(page, ctrl('s'))
        }

        #[test]
        fn enter_opens_the_editor_on_the_bad_row() {
            let page = opened();
            assert_eq!(
                page.row_editor.map(|e| (e.target, e.form.date, e.focus)),
                Some((RowTarget::Bad(0), "soon".into(), Field::Date))
            );
        }

        #[test]
        fn fixed_row_joins_the_rows() {
            let mut page = opened();
            let reaction = fix_date(&mut page, "11/4/2026");
            assert_eq!(
                (
                    reaction,
                    row_count(&page),
                    bad_count(&page),
                    page.row_editor
                ),
                (
                    Reaction::Notice("Row 3 fixed".into()),
                    Some(2),
                    Some(0),
                    None
                )
            );
        }

        #[test]
        fn last_fix_moves_on_to_the_default_box() {
            let mut page = opened();
            fix_date(&mut page, "11/4/2026");
            assert_eq!(page.focus, ImportFocus::Default);
        }

        #[test]
        fn still_bad_row_keeps_the_editor_open() {
            let mut page = opened();
            let reaction = fix_date(&mut page, "later");
            assert_eq!(
                (reaction, page.row_editor.is_some()),
                (
                    Reaction::Error("Row 3: \"later\" is not a date".into()),
                    true
                )
            );
        }

        #[test]
        fn still_bad_row_keeps_the_typed_text() {
            let mut page = opened();
            fix_date(&mut page, "later");
            assert_eq!(
                page.session.map(|s| s.bad_rows()[0].form.date.clone()),
                Some("later".into())
            );
        }

        #[test]
        fn d_asks_before_removing() {
            let mut page = rows_of(ONE_BAD);
            press(&mut page, ch('d'));
            assert_eq!(
                (page.confirm.clone(), bad_count(&page)),
                (Some(PageConfirm::RemoveBadRow(0)), Some(1))
            );
        }

        #[test]
        fn yes_removes_the_bad_row() {
            let mut page = rows_of(ONE_BAD);
            press(&mut page, ch('d'));
            assert_eq!(
                (press(&mut page, ch('y')), bad_count(&page)),
                (
                    Reaction::Notice("Removed row 3 from the import".into()),
                    Some(0)
                )
            );
        }

        #[test]
        fn removal_message_names_the_row() {
            let mut page = rows_of(ONE_BAD);
            press(&mut page, ch('d'));
            assert_eq!(
                page.confirm_message(),
                Some("Remove row 3 from the import?".into())
            );
        }

        #[test]
        fn import_is_refused_while_bad_rows_remain() {
            let mut page = rows_of(ONE_BAD);
            press(&mut page, ctrl('a'));
            assert_eq!(
                press(&mut page, ctrl('s')),
                Reaction::Error("1 row can't be imported".into())
            );
        }
    }

    mod closing {
        use super::*;

        fn prompt() -> ImportPage {
            let mut page = loaded();
            press(&mut page, key(KeyCode::Esc));
            page
        }

        #[test]
        fn esc_opens_the_close_prompt() {
            assert_eq!(prompt().close, Some(ClosePrompt::Choose));
        }

        #[test]
        fn esc_again_cancels() {
            let mut page = prompt();
            press(&mut page, key(KeyCode::Esc));
            assert_eq!((page.close, page.session.is_some()), (None, true));
        }

        #[test]
        fn d_discards_the_import() {
            let mut page = prompt();
            press(&mut page, ch('d'));
            assert_eq!(
                (page.close, page.session, page.file.is_none(), page.focus),
                (None, None, true, ImportFocus::Path)
            );
        }

        #[test]
        fn s_suggests_a_copy_next_to_the_original() {
            let mut page = ImportPage::default();
            let original = Path::new("dir").join("bank.csv");
            page.load_text(&original.display().to_string(), BANK);
            press(&mut page, key(KeyCode::Esc));
            press(&mut page, ch('s'));
            let expected = Path::new("dir").join("bank (unfinished).csv");
            assert_eq!(
                page.close,
                Some(ClosePrompt::SaveAs(expected.display().to_string()))
            );
        }

        #[test]
        fn saving_writes_the_rows_and_resets() {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("copy.csv");
            let mut page = prompt();
            page.close = Some(ClosePrompt::SaveAs(target.display().to_string()));
            let reaction = press(&mut page, key(KeyCode::Enter));
            assert_eq!(
                (
                    reaction,
                    std::fs::read_to_string(&target).unwrap(),
                    page.file.is_none()
                ),
                (
                    Reaction::Notice(
                        "Saved 2 rows of the unfinished import to \"copy.csv\"".into()
                    ),
                    "Date,Description,Amount,Category,From,To\n\
                     11/3/2026,STARBUCKS,-5.40,,,\n\
                     11/4/2026,PAYROLL,1500.00,,,\n"
                        .to_owned(),
                    true
                )
            );
        }

        #[test]
        fn saving_before_loading_rows_writes_the_original() {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("copy.csv");
            let mut page = mapping(BANK);
            page.close = Some(ClosePrompt::SaveAs(target.display().to_string()));
            press(&mut page, key(KeyCode::Enter));
            assert_eq!(std::fs::read_to_string(&target).unwrap(), BANK);
        }

        #[test]
        fn write_error_keeps_the_prompt_open() {
            let dir = tempfile::tempdir().unwrap();
            let mut page = prompt();
            // A directory can't be written as a file.
            let target = dir.path().display().to_string();
            page.close = Some(ClosePrompt::SaveAs(target.clone()));
            let reaction = press(&mut page, key(KeyCode::Enter));
            assert_eq!(
                (
                    matches!(reaction, Reaction::Error(ref m) if m.starts_with("Could not save")),
                    page.close
                ),
                (true, Some(ClosePrompt::SaveAs(target)))
            );
        }

        #[test]
        fn esc_without_a_file_does_nothing() {
            let mut page = ImportPage::default();
            press(&mut page, key(KeyCode::Esc));
            assert_eq!(page.close, None);
        }
    }

    mod exporting {
        use super::*;
        use crate::pages::export::ExportFocus;

        #[test]
        fn ctrl_e_opens_the_dialog_without_a_file() {
            let mut page = ImportPage::default();
            press(&mut page, ctrl('e'));
            assert_eq!(page.export, Some(ExportDialog::default()));
        }

        #[test]
        fn ctrl_e_opens_the_dialog_with_rows_loaded() {
            let mut page = loaded();
            press(&mut page, ctrl('e'));
            assert!(page.export.is_some());
        }

        #[test]
        fn e_is_typed_into_the_path() {
            let mut page = ImportPage::default();
            press(&mut page, ch('e'));
            assert_eq!((page.path.as_str(), page.export.is_none()), ("e", true));
        }

        #[test]
        fn letters_go_into_the_dialog() {
            let mut page = loaded();
            press(&mut page, ctrl('e'));
            typed(&mut page, "s1");
            assert_eq!(page.export.map(|d| d.form.from), Some("s1".to_owned()));
        }

        #[test]
        fn esc_closes_only_the_dialog() {
            let mut page = loaded();
            press(&mut page, ctrl('e'));
            press(&mut page, key(KeyCode::Esc));
            assert_eq!(
                (
                    page.export.is_none(),
                    page.close.is_none(),
                    page.file.is_some()
                ),
                (true, true, true)
            );
        }

        #[test]
        fn exporting_reports_and_closes_but_keeps_the_import() {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("all.csv");
            let mut page = loaded();
            press(&mut page, ctrl('e'));
            if let Some(dialog) = &mut page.export {
                dialog.focus = ExportFocus::Path;
            }
            press(&mut page, ctrl('u'));
            typed(&mut page, &target.display().to_string());
            let reaction = press(&mut page, key(KeyCode::Enter));
            assert_eq!(
                (reaction, page.export.is_none(), page.session.is_some()),
                (
                    Reaction::Notice("Exported 3 transactions to \"all.csv\"".into()),
                    true,
                    true
                )
            );
        }

        #[test]
        fn error_keeps_the_dialog_open() {
            let mut page = ImportPage::default();
            press(&mut page, ctrl('e'));
            typed(&mut page, "soon");
            let reaction = press(&mut page, ctrl('s'));
            assert_eq!(
                (reaction, page.export.map(|d| d.invalid)),
                (
                    Reaction::Error("\"soon\" is not a date".into()),
                    Some(Some(ExportFocus::From))
                )
            );
        }
    }

    mod drafts {
        use super::*;

        fn store() -> (tempfile::TempDir, DraftStore) {
            let dir = tempfile::tempdir().unwrap();
            let store = DraftStore::new(dir.path().to_path_buf());
            (dir, store)
        }

        fn attached(store: &DraftStore) -> ImportPage {
            let mut page = ImportPage::default();
            assert_eq!(page.attach_drafts(store.clone()), Ok(None));
            page
        }

        /// Loads `BANK` by typing its path, as the user would.
        fn typed_in(page: &mut ImportPage, dir: &Path) {
            let path = dir.join("bank.csv");
            std::fs::write(&path, BANK).unwrap();
            typed(page, &path.display().to_string());
            press(page, key(KeyCode::Enter));
        }

        #[test]
        fn loading_a_file_saves_a_draft() {
            let (dir, store) = store();
            let mut page = attached(&store);
            typed_in(&mut page, dir.path());
            assert_eq!(
                store
                    .load()
                    .unwrap()
                    .map(|d| (d.source, d.session.is_none())),
                Some((BANK.to_owned(), true))
            );
        }

        #[test]
        fn answers_are_saved() {
            let (dir, store) = store();
            let mut page = attached(&store);
            typed_in(&mut page, dir.path());
            press(&mut page, ctrl('l'));
            press(&mut page, ctrl('a'));
            // 4 accounts missing before; Skip all fills From on both rows
            // (never To too: that would name the description twice).
            assert_eq!(
                store
                    .load()
                    .unwrap()
                    .and_then(|d| d.session)
                    .map(|s| s.missing_count()),
                Some(2)
            );
        }

        #[test]
        fn launch_restores_the_page() {
            let (dir, store) = store();
            let mut page = attached(&store);
            typed_in(&mut page, dir.path());
            press(&mut page, ctrl('l'));
            typed(&mut page, "Checking");
            let mut restored = ImportPage::default();
            let message = restored.attach_drafts(store);
            assert_eq!(
                (
                    message.map(|m| m.map(|m| m.starts_with("Restored unfinished import"))),
                    restored.draft(),
                    restored.default_account.as_str(),
                    restored.focus
                ),
                (
                    Ok(Some(true)),
                    page.draft(),
                    "Checking",
                    ImportFocus::Default
                )
            );
        }

        #[test]
        fn restored_mapping_step_shows_the_table() {
            let (dir, store) = store();
            let mut page = attached(&store);
            typed_in(&mut page, dir.path());
            let mut restored = ImportPage::default();
            let _ = restored.attach_drafts(store);
            assert_eq!(
                (
                    file(&restored).table.as_ref().map(|t| t.records().len()),
                    restored.focus
                ),
                (Some(2), ImportFocus::Columns)
            );
        }

        #[test]
        fn damaged_draft_is_reported_and_set_aside() {
            let (_dir, store) = store();
            std::fs::write(store.path(), "nonsense").unwrap();
            let mut page = ImportPage::default();
            let result = page.attach_drafts(store.clone());
            assert_eq!(
                (
                    result.is_err_and(|m| m.starts_with("The unfinished import is damaged")),
                    store.bad_path().exists(),
                    page.file.is_none()
                ),
                (true, true, true)
            );
        }

        #[test]
        fn discarding_deletes_the_draft() {
            let (dir, store) = store();
            let mut page = attached(&store);
            typed_in(&mut page, dir.path());
            press(&mut page, key(KeyCode::Esc));
            press(&mut page, ch('d'));
            assert!(!store.path().exists());
        }

        #[test]
        fn import_deletes_the_draft() {
            let (dir, store) = store();
            let mut page = attached(&store);
            typed_in(&mut page, dir.path());
            assert_eq!((page.imported(), store.path().exists()), (Ok(()), false));
        }

        #[test]
        fn without_a_store_nothing_is_saved() {
            let mut page = loaded();
            assert_eq!(press(&mut page, ctrl('a')), Reaction::Handled);
        }
    }

    mod amount_rule {
        use super::*;

        fn rule(words: &[&str]) -> AmountRule {
            AmountRule::new(&words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>())
        }

        #[test]
        fn starts_with_the_default_rule() {
            assert_eq!(ImportPage::default().amount_rule(), &AmountRule::default());
        }

        #[test]
        fn loaded_rows_use_the_rule() {
            let mut page = mapping(BANK);
            page.set_amount_rule(&rule(&["Venmo"]));
            page.load_rows();
            assert_eq!(
                page.session.as_ref().map(ImportSession::amount_rule),
                Some(&rule(&["Venmo"]))
            );
        }

        #[test]
        fn a_changed_rule_reaches_the_loaded_session() {
            let mut page = rows_of(BANK);
            page.set_amount_rule(&rule(&["Square"]));
            assert_eq!(
                page.session.as_ref().map(ImportSession::amount_rule),
                Some(&rule(&["Square"]))
            );
        }
    }

    mod history {
        use super::*;

        fn from_history(page: &ImportPage) -> usize {
            page.session
                .as_ref()
                .map_or(0, ImportSession::history_filled_count)
        }

        fn draft_store() -> (tempfile::TempDir, DraftStore) {
            let dir = tempfile::tempdir().unwrap();
            let store = DraftStore::new(dir.path().to_path_buf());
            (dir, store)
        }

        /// A draft of `BANK` loaded into a store.
        fn saved_draft() -> (tempfile::TempDir, DraftStore) {
            let (dir, store) = draft_store();
            let mut page = ImportPage::default();
            assert_eq!(page.attach_drafts(store.clone()), Ok(None));
            page.set_history(&starbucks_history());
            page.load_text("bank.csv", BANK);
            press(&mut page, ctrl('l'));
            (dir, store)
        }

        #[test]
        fn loading_rows_fills_from_history() {
            let mut page = mapping(BANK);
            page.set_history(&starbucks_history());
            page.load_rows();
            assert_eq!(from_history(&page), 2);
        }

        #[test]
        fn loading_reports_the_accounts_filled() {
            let mut page = mapping(BANK);
            page.set_history(&starbucks_history());
            assert_eq!(
                page.load_rows(),
                Reaction::Notice(
                    "Loaded 2 rows. Filled 2 accounts from earlier transactions".into()
                )
            );
        }

        #[test]
        fn loading_without_history_says_nothing_extra() {
            let mut page = mapping(BANK);
            assert_eq!(page.load_rows(), Reaction::Notice("Loaded 2 rows".into()));
        }

        #[test]
        fn a_sync_refills_the_loaded_session() {
            let mut page = loaded();
            page.set_history(&starbucks_history());
            assert_eq!(from_history(&page), 2);
        }

        #[test]
        fn a_later_sync_reports_nothing() {
            let mut page = loaded();
            page.set_history(&[]);
            assert_eq!(page.set_history(&starbucks_history()), None);
        }

        #[test]
        fn first_data_after_restoring_a_draft_reports_the_fill() {
            let (_dir, store) = saved_draft();
            let mut restored = ImportPage::default();
            let _ = restored.attach_drafts(store);
            assert_eq!(
                restored.set_history(&starbucks_history()),
                Some("Filled 2 accounts from earlier transactions".into())
            );
        }

        #[test]
        fn a_draft_restored_after_the_data_is_filled_at_once() {
            let (_dir, store) = saved_draft();
            let mut restored = ImportPage::default();
            restored.set_history(&starbucks_history());
            let _ = restored.attach_drafts(store);
            assert_eq!(from_history(&restored), 2);
        }
    }

    mod answering {
        use super::*;

        #[test]
        fn default_account_fills_matching_sides() {
            let page = with_default();
            let session = page.session.unwrap();
            assert_eq!(
                session.account(0, Side::From),
                Filled::Default("Checking".into())
            );
        }

        #[test]
        fn tab_from_default_goes_to_the_question() {
            let mut page = with_default();
            press(&mut page, key(KeyCode::Tab));
            assert_eq!(page.focus, ImportFocus::Answer);
        }

        #[test]
        fn typed_answer_fills_the_current_question() {
            let mut page = with_default();
            press(&mut page, key(KeyCode::Tab));
            typed(&mut page, "Coffee Shop");
            press(&mut page, key(KeyCode::Enter));
            let session = page.session.unwrap();
            assert_eq!(
                session.account(0, Side::To),
                Filled::Typed("Coffee Shop".into())
            );
        }

        #[test]
        fn blank_answer_is_an_error() {
            let mut page = with_default();
            press(&mut page, key(KeyCode::Tab));
            assert_eq!(
                press(&mut page, key(KeyCode::Enter)),
                Reaction::Error("Account is required".into())
            );
        }

        #[test]
        fn ctrl_k_skips_one_row_using_its_description() {
            let mut page = with_default();
            press(&mut page, ctrl('k'));
            let session = page.session.unwrap();
            assert_eq!(
                (session.account(0, Side::To), session.missing_count()),
                (Filled::Memo("STARBUCKS".into()), 1)
            );
        }

        #[test]
        fn ctrl_a_skips_all() {
            let mut page = with_default();
            press(&mut page, ctrl('a'));
            assert_eq!(page.session.map(|s| s.missing_count()), Some(0));
        }

        #[test]
        fn last_answer_moves_to_the_import_button() {
            let mut page = with_default();
            press(&mut page, key(KeyCode::Tab));
            press(&mut page, ctrl('a'));
            assert_eq!(page.focus, ImportFocus::Import);
        }

        #[test]
        fn tab_order_covers_every_part() {
            let page = rows_of(ONE_BAD);
            assert_eq!(
                page.focusable(),
                [
                    ImportFocus::Path,
                    ImportFocus::Profile,
                    ImportFocus::Header,
                    ImportFocus::Skip,
                    ImportFocus::Columns,
                    ImportFocus::LoadRows,
                    ImportFocus::BadRows,
                    ImportFocus::Default,
                    ImportFocus::Answer,
                    ImportFocus::Rows,
                    ImportFocus::Import
                ]
            );
        }

        #[test]
        fn answer_box_is_not_offered_when_nothing_is_missing() {
            let mut page = with_default();
            press(&mut page, ctrl('a'));
            assert!(!page.focusable().contains(&ImportFocus::Answer));
        }
    }

    mod renaming_rows {
        use super::*;

        const SHOPS: &str = "Date,Description,Amount\n\
            11/3/2026,AMAZON MKTP US,-5\n\
            11/4/2026,Amazon.com,-6\n\
            11/5/2026,Coffee,-7\n";

        fn opened() -> ImportPage {
            let mut page = rows_of(SHOPS);
            press(&mut page, ctrl('r'));
            page
        }

        #[test]
        fn ctrl_r_opens_the_dialog() {
            assert!(opened().rename.is_some());
        }

        #[test]
        fn ctrl_r_without_rows_does_nothing() {
            let mut page = mapping(SHOPS);
            press(&mut page, ctrl('r'));
            assert_eq!(page.rename, None);
        }

        #[test]
        fn submitting_renames_matching_rows() {
            let mut page = opened();
            typed(&mut page, "amazon.*");
            press(&mut page, key(KeyCode::Enter));
            typed(&mut page, "Amazon");
            let reaction = press(&mut page, key(KeyCode::Enter));
            let memos: Vec<String> = page
                .session
                .as_ref()
                .unwrap()
                .rows()
                .iter()
                .map(|r| r.memo.clone())
                .collect();
            assert_eq!(
                (reaction, memos, page.rename),
                (
                    Reaction::Notice("Changed the description of 2 rows to \"Amazon\"".into()),
                    vec!["Amazon".into(), "Amazon".into(), "Coffee".into()],
                    None
                )
            );
        }

        #[test]
        fn no_match_is_an_error_and_keeps_the_dialog() {
            let mut page = opened();
            typed(&mut page, "netflix");
            press(&mut page, key(KeyCode::Enter));
            typed(&mut page, "x");
            assert_eq!(
                (press(&mut page, key(KeyCode::Enter)), page.rename.is_some()),
                (
                    Reaction::Error("No description matches the pattern".into()),
                    true
                )
            );
        }

        #[test]
        fn esc_closes_only_the_dialog() {
            let mut page = opened();
            press(&mut page, key(KeyCode::Esc));
            assert_eq!(
                (page.rename, page.session.is_some(), page.close),
                (None, true, None)
            );
        }
    }

    mod editing_rows {
        use super::*;

        fn on_rows() -> ImportPage {
            let mut page = with_default();
            page.focus = ImportFocus::Rows;
            page
        }

        #[test]
        fn down_selects_the_next_row() {
            let mut page = on_rows();
            press(&mut page, key(KeyCode::Down));
            assert_eq!(page.selected, 1);
        }

        #[test]
        fn enter_opens_the_row_editor() {
            let mut page = on_rows();
            press(&mut page, key(KeyCode::Down));
            press(&mut page, key(KeyCode::Enter));
            assert_eq!(
                page.row_editor.map(|e| (e.target, e.form.memo)),
                Some((RowTarget::Row(1), "PAYROLL".into()))
            );
        }

        #[test]
        fn typed_to_account_is_saved_into_the_row() {
            let mut page = on_rows();
            press(&mut page, key(KeyCode::Enter));
            for _ in 0..5 {
                press(&mut page, key(KeyCode::Tab));
            }
            typed(&mut page, "Starbucks");
            press(&mut page, ctrl('s'));
            let session = page.session.unwrap();
            assert_eq!(
                (page.row_editor, session.account(0, Side::To)),
                (None, Filled::File("Starbucks".into()))
            );
        }

        #[test]
        fn enter_on_the_last_field_saves() {
            let mut page = on_rows();
            press(&mut page, key(KeyCode::Enter));
            if let Some(editor) = &mut page.row_editor {
                editor.focus = Field::To;
                editor.form.to = "Cafe".into();
            }
            press(&mut page, key(KeyCode::Enter));
            assert_eq!(page.row_editor, None);
        }

        #[test]
        fn bad_date_keeps_the_editor_open() {
            let mut page = on_rows();
            press(&mut page, key(KeyCode::Enter));
            press(&mut page, ctrl('u'));
            typed(&mut page, "soon");
            assert_eq!(
                (press(&mut page, ctrl('s')), page.row_editor.is_some()),
                (
                    Reaction::Error("Row 2: \"soon\" is not a date".into()),
                    true
                )
            );
        }

        #[test]
        fn esc_cancels_without_changes() {
            let mut page = on_rows();
            press(&mut page, key(KeyCode::Enter));
            press(&mut page, key(KeyCode::Tab));
            typed(&mut page, "!");
            press(&mut page, key(KeyCode::Esc));
            assert_eq!(
                (
                    page.row_editor.is_none(),
                    page.session.map(|s| s.rows()[0].memo.clone())
                ),
                (true, Some("STARBUCKS".into()))
            );
        }

        #[test]
        fn esc_in_the_editor_does_not_close_the_file() {
            let mut page = on_rows();
            press(&mut page, key(KeyCode::Enter));
            press(&mut page, key(KeyCode::Esc));
            assert_eq!((page.session.is_some(), page.close), (true, None));
        }
    }

    mod importing {
        use super::*;

        #[test]
        fn import_with_missing_accounts_is_refused() {
            let mut page = with_default();
            assert_eq!(
                press(&mut page, ctrl('s')),
                Reaction::Error("2 rows still need an account".into())
            );
        }

        #[test]
        fn complete_session_runs_the_import() {
            let mut page = with_default();
            press(&mut page, ctrl('a'));
            let Reaction::Run(Command::ImportTransactions { batch, duplicates }) =
                press(&mut page, ctrl('s'))
            else {
                panic!("no import command");
            };
            assert_eq!((batch.transactions.len(), duplicates), (2, 0));
        }

        #[test]
        fn the_batch_carries_the_file_name_for_the_undo_label() {
            let mut page = with_default();
            press(&mut page, ctrl('a'));
            let name = page.file.as_ref().map(|f| f.name.clone());
            let Reaction::Run(Command::ImportTransactions { batch, .. }) =
                press(&mut page, ctrl('s'))
            else {
                panic!("no import command");
            };
            assert_eq!(batch.file_name, name);
        }

        #[test]
        fn enter_on_import_button_runs_the_import() {
            let mut page = with_default();
            press(&mut page, ctrl('a'));
            page.focus = ImportFocus::Import;
            assert!(matches!(
                press(&mut page, key(KeyCode::Enter)),
                Reaction::Run(Command::ImportTransactions { .. })
            ));
        }

        #[test]
        fn import_without_rows_is_an_error() {
            let mut page = mapping(BANK);
            assert_eq!(
                press(&mut page, ctrl('s')),
                Reaction::Error("Load the rows first".into())
            );
        }

        #[test]
        fn import_without_a_file_is_an_error() {
            let mut page = ImportPage::default();
            assert_eq!(
                press(&mut page, ctrl('s')),
                Reaction::Error("Choose a CSV file first".into())
            );
        }

        #[test]
        fn imported_clears_the_file() {
            let mut page = with_default();
            let _ = page.imported();
            assert_eq!(
                (page.session, page.file.is_none(), page.focus),
                (None, true, ImportFocus::Path)
            );
        }
    }

    #[test]
    fn copy_path_sits_next_to_the_original() {
        let original = Path::new("a").join("b").join("bank.csv");
        assert_eq!(
            copy_path(&original.display().to_string()),
            Path::new("a")
                .join("b")
                .join("bank (unfinished).csv")
                .display()
                .to_string()
        );
    }

    #[test]
    fn copy_path_of_a_bare_name() {
        assert_eq!(copy_path("bank.csv"), "bank (unfinished).csv");
    }

    mod profiles {
        use txn_core::ImportProfileId;
        use txn_core::import_profiles::ProfileSaved;

        use super::*;
        use crate::reaction::Confirm;

        /// Skips one preamble row, reads Date/Description/Amount from
        /// columns 0/1/2 and defaults to Checking.
        fn chase() -> ImportProfile {
            let mut columns = ColumnMap::default();
            columns.set(Field::Date, Some(0));
            columns.set(Field::Description, Some(1));
            columns.set(Field::Amount, Some(2));
            ImportProfile {
                id: ImportProfileId(3),
                name: "Chase".into(),
                options: CsvOptions {
                    has_header: true,
                    skip_rows: 1,
                },
                columns,
                default_account: "Checking".into(),
            }
        }

        /// A file whose first data row is a preamble the profile skips.
        const CHASE_FILE: &str = "When,What,How much
            Account 1234,,
            11/3/2026,STARBUCKS,-5.40
";

        fn with_profiles(text: &str) -> ImportPage {
            let mut page = ImportPage::default();
            page.set_profiles(&[chase()]);
            page.load_text("bank.csv", text);
            page
        }

        fn pick_chase(page: &mut ImportPage) -> Reaction {
            page.focus = ImportFocus::Profile;
            press(page, key(KeyCode::Right));
            press(page, key(KeyCode::Enter))
        }

        #[test]
        fn profile_follows_the_path_once_a_file_is_loaded() {
            let page = with_profiles(CHASE_FILE);
            assert_eq!(
                &page.focusable()[..2],
                [ImportFocus::Path, ImportFocus::Profile]
            );
        }

        #[test]
        fn picking_one_reads_the_file_its_way_and_loads_the_rows() {
            let mut page = with_profiles(CHASE_FILE);
            let reaction = pick_chase(&mut page);
            let session = page.session.as_ref().unwrap();
            assert_eq!(
                (
                    session.rows().len(),
                    session.default_account(),
                    page.skip_text.as_str(),
                    page.picked.as_deref()
                ),
                (1, "Checking", "1", Some("Chase"))
            );
            assert!(
                matches!(&reaction, Reaction::Notice(text) if text.starts_with(&messages::profile_applied("Chase", "bank.csv"))),
                "{reaction:?}"
            );
        }

        #[test]
        fn the_picked_profile_reads_the_next_file_too() {
            let mut page = with_profiles(CHASE_FILE);
            pick_chase(&mut page);
            page.reset();
            page.load_text("december.csv", CHASE_FILE);
            assert_eq!(row_count(&page), Some(1));
        }

        #[test]
        fn no_profile_leaves_the_file_as_detected() {
            let mut page = with_profiles(CHASE_FILE);
            pick_chase(&mut page);
            page.reset();
            page.load_text("december.csv", BANK);
            page.focus = ImportFocus::Profile;
            press(&mut page, key(KeyCode::Left));
            press(&mut page, key(KeyCode::Enter));
            page.load_text("january.csv", BANK);
            assert_eq!((page.picked.as_deref(), row_count(&page)), (None, None));
        }

        #[test]
        fn columns_the_file_lacks_are_unmapped_and_said() {
            let mut page = with_profiles(
                "A,B
1,2
3,4
",
            );
            let reaction = pick_chase(&mut page);
            assert_eq!(
                (reaction, row_count(&page)),
                (
                    Reaction::Error(messages::profile_columns_missing("Chase", "bank.csv")),
                    None
                )
            );
        }

        #[test]
        fn picking_with_rows_loaded_asks_first() {
            let mut page = with_profiles(BANK);
            page.load_rows();
            pick_chase(&mut page);
            assert!(page.confirm.is_some());
        }

        #[test]
        fn ctrl_p_saves_the_current_settings_under_a_name() {
            let mut page = with_profiles(BANK);
            page.default_account = "Savings".into();
            press(&mut page, ctrl('p'));
            typed(&mut page, "Amex");
            let reaction = press(&mut page, key(KeyCode::Enter));
            let file = file(&page);
            assert_eq!(
                reaction,
                Reaction::Run(Command::SaveImportProfile(ImportProfileDraft::new(
                    "Amex",
                    file.options,
                    file.columns,
                    "Savings"
                )))
            );
        }

        #[test]
        fn saving_over_a_name_in_use_asks_first() {
            let mut page = with_profiles(BANK);
            press(&mut page, ctrl('p'));
            typed(&mut page, "chase");
            let reaction = press(&mut page, key(KeyCode::Enter));
            assert!(
                matches!(&reaction, Reaction::Confirm(Confirm { message, .. }) if *message == messages::confirm_replace_profile("Chase")),
                "{reaction:?}"
            );
        }

        #[test]
        fn a_blank_name_is_an_error() {
            let mut page = with_profiles(BANK);
            press(&mut page, ctrl('p'));
            let reaction = press(&mut page, key(KeyCode::Enter));
            assert_eq!(
                reaction,
                Reaction::Error(messages::PROFILE_NAME_MISSING.to_owned())
            );
        }

        #[test]
        fn a_saved_profile_closes_the_prompt_and_is_picked() {
            let mut page = with_profiles(BANK);
            press(&mut page, ctrl('p'));
            page.profile_saved(&crate::command::Outcome::ImportProfileSaved(ProfileSaved {
                profile: chase(),
                replaced: false,
            }));
            assert_eq!(
                (page.save_profile.is_none(), page.picked.as_deref()),
                (true, Some("Chase"))
            );
        }

        #[test]
        fn d_on_a_profile_asks_to_delete_it() {
            let mut page = with_profiles(BANK);
            page.focus = ImportFocus::Profile;
            press(&mut page, key(KeyCode::Right));
            let reaction = press(&mut page, ch('d'));
            assert_eq!(
                reaction,
                Reaction::Confirm(Confirm {
                    message: messages::confirm_delete_profile("Chase"),
                    command: Command::DeleteImportProfile(chase()),
                })
            );
        }
    }

    mod transfers {
        use super::*;
        use crate::test_support::{account, date, transaction};

        const CARD: &str = "Date,Description,Amount\n11/3/2026,PAYMENT THANK YOU,500.00\n";

        /// The card file, with Checking's payment already saved.
        fn card_page() -> ImportPage {
            let checking = account(1, "Empower Checking", true);
            let payee = account(9, "CARD PAYMENT", false);
            let mut page = mapping(CARD);
            page.default_account = "Card".into();
            page.set_history(&[transaction(
                50,
                date(2026, 11, 1),
                "ONLINE PAYMENT",
                50_000,
                &checking,
                &payee,
            )]);
            page.load_rows();
            page
        }

        fn offers(page: &ImportPage) -> Vec<txn_core::import::TransferOffer> {
            page.session.as_ref().unwrap().transfer_offers()
        }

        #[test]
        fn loading_says_a_transfer_was_found() {
            let mut page = card_page();
            assert!(matches!(
                page.load_rows(),
                Reaction::Notice(text) if text.ends_with(
                    "Found 1 possible transfer: keep one transfer instead of two transactions?"
                )
            ));
        }

        #[test]
        fn transfers_are_focusable() {
            assert!(card_page().focusable().contains(&ImportFocus::Transfers));
        }

        #[test]
        fn enter_keeps_one_transfer() {
            let mut page = card_page();
            page.focus = ImportFocus::Transfers;
            press(&mut page, key(KeyCode::Enter));
            assert!(offers(&page)[0].keep_one);
        }

        #[test]
        fn b_keeps_both_and_leaves_the_list() {
            let mut page = card_page();
            page.focus = ImportFocus::Transfers;
            press(&mut page, ch('b'));
            assert_eq!((offers(&page).len(), page.focus), (0, ImportFocus::Rows));
        }

        #[test]
        fn a_keeps_all() {
            let mut page = card_page();
            page.focus = ImportFocus::Transfers;
            assert_eq!(
                press(&mut page, ch('a')),
                Reaction::Notice("Keeping 1 transfer".into())
            );
        }

        #[test]
        fn kept_transfer_imports_one_replacing_the_saved_half() {
            let mut page = card_page();
            page.focus = ImportFocus::Transfers;
            press(&mut page, key(KeyCode::Enter));
            let Reaction::Run(Command::ImportTransactions { batch, .. }) = page.import(&data())
            else {
                panic!("no import");
            };
            assert_eq!(
                (batch.transactions.len(), batch.replaces),
                (1, vec![txn_core::TransactionId(50)])
            );
        }
    }
}
