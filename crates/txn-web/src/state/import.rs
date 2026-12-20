//! State of the Import page.
//!
//! The flow: choose a file; set the CSV options (header, skipped rows) and
//! map file columns to fields, with a preview; load the rows; fix or remove
//! rows that could not be read; answer for missing accounts; import. The
//! whole import is kept in browser storage as an [`ImportDraft`] under
//! the user's own key ([`draft_storage_key`]) so it survives closing the
//! page, and each user who signs in on this browser has their own.

use txn_core::bulk::{AmountRule, DescriptionRename, rows_renamed};
use txn_core::import::{
    Answer, ColumnMap, CsvOptions, CsvTable, Field, ImportDraft, ImportError, ImportSession,
    RowForm, TransferKey, import_exported, read_csv,
};
use txn_core::import_profiles::{ImportProfile, ImportProfileDraft, ProfileSaved, find_profile};
use txn_core::messages::{self, filled_from_history, plural};
use txn_core::{Snapshot, Transaction};

use super::api::ApiRequest;
use super::error::UiError;

/// Browser storage key holding `username`'s unfinished import as
/// [`ImportDraft::to_json`]. Usernames are unique ignoring case, so the key
/// uses the lowercased name.
pub fn draft_storage_key(username: &str) -> String {
    format!("txn-web.import-draft.{}", username.to_lowercase())
}

/// Confirmation before changing the options or mapping of loaded rows.
pub const RELOAD_PROMPT: &str = "This reloads the rows from the file: row fixes, edits and \
     account answers will be lost. Continue?";

/// Something the user did on the Import page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportAction {
    /// A file was chosen and read.
    Loaded {
        /// The file's name.
        name: String,
        /// Its contents.
        text: String,
    },
    /// A chosen file could not be read.
    ReadFailed {
        /// The file's name.
        name: String,
        /// Why.
        error: String,
    },
    /// Keep one transfer instead of the two transactions an offer pairs.
    KeepOneTransfer(TransferKey),
    /// Keep both transactions an offer pairs; the offer goes away.
    KeepBoth(TransferKey),
    /// Keep one transfer for every open offer.
    KeepAllTransfers,
    /// "First row is a header" was ticked or cleared.
    SetHeader(bool),
    /// The "Skip rows" box changed.
    SetSkip(String),
    /// A field's column was chosen (`None` for no column).
    SetColumn(Field, Option<usize>),
    /// "Load rows": read the records through the mapping.
    LoadRows,
    /// The default account box changed.
    SetDefault(String),
    /// The answer box changed.
    SetAnswer(String),
    /// "Use account": answer the current question with the typed account.
    UseAnswer,
    /// "Skip": use the row's description as the account.
    Skip,
    /// "Skip all": use descriptions for every remaining missing account.
    SkipAll,
    /// The import was saved.
    Imported,
    /// Start editing row `index`.
    EditRow(usize),
    /// A field of the row being edited changed.
    RowField(RowField, String),
    /// Save the row being edited.
    SaveRow,
    /// Stop editing without saving.
    CancelRow,
    /// Start fixing bad row `index`.
    EditBadRow(usize),
    /// A field of the bad row being fixed changed.
    BadRowField(RowField, String),
    /// Save the bad row being fixed.
    SaveBadRow,
    /// Stop fixing without saving.
    CancelBadRow,
    /// Drop bad row `index` from the import.
    RemoveBadRow(usize),
    /// Show or hide the description rename panel.
    ToggleRename,
    /// New rename pattern text.
    RenamePattern(String),
    /// New rename description text.
    RenameDescription(String),
    /// "Close import": offer to save a copy or discard.
    Close,
    /// Keep working on the import.
    CancelClose,
    /// Drop the import.
    Discard,
    /// A copy was saved to a file; drop the import.
    SavedCopy,
    /// The profile picker changed: read the file with the named import
    /// profile and load its rows (`None`: stop using one).
    UseProfile(Option<String>),
    /// "Save as profile…": open the name box.
    OpenSaveProfile,
    /// The profile name box changed.
    ProfileName(String),
    /// Close the name box without saving.
    CancelSaveProfile,
}

/// What an action means for the stored draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftChange {
    /// Nothing worth keeping changed.
    Keep,
    /// Store the current draft.
    Save,
    /// The import is over: remove the draft.
    Remove,
}

