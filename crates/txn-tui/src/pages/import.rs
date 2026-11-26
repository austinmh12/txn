//! Import page: read a CSV file by path, choose a default account, answer
//! for rows still missing an account, then import.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use txn_core::Snapshot;
use txn_core::bulk::rows_renamed;
use txn_core::import::{Answer, ImportError, ImportSession, RowForm, parse_csv};
use txn_core::messages::capitalise;

use crate::command::Command;
use crate::fields::handle_autocomplete_key;
use crate::pages::move_selection;
use crate::pages::rename::{RenameDialog, RenameKey};
use crate::reaction::Reaction;
use crate::text::{edit_text, is_plain};

/// The focused part of the Import page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ImportFocus {
    /// The file path box.
    #[default]
    Path,
    /// The default account box.
    Default,
    /// The answer box for the current missing account.
    Answer,
    /// The preview rows: pick one to edit.
    Rows,
    /// The Import button.
    Import,
}

/// A field of the row editor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RowField {
    /// Date.
    #[default]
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
    /// Every field, in Tab order.
    pub const ALL: [Self; 6] = [
        Self::Date,
        Self::Memo,
        Self::Amount,
        Self::Category,
        Self::From,
        Self::To,
    ];

    /// Label shown before the value.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Date => "Date",
            Self::Memo => "Description",
            Self::Amount => "Amount",
            Self::Category => "Category",
            Self::From => "From",
            Self::To => "To",
        }
    }
}

/// The dialog editing one import row before it is imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowEditor {
    /// Index of the row in the session.
    pub index: usize,
    /// The row's values as typed.
    pub form: RowForm,
    /// Focused field.
    pub focus: RowField,
    /// Highlighted suggestion of the focused name field.
    pub suggestion: usize,
}

impl RowEditor {
    /// The text of `field`.
    pub fn value(&self, field: RowField) -> &str {
        match field {
            RowField::Date => &self.form.date,
            RowField::Memo => &self.form.memo,
            RowField::Amount => &self.form.amount,
            RowField::Category => &self.form.category,
            RowField::From => &self.form.from,
            RowField::To => &self.form.to,
        }
    }

    fn step(&mut self, forward: bool) {
        let all = RowField::ALL;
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
            RowField::Date => edit_text(&mut self.form.date, key),
            RowField::Memo => edit_text(&mut self.form.memo, key),
            RowField::Amount => edit_text(&mut self.form.amount, key),
            RowField::Category => handle_autocomplete_key(
                &mut self.form.category,
                &mut self.suggestion,
                &data.categories,
                key,
            ),
            RowField::From => handle_autocomplete_key(
                &mut self.form.from,
                &mut self.suggestion,
                &data.accounts,
                key,
            ),
            RowField::To => handle_autocomplete_key(
                &mut self.form.to,
                &mut self.suggestion,
                &data.accounts,
                key,
            ),
        };
        if !consumed && key.code == KeyCode::Enter {
            if self.focus == RowField::To {
                return Some(true);
            }
            self.step(true);
        }
        None
    }
}

/// State of the Import page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportPage {
    /// Path typed by the user.
    pub path: String,
    /// The loaded file's rows and the choices made so far.
    pub session: Option<ImportSession>,
    /// Default account typed by the user.
    pub default_account: String,
    /// Account typed for the current question.
    pub answer: String,
    /// Highlighted autocomplete suggestion of the focused account box.
    pub suggestion: usize,
    /// Why the file cannot be imported: a summary, then one line per row.
    pub problems: Vec<String>,
    /// Focused part.
    pub focus: ImportFocus,
    /// First preview row shown.
    pub scroll: usize,
    /// Highlighted preview row while the rows have focus.
    pub selected: usize,
    /// Open row editor.
    pub row_editor: Option<RowEditor>,
    /// Open description rename dialog (Ctrl+R).
    pub rename: Option<RenameDialog>,
}

impl ImportPage {
    /// The focusable parts, in Tab order.
    pub fn focusable(&self) -> Vec<ImportFocus> {
        let Some(session) = &self.session else {
            return vec![ImportFocus::Path];
        };
        let mut parts = vec![ImportFocus::Path, ImportFocus::Default];
        if session.next_question().is_some() {
            parts.push(ImportFocus::Answer);
        }
        parts.push(ImportFocus::Rows);
        parts.push(ImportFocus::Import);
        parts
    }

