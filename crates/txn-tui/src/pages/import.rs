//! Import page: read a CSV file by path, choose a default account, answer
//! for rows still missing an account, then import.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use txn_core::Snapshot;
use txn_core::import::{Answer, ImportError, ImportSession, parse_csv};

use crate::command::Command;
use crate::fields::handle_autocomplete_key;
use crate::pages::move_selection;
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
    /// The Import button.
    Import,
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

fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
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
                [ImportFocus::Path, ImportFocus::Default, ImportFocus::Import]
            );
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