impl ImportAction {
    /// Whether the draft must be saved or removed after this action.
    pub const fn draft_change(&self) -> DraftChange {
        match self {
            Self::Loaded { .. }
            | Self::SetHeader(_)
            | Self::SetSkip(_)
            | Self::SetColumn(..)
            | Self::LoadRows
            | Self::SetDefault(_)
            | Self::UseAnswer
            | Self::Skip
            | Self::SkipAll
            | Self::SaveRow
            | Self::SaveBadRow
            | Self::RemoveBadRow(_)
            | Self::KeepOneTransfer(_)
            | Self::KeepBoth(_)
            | Self::KeepAllTransfers
            | Self::UseProfile(_) => DraftChange::Save,
            Self::Imported | Self::Discard | Self::SavedCopy => DraftChange::Remove,
            Self::ReadFailed { .. }
            | Self::SetAnswer(_)
            | Self::EditRow(_)
            | Self::RowField(..)
            | Self::CancelRow
            | Self::EditBadRow(_)
            | Self::BadRowField(..)
            | Self::CancelBadRow
            | Self::ToggleRename
            | Self::RenamePattern(_)
            | Self::RenameDescription(_)
            | Self::Close
            | Self::CancelClose
            | Self::OpenSaveProfile
            | Self::ProfileName(_)
            | Self::CancelSaveProfile => DraftChange::Keep,
        }
    }
}

/// A field of the row editors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowField {
    /// Date text.
    Date,
    /// Description.
    Memo,
    /// Signed amount.
    Amount,
    /// Category.
    Category,
    /// From account.
    From,
    /// To account.
    To,
}

impl RowField {
    /// Every field, in column order.
    pub const ALL: [Self; 6] = [
        Self::Date,
        Self::Memo,
        Self::Amount,
        Self::Category,
        Self::From,
        Self::To,
    ];

    /// The import [`Field`] this edits, for highlighting problems.
    pub const fn field(self) -> Field {
        match self {
            Self::Date => Field::Date,
            Self::Memo => Field::Description,
            Self::Amount => Field::Amount,
            Self::Category => Field::Category,
            Self::From => Field::From,
            Self::To => Field::To,
        }
    }

    /// This field's text in `form`.
    pub fn text(self, form: &RowForm) -> &str {
        match self {
            Self::Date => &form.date,
            Self::Memo => &form.memo,
            Self::Amount => &form.amount,
            Self::Category => &form.category,
            Self::From => &form.from,
            Self::To => &form.to,
        }
    }

    fn set(self, form: &mut RowForm, text: String) {
        let slot = match self {
            Self::Date => &mut form.date,
            Self::Memo => &mut form.memo,
            Self::Amount => &mut form.amount,
            Self::Category => &mut form.category,
            Self::From => &mut form.from,
            Self::To => &mut form.to,
        };
        *slot = text;
    }
}

/// A copy of an unfinished import to save as a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportCopy {
    /// Suggested file name, e.g. `bank (unfinished).csv`.
    pub file_name: String,
    /// CSV text.
    pub text: String,
    /// Status line message once saved.
    pub message: String,
}

/// Import page state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportState {
    /// Name of the chosen file.
    pub file_name: Option<String>,
    /// The chosen file's text.
    pub source: Option<String>,
    /// How the file is read.
    pub options: CsvOptions,
    /// "Skip rows" as typed; blank is 0.
    pub skip_text: String,
    /// Which column fills each field.
    pub columns: ColumnMap,
    /// The file read with [`ImportState::options`], when readable.
    pub table: Option<CsvTable>,
    /// Why the file cannot be read with the current options.
    pub file_error: Option<String>,
    /// Why "Load rows" failed (missing columns, no rows).
    pub mapping_error: Option<String>,
    /// Rows and answers, once loaded.
    pub session: Option<ImportSession>,
    /// Why the file cannot be imported: a summary, then one line per row.
    pub problems: Vec<String>,
    /// Default account typed so far.
    pub default_account: String,
    /// Account typed for the current question.
    pub answer: String,
    /// The row being edited and its values as typed.
    pub editing_row: Option<(usize, RowForm)>,
    /// The bad row being fixed and its values as typed.
    pub editing_bad: Option<(usize, RowForm)>,
    /// The open description rename panel's pattern and new description.
    pub renaming: Option<DescriptionRename>,
    /// The "Close import" choice is open.
    pub closing: bool,
    /// The user was already told this import can't be kept in storage.
    pub storage_warned: bool,
    /// The user's import profiles (see [`ImportState::set_profiles`]).
    pub profiles: Vec<ImportProfile>,
    /// Name of the profile in use: it reads every file chosen from now on.
    pub picked: Option<String>,
    /// The "Save as profile" name box, while open.
    pub profile_name: Option<String>,
    /// Status from the last action (a profile was used), taken by
    /// [`ImportState::apply_with_history`].
    notice: Option<String>,
}