    /// Reads the file at [`ImportPage::path`].
    pub fn load_file(&mut self) {
        let path = self.path.trim();
        match std::fs::read_to_string(path) {
            Ok(text) => self.load_text(&text),
            Err(error) => {
                self.session = None;
                self.problems = vec![format!("Could not read \"{path}\": {error}")];
            }
        }
    }

    /// Parses CSV `text` and starts a new session, or lists its problems.
    pub fn load_text(&mut self, text: &str) {
        self.scroll = 0;
        self.selected = 0;
        self.row_editor = None;
        self.rename = None;
        self.answer.clear();
        match parse_csv(text) {
            Ok(rows) => {
                let mut session = ImportSession::new(rows);
                session.set_default_account(&self.default_account);
                self.session = Some(session);
                self.problems.clear();
                self.focus = ImportFocus::Default;
            }
            Err(error) => {
                self.session = None;
                self.problems = problems(&error);
            }
        }
    }

    /// Clears the loaded file after a successful import.
    pub fn imported(&mut self) {
        self.session = None;
        self.problems.clear();
        self.answer.clear();
        self.focus = ImportFocus::Path;
    }

    /// Handles a key. Tab/Shift-Tab move between boxes; Enter loads the file,
    /// uses the typed account or imports; Ctrl+K skips the current row and
    /// Ctrl+A skips all (using descriptions as accounts); Ctrl+S imports;
    /// ↑↓ scroll the preview; Esc closes the loaded file.
    pub fn handle_key(&mut self, key: &KeyEvent, data: &Snapshot) -> Reaction {
        if let Some(reaction) = self.handle_dialog_key(key, data) {
            return reaction;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Tab => return self.move_focus(true),
            KeyCode::BackTab => return self.move_focus(false),
            KeyCode::Esc if self.session.is_some() => {
                self.session = None;
                self.focus = ImportFocus::Path;
                return Reaction::Handled;
            }
            KeyCode::Char('s') if ctrl => return self.import(data),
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
        match self.focus {
            ImportFocus::Path => {
                if key.code == KeyCode::Enter && is_plain(key) {
                    self.load_file();
                    return Reaction::Handled;
                }
                if edit_text(&mut self.path, key) {
                    return Reaction::Handled;
                }
            }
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
                    return Reaction::Handled;
                }
                if key.code == KeyCode::Enter {
                    return self.move_focus(true);
                }
            }
            ImportFocus::Answer => {
                if handle_autocomplete_key(
                    &mut self.answer,
                    &mut self.suggestion,
                    &data.accounts,
                    key,
                ) {
                    return Reaction::Handled;
                }
                if key.code == KeyCode::Enter {
                    let typed = Answer::Account(self.answer.clone());
                    return self.answer_current(typed);
                }
            }
            ImportFocus::Rows => {
                let rows = self.session.as_ref().map_or(0, |s| s.rows().len());
                if move_selection(&mut self.selected, rows, key) {
                    return Reaction::Handled;
                }
                if matches!(key.code, KeyCode::Enter | KeyCode::Char('e')) && is_plain(key) {
                    self.open_row_editor();
                    return Reaction::Handled;
                }
            }
            ImportFocus::Import => {
                if key.code == KeyCode::Enter {
                    return self.import(data);
                }
            }
        }
        let rows = self.session.as_ref().map_or(0, |s| s.rows().len());
        if move_selection(&mut self.scroll, rows, key) {
            return Reaction::Handled;
        }
        Reaction::Ignored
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
                index: self.selected,
                form: session.row_form(self.selected),
                focus: RowField::Date,
                suggestion: 0,
            });
        }
    }

    fn save_row(&mut self) -> Reaction {
        let (Some(editor), Some(session)) = (&self.row_editor, &mut self.session) else {
            return Reaction::Handled;
        };
        match session.edit_row(editor.index, &editor.form) {
            Ok(()) => {
                self.row_editor = None;
                self.problems.clear();
                Reaction::Handled
            }
            Err(error) => Reaction::Error(error.to_string()),
        }
    }

    /// Keys for the open rename dialog or row editor; `None` when neither
    /// is open.
    fn handle_dialog_key(&mut self, key: &KeyEvent, data: &Snapshot) -> Option<Reaction> {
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

    fn move_focus(&mut self, forward: bool) -> Reaction {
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
        let Some(session) = &self.session else {
            return Reaction::Error("Choose a CSV file first".to_owned());
        };
        match session.plan(&data.transactions) {
            Ok(plan) => {
                self.problems.clear();
                Reaction::Run(Command::ImportTransactions {
                    batch: plan.batch,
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

    fn press(page: &mut ImportPage, key_event: KeyEvent) -> Reaction {
        page.handle_key(&key_event, &data())
    }

    fn typed(page: &mut ImportPage, text: &str) {
        for c in text.chars() {
            press(page, ch(c));
        }
    }

    fn loaded() -> ImportPage {
        let mut page = ImportPage::default();
        page.load_text(BANK);
        page
    }

    fn with_default() -> ImportPage {
        let mut page = loaded();
        typed(&mut page, "Checking");
        page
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
        fn readable_file_starts_a_session_on_the_default_box() {
            let page = loaded();
            assert_eq!(
                (page.session.map(|s| s.rows().len()), page.focus),
                (Some(2), ImportFocus::Default)
            );
        }

        #[test]
        fn missing_columns_are_listed_as_problems() {
            let mut page = ImportPage::default();
            page.load_text("Date,Amount\n11/3/2026,1\n");
            assert_eq!(
                page.problems,
                [
                    "The file is missing the Description column; it needs Date, Description (or Memo) and Amount"
                ]
            );
        }

        #[test]
        fn bad_rows_are_listed_one_per_line() {
            let mut page = ImportPage::default();
            page.load_text("Date,Description,Amount\nx,A,1\n");
            assert_eq!(
                page.problems,
                ["1 row can't be imported", "Row 2: \"x\" is not a date"]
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
            let path = std::env::temp_dir().join(format!("txn-import-{}.csv", std::process::id()));
            std::fs::write(&path, BANK).unwrap();
            let mut page = ImportPage::default();
            typed(&mut page, &path.display().to_string());
            press(&mut page, key(KeyCode::Enter));
            std::fs::remove_file(&path).unwrap();
            assert_eq!(page.session.map(|s| s.rows().len()), Some(2));
        }

        #[test]
        fn esc_closes_the_file() {
            let mut page = loaded();
            press(&mut page, key(KeyCode::Esc));
            assert_eq!((page.session, page.focus), (None, ImportFocus::Path));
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
        fn answer_box_is_not_offered_when_nothing_is_missing() {
            let mut page = with_default();
            press(&mut page, ctrl('a'));
            assert_eq!(
                page.focusable(),
                [
                    ImportFocus::Path,
                    ImportFocus::Default,
                    ImportFocus::Rows,
                    ImportFocus::Import
                ]
            );
        }
    }

    mod renaming_rows {
        use super::*;

        const SHOPS: &str = "Date,Description,Amount\n\
            11/3/2026,AMAZON MKTP US,-5\n\
            11/4/2026,Amazon.com,-6\n\
            11/5/2026,Coffee,-7\n";

        fn opened() -> ImportPage {
            let mut page = ImportPage::default();
            page.load_text(SHOPS);
            press(&mut page, ctrl('r'));
            page
        }

        #[test]
        fn ctrl_r_opens_the_dialog() {
            assert!(opened().rename.is_some());
        }

        #[test]
        fn ctrl_r_without_a_file_does_nothing() {
            let mut page = ImportPage::default();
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
            assert_eq!((page.rename, page.session.is_some()), (None, true));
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
                page.row_editor.map(|e| (e.index, e.form.memo)),
                Some((1, "PAYROLL".into()))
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
                editor.focus = RowField::To;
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
            assert!(page.session.is_some());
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
            page.imported();
            assert_eq!((page.session, page.focus), (None, ImportFocus::Path));
        }
    }
}