/// A request saving an import profile, and the question to ask first when
/// it replaces one of the same name.
#[derive(Debug)]
pub struct ProfileCall {
    /// `PUT /api/import-profiles`.
    pub request: Result<ApiRequest, UiError>,
    /// [`messages::confirm_replace_profile`], when a profile has that name.
    pub confirm: Option<String>,
}

/// A request deleting the profile in use, and its confirmation.
#[derive(Debug)]
pub struct ProfileDelete {
    /// `DELETE /api/import-profiles/{id}`.
    pub request: ApiRequest,
    /// [`messages::confirm_delete_profile`].
    pub confirm: String,
    /// The status once deleted ([`messages::profile_deleted`]).
    pub message: String,
}

impl ImportAction {
    /// Whether this action may build a new [`ImportSession`] (and so needs
    /// the user's history given to it again).
    const fn rebuilds_session(&self) -> bool {
        matches!(
            self,
            Self::Loaded { .. }
                | Self::SetHeader(_)
                | Self::SetSkip(_)
                | Self::SetColumn(..)
                | Self::LoadRows
                | Self::UseProfile(_)
        )
    }
}

impl ImportState {
    /// Like [`ImportState::apply`], then gives a session the action built
    /// the user's `transactions` as history. Returns the status line message
    /// for accounts filled from history, if any.
    ///
    /// # Errors
    ///
    /// As [`ImportState::apply`].
    pub fn apply_with_history(
        &mut self,
        action: ImportAction,
        transactions: &[Transaction],
        rule: &AmountRule,
    ) -> Result<Option<String>, String> {
        let rebuilds = action.rebuilds_session();
        self.notice = None;
        self.apply(action)?;
        let notice = self.notice.take();
        let filled = if rebuilds {
            self.refresh_history(transactions, rule)
        } else {
            None
        };
        Ok(match (notice, filled) {
            (Some(notice), Some(filled)) => Some(format!("{notice}. {filled}")),
            (notice, filled) => notice.or(filled),
        })
    }

    /// Keeps the user's import profiles (after every load and sync). A
    /// profile in use that is gone is no longer used.
    pub fn set_profiles(&mut self, profiles: &[ImportProfile]) {
        profiles.clone_into(&mut self.profiles);
        if let Some(name) = &self.picked
            && find_profile(&self.profiles, name).is_none()
        {
            self.picked = None;
        }
    }

    /// The request saving the options, columns and default account under
    /// the typed name.
    ///
    /// # Errors
    ///
    /// The [`ProfileError`](txn_core::import_profiles::ProfileError) text
    /// for a blank or long name or missing required columns.
    pub fn save_profile_call(&self) -> Result<ProfileCall, String> {
        let name = self.profile_name.as_deref().unwrap_or_default();
        let draft =
            ImportProfileDraft::new(name, self.options, self.columns, &self.default_account);
        draft.validate().map_err(|error| error.to_string())?;
        Ok(ProfileCall {
            confirm: draft.replace_prompt(&self.profiles),
            request: ApiRequest::save_import_profile(&draft).map_err(UiError::from),
        })
    }

    /// After the server saved a profile: closes the name box, uses the
    /// profile and returns the status ([`messages::profile_saved`]).
    pub fn profile_saved(&mut self, saved: &ProfileSaved) -> String {
        self.profile_name = None;
        self.picked = Some(saved.profile.name.clone());
        saved.message()
    }

    /// The request deleting the profile in use; `None` without one.
    pub fn delete_profile_call(&self) -> Option<ProfileDelete> {
        let profile = find_profile(&self.profiles, self.picked.as_deref()?)?;
        Some(ProfileDelete {
            request: ApiRequest::delete_import_profile(profile.id),
            confirm: messages::confirm_delete_profile(&profile.name),
            message: messages::profile_deleted(&profile.name),
        })
    }

    /// Reads the file with the profile `name` (options, columns fitted to
    /// the file, default account) and loads its rows when every mapped
    /// column is there; `None` stops using a profile.
    fn use_profile(&mut self, name: Option<String>) {
        let profile = name.and_then(|name| find_profile(&self.profiles, &name).cloned());
        self.picked = profile.as_ref().map(|p| p.name.clone());
        let (Some(profile), Some(file_name)) = (profile, self.file_name.clone()) else {
            return;
        };
        self.options = profile.options;
        self.skip_text = if profile.options.skip_rows == 0 {
            String::new()
        } else {
            profile.options.skip_rows.to_string()
        };
        self.default_account.clone_from(&profile.default_account);
        self.session = None;
        self.reread();
        let Some(table) = &self.table else {
            return;
        };
        let (columns, fits) = profile.columns_for(table.column_count());
        self.columns = columns;
        let message = profile.applied_message(&file_name, fits);
        if fits {
            self.load_rows();
            if self.session.is_some() {
                self.notice = Some(message);
            }
        } else {
            self.mapping_error = Some(message);
        }
    }

    /// Gives the loaded session the user's `transactions` as history and
    /// their amount `rule` (after restoring a draft, after every sync and
    /// when the settings change). Returns the status line
    /// message for accounts filled from history, if any.
    pub fn refresh_history(
        &mut self,
        transactions: &[Transaction],
        rule: &AmountRule,
    ) -> Option<String> {
        let session = self.session.as_mut()?;
        session.set_amount_rule(rule.clone());
        session.set_history(transactions);
        let found = [
            filled_from_history(session.history_filled_count()),
            messages::transfers_found(session.open_transfer_count()),
        ];
        let found: Vec<String> = found.into_iter().flatten().collect();
        (!found.is_empty()).then(|| found.join(". "))
    }

    /// Applies an action.
    ///
    /// # Errors
    ///
    /// A message for the status line when an answer is blank, an edited row
    /// is unreadable, or a fixed bad row still can't be read.
    pub fn apply(&mut self, action: ImportAction) -> Result<(), String> {
        match action {
            ImportAction::Loaded { name, text } => self.pick(name, text),
            ImportAction::ReadFailed { name, error } => {
                self.problems = vec![format!("Could not read \"{name}\": {error}")];
            }
            ImportAction::SetHeader(on) => self.set_header(on),
            ImportAction::SetSkip(text) => self.set_skip(text),
            ImportAction::SetColumn(field, column) => {
                self.columns.set(field, column);
                self.reload_if_loaded();
            }
            ImportAction::LoadRows => self.load_rows(),
            ImportAction::SetDefault(name) => {
                if let Some(session) = &mut self.session {
                    session.set_default_account(&name);
                }
                self.default_account = name;
            }
            ImportAction::SetAnswer(text) => self.answer = text,
            ImportAction::UseAnswer => {
                self.answer_current(Answer::Account(self.answer.clone()))?;
                self.answer.clear();
            }
            ImportAction::Skip => self.answer_current(Answer::Memo)?,
            ImportAction::SkipAll => {
                if let Some(session) = &mut self.session {
                    session.skip_all();
                }
            }
            ImportAction::Imported | ImportAction::Discard | ImportAction::SavedCopy => {
                self.reset();
            }
            ImportAction::EditRow(index) => {
                self.editing_row = self
                    .session
                    .as_ref()
                    .filter(|s| index < s.rows().len())
                    .map(|s| (index, s.row_form(index)));
            }
            ImportAction::RowField(field, text) => {
                if let Some((_, form)) = &mut self.editing_row {
                    field.set(form, text);
                }
            }
            ImportAction::SaveRow => {
                if let (Some((index, form)), Some(session)) = (&self.editing_row, &mut self.session)
                {
                    session.edit_row(*index, form).map_err(|e| e.to_string())?;
                    self.editing_row = None;
                    self.problems.clear();
                }
            }
            ImportAction::CancelRow => self.editing_row = None,
            ImportAction::EditBadRow(index) => {
                self.editing_bad = self
                    .session
                    .as_ref()
                    .and_then(|s| s.bad_rows().get(index))
                    .map(|bad| (index, bad.form.clone()));
            }
            ImportAction::BadRowField(field, text) => {
                if let Some((_, form)) = &mut self.editing_bad {
                    field.set(form, text);
                }
            }
            ImportAction::SaveBadRow => self.save_bad_row()?,
            ImportAction::CancelBadRow => self.editing_bad = None,
            ImportAction::RemoveBadRow(index) => self.remove_bad_row(index),
            transfer @ (ImportAction::KeepOneTransfer(_)
            | ImportAction::KeepBoth(_)
            | ImportAction::KeepAllTransfers) => self.answer_transfer(&transfer),
            rename @ (ImportAction::ToggleRename
            | ImportAction::RenamePattern(_)
            | ImportAction::RenameDescription(_)) => self.rename_action(rename),
            ImportAction::Close => self.closing = true,
            ImportAction::CancelClose => self.closing = false,
            ImportAction::UseProfile(name) => self.use_profile(name),
            ImportAction::OpenSaveProfile => {
                self.profile_name = Some(self.picked.clone().unwrap_or_default());
            }
            ImportAction::ProfileName(text) => {
                if let Some(name) = &mut self.profile_name {
                    *name = text;
                }
            }
            ImportAction::CancelSaveProfile => self.profile_name = None,
        }
        Ok(())
    }

    /// Opens or closes Rename descriptions, or edits its boxes.
    fn rename_action(&mut self, action: ImportAction) {
        match action {
            ImportAction::ToggleRename => {
                self.renaming = match self.renaming {
                    Some(_) => None,
                    None => Some(DescriptionRename::default()),
                };
            }
            ImportAction::RenamePattern(text) => {
                if let Some(rename) = &mut self.renaming {
                    rename.pattern = text;
                }
            }
            ImportAction::RenameDescription(text) => {
                if let Some(rename) = &mut self.renaming {
                    rename.description = text;
                }
            }
            _ => {}
        }
    }

    /// Answers a transfer offer (Keep one transfer, Keep both, or all) and
    /// sets the notice saying so.
    fn answer_transfer(&mut self, action: &ImportAction) {
        let Some(session) = &mut self.session else {
            return;
        };
        self.notice = match *action {
            ImportAction::KeepOneTransfer(key) => {
                let offer = session
                    .transfer_offers()
                    .into_iter()
                    .find(|offer| offer.key == key);
                session.keep_one_transfer(key);
                offer.map(|offer| messages::transfer_kept(&offer.from_account, &offer.to_account))
            }
            ImportAction::KeepBoth(key) => {
                session.keep_both(key);
                Some(messages::BOTH_KEPT.to_owned())
            }
            ImportAction::KeepAllTransfers => {
                Some(messages::transfers_kept(session.keep_all_transfers()))
            }
            _ => None,
        };
    }

    /// Starts over with a newly chosen file, keeping the options.
    fn pick(&mut self, name: String, text: String) {
        *self = Self {
            file_name: Some(name),
            source: Some(text),
            options: self.options,
            skip_text: std::mem::take(&mut self.skip_text),
            default_account: std::mem::take(&mut self.default_account),
            profiles: std::mem::take(&mut self.profiles),
            picked: self.picked.take(),
            ..Self::default()
        };
        self.reread();
        if let Some(table) = &self.table {
            self.columns = table.detect_columns();
        }
        if self.picked.is_some() {
            self.use_profile(self.picked.clone());
        }
    }

    /// Turning the header on detects the columns again; turning it off
    /// keeps them.
    fn set_header(&mut self, on: bool) {
        self.options.has_header = on;
        self.reread();
        if on && let Some(table) = &self.table {
            self.columns = table.detect_columns();
        }
        self.reload_if_loaded();
    }

    /// Invalid text is kept for [`ImportState::skip_error`]; the last valid
    /// count stays in use.
    fn set_skip(&mut self, text: String) {
        let skip = parse_skip(&text);
        self.skip_text = text;
        if let Ok(skip) = skip {
            self.options.skip_rows = skip;
            self.reread();
            self.reload_if_loaded();
        }
    }

    /// Clears the page, keeping only the default account and the profiles
    /// (and which one is in use).
    fn reset(&mut self) {
        *self = Self {
            default_account: std::mem::take(&mut self.default_account),
            profiles: std::mem::take(&mut self.profiles),
            picked: self.picked.take(),
            ..Self::default()
        };
    }

    /// Reads the source again with the current options.
    fn reread(&mut self) {
        let Some(source) = &self.source else {
            return;
        };
        match read_csv(source, &self.options) {
            Ok(table) => {
                self.table = Some(table);
                self.file_error = None;
            }
            Err(error) => {
                self.table = None;
                self.file_error = Some(capitalise(&error.to_string()));
            }
        }
    }

    /// After an option or mapping change: loads the rows again if they were
    /// loaded (the user confirmed losing their changes).
    fn reload_if_loaded(&mut self) {
        self.mapping_error = None;
        if self.session.is_some() {
            self.load_rows();
        }
    }

    fn load_rows(&mut self) {
        self.session = None;
        self.editing_row = None;
        self.editing_bad = None;
        self.renaming = None;
        self.answer.clear();
        self.problems.clear();
        let Some(table) = &self.table else {
            self.mapping_error = Some("Choose a readable CSV file first".to_owned());
            return;
        };
        match table.session(&self.columns) {
            Ok(mut session) => {
                session.set_default_account(&self.default_account);
                self.session = Some(session);
                self.mapping_error = None;
            }
            Err(error) => self.mapping_error = Some(capitalise(&error.to_string())),
        }
    }

    fn save_bad_row(&mut self) -> Result<(), String> {
        let (Some((index, form)), Some(session)) = (&self.editing_bad, &mut self.session) else {
            return Ok(());
        };
        let index = *index;
        match session.fix_bad_row(index, form) {
            Ok(at) => {
                self.editing_bad = None;
                if let Some((row, _)) = &mut self.editing_row
                    && *row >= at
                {
                    *row += 1;
                }
                self.problems.clear();
                Ok(())
            }
            Err(_) => Err(session
                .bad_rows()
                .get(index)
                .map(ToString::to_string)
                .unwrap_or_default()),
        }
    }

    fn remove_bad_row(&mut self, index: usize) {
        let Some(session) = &mut self.session else {
            return;
        };
        if index >= session.bad_rows().len() {
            return;
        }
        session.remove_bad_row(index);
        self.editing_bad = match self.editing_bad.take() {
            Some((editing, _)) if editing == index => None,
            Some((editing, form)) if editing > index => Some((editing - 1, form)),
            other => other,
        };
    }

    /// Whether the rows were loaded, so changing options or the mapping
    /// needs confirming ([`RELOAD_PROMPT`]).
    pub const fn rows_loaded(&self) -> bool {
        self.session.is_some()
    }

    /// Confirmation before choosing another file over this one; `None` when
    /// no file is chosen.
    pub fn replace_prompt(&self) -> Option<String> {
        self.file_name.as_ref().map(|name| {
            format!("Replace the import of \"{name}\"? Changes made to it will be lost.")
        })
    }

    /// Why the "Skip rows" box is invalid, if it is.
    pub fn skip_error(&self) -> Option<String> {
        parse_skip(&self.skip_text).err()
    }

    /// `2 rows need fixing before importing`; `None` without bad rows.
    pub fn bad_rows_note(&self) -> Option<String> {
        let bad = self.session.as_ref()?.bad_rows().len();
        let verb = if bad == 1 { "needs" } else { "need" };
        (bad > 0).then(|| format!("{} {verb} fixing before importing", plural(bad, "row")))
    }

    /// The import as a draft for browser storage; `None` without a file.
    pub fn draft(&self) -> Option<ImportDraft> {
        Some(ImportDraft::new(
            self.file_name.as_deref()?,
            self.source.as_deref()?,
            self.options,
            self.columns,
            self.session.clone(),
        ))
    }

    /// The page as saved in `json`, and the status line message saying so.
    ///
    /// # Errors
    ///
    /// Why the draft can't be read.
    pub fn restore(json: &str) -> Result<(Self, String), String> {
        let draft = ImportDraft::from_json(json).map_err(|e| capitalise(&e.to_string()))?;
        let message = draft.restored_message();
        let (table, file_error) = match draft.table() {
            Ok(table) => (Some(table), None),
            Err(error) => (None, Some(capitalise(&error.to_string()))),
        };
        let skip_rows = draft.options.skip_rows;
        let state = Self {
            default_account: draft
                .session
                .as_ref()
                .map(|s| s.default_account().to_owned())
                .unwrap_or_default(),
            file_name: Some(draft.file_name),
            source: Some(draft.source),
            options: draft.options,
            skip_text: if skip_rows == 0 {
                String::new()
            } else {
                skip_rows.to_string()
            },
            columns: draft.columns,
            table,
            file_error,
            session: draft.session,
            ..Self::default()
        };
        Ok((state, message))
    }

    /// Records that storing the draft failed: a warning the first time for
    /// this import, `None` after that.
    pub fn storage_failed(&mut self) -> Option<String> {
        if self.storage_warned {
            return None;
        }
        self.storage_warned = true;
        Some(
            "This import can't be kept in browser storage (it may be too big): \
             it will be lost if the page closes"
                .to_owned(),
        )
    }

    /// The unfinished import to save as a file: the loaded rows, or the
    /// original file before they are loaded. `None` without a file.
    pub fn export_copy(&self) -> Option<ExportCopy> {
        let file_name = copy_file_name(self.file_name.as_deref()?);
        let (text, rows) = match &self.session {
            Some(session) => (
                session.to_csv(),
                session.rows().len() + session.bad_rows().len(),
            ),
            None => (
                self.source.clone()?,
                self.table.as_ref().map_or(0, |t| t.records().len()),
            ),
        };
        let message = import_exported(rows, &file_name);
        Some(ExportCopy {
            file_name,
            text,
            message,
        })
    }

    /// What the rename panel's pattern matches among the rows (`Ok`) or why
    /// it can't run (`Err`); `None` until a pattern is typed.
    pub fn rename_note(&self) -> Option<Result<String, String>> {
        let rename = self.renaming.as_ref()?;
        let session = self.session.as_ref()?;
        if rename.pattern.trim().is_empty() {
            return None;
        }
        Some(
            session
                .rename_preview(rename)
                .map(|preview| preview.note_for("row"))
                .map_err(|error| capitalise(&error.to_string())),
        )
    }

    /// Gives every row matching the rename panel's pattern its new
    /// description and closes the panel.
    ///
    /// # Errors
    ///
    /// Why the rename can't run, for the status line; nothing changes.
    pub fn rename_rows(&mut self) -> Result<String, String> {
        let (Some(rename), Some(session)) = (&self.renaming, &mut self.session) else {
            return Err("Choose a CSV file first".to_owned());
        };
        let changed = session
            .rename_memos(rename)
            .map_err(|error| capitalise(&error.to_string()))?;
        let message = rows_renamed(changed, &rename.description);
        self.renaming = None;
        Ok(message)
    }

    fn answer_current(&mut self, answer: Answer) -> Result<(), String> {
        let Some(session) = &mut self.session else {
            return Ok(());
        };
        let Some((index, side)) = session.next_question() else {
            return Ok(());
        };
        session
            .answer(index, side, answer)
            .map_err(|error| capitalise(&error.to_string()))
    }

    /// The request saving the import, and how many rows it leaves out as
    /// duplicates of `data`'s transactions. Problems are recorded for display.
    ///
    /// # Errors
    ///
    /// A message for the status line while bad rows remain, accounts are
    /// missing or rows would not save.
    pub fn import_request(
        &mut self,
        data: &Snapshot,
    ) -> Result<(Result<ApiRequest, UiError>, usize), String> {
        let Some(session) = &self.session else {
            return Err("Choose a CSV file first".to_owned());
        };
        match session.plan(&data.transactions) {
            Ok(plan) => {
                self.problems.clear();
                let batch = match &self.file_name {
                    Some(name) => plan.batch.with_file_name(name),
                    None => plan.batch,
                };
                let request = ApiRequest::import_transactions(&batch).map_err(UiError::from);
                Ok((request, plan.duplicates))
            }
            Err(error) => {
                self.problems = problems(&error);
                Err(capitalise(&error.to_string()))
            }
        }
    }
}

/// `bank.csv` → `bank (unfinished).csv`.
pub fn copy_file_name(name: &str) -> String {
    let stem = match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => name,
    };
    format!("{stem} (unfinished).csv")
}

/// "Skip rows" text as a count; blank is 0.
fn parse_skip(text: &str) -> Result<usize, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(0);
    }
    text.parse()
        .map_err(|_| "Skip rows must be a whole number (0 or more)".to_owned())
}

/// The error as lines: the summary, then each problem row.
fn problems(error: &ImportError) -> Vec<String> {
    std::iter::once(capitalise(&error.to_string()))
        .chain(error.rows().iter().map(ToString::to_string))
        .collect()
}

fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "tests/import.rs"]
mod tests;
