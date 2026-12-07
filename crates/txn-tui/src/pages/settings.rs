//! Settings page: deleting all data behind a typed confirmation.

use ratatui::crossterm::event::{KeyCode, KeyEvent};

use crate::command::Command;
use crate::reaction::Reaction;
use crate::text::{edit_text, is_plain};

/// Word the user must type to confirm deleting all data.
pub const CONFIRM_WORD: &str = "DELETE";

/// What deleting all data removes, one line each in the confirmation
/// dialog.
pub const RESET_WARNING: [&str; 3] = [
    "This permanently deletes all transactions, bills, categories and accounts.",
    "The built-in \"Other\" and \"Start\" categories are kept.",
    "This cannot be undone.",
];

/// State of the Settings page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettingsPage {
    /// Open "type DELETE to confirm" dialog: the text typed so far.
    pub confirm: Option<String>,
}

impl SettingsPage {
    /// Handles a key: `d`/Delete/Enter opens the delete-all dialog; in the
    /// dialog, typing edits, Enter confirms only when exactly
    /// [`CONFIRM_WORD`] was typed and Esc cancels.
    pub fn handle_key(&mut self, key: &KeyEvent) -> Reaction {
        if let Some(text) = &mut self.confirm {
            return match key.code {
                KeyCode::Esc => {
                    self.confirm = None;
                    Reaction::Handled
                }
                KeyCode::Enter if text.trim() == CONFIRM_WORD => Reaction::Run(Command::ResetAll),
                KeyCode::Enter => Reaction::Error(mistyped_message()),
                _ => Reaction::handled_if(edit_text(text, key)),
            };
        }
        if !is_plain(key) {
            return Reaction::Ignored;
        }
        match key.code {
            KeyCode::Char('d') | KeyCode::Delete | KeyCode::Enter => {
                self.confirm = Some(String::new());
                Reaction::Handled
            }
            _ => Reaction::Ignored,
        }
    }

    /// Closes the dialog after the data was deleted.
    pub fn reset_done(&mut self) {
        self.confirm = None;
    }
}

/// Error shown when Enter is pressed without the confirmation word.
fn mistyped_message() -> String {
    format!("Type {CONFIRM_WORD} to delete all data, or press Esc to cancel")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{ch, ctrl, key};

    /// Page with the dialog open and `text` typed.
    fn typed(text: &str) -> SettingsPage {
        let mut page = SettingsPage::default();
        page.handle_key(&ch('d'));
        for c in text.chars() {
            page.handle_key(&ch(c));
        }
        page
    }

    #[test]
    fn d_opens_the_dialog() {
        assert_eq!(typed("").confirm, Some(String::new()));
    }

    #[test]
    fn enter_opens_the_dialog() {
        let mut page = SettingsPage::default();
        page.handle_key(&key(KeyCode::Enter));
        assert_eq!(page.confirm, Some(String::new()));
    }

    #[test]
    fn delete_key_opens_the_dialog() {
        let mut page = SettingsPage::default();
        page.handle_key(&key(KeyCode::Delete));
        assert_eq!(page.confirm, Some(String::new()));
    }

    #[test]
    fn opening_the_dialog_runs_nothing() {
        let mut page = SettingsPage::default();
        assert_eq!(page.handle_key(&ch('d')), Reaction::Handled);
    }

    #[test]
    fn q_outside_the_dialog_is_ignored() {
        assert_eq!(
            SettingsPage::default().handle_key(&ch('q')),
            Reaction::Ignored
        );
    }

    #[test]
    fn typing_fills_the_dialog() {
        assert_eq!(typed("DEL").confirm, Some("DEL".into()));
    }

    #[test]
    fn q_in_the_dialog_is_typed() {
        let mut page = typed("");
        assert_eq!(page.handle_key(&ch('q')), Reaction::Handled);
    }

    #[test]
    fn typing_delete_and_enter_resets_all_data() {
        let mut page = typed(CONFIRM_WORD);
        assert_eq!(
            page.handle_key(&key(KeyCode::Enter)),
            Reaction::Run(Command::ResetAll)
        );
    }

    #[test]
    fn surrounding_spaces_are_allowed() {
        let mut page = typed(" DELETE ");
        assert_eq!(
            page.handle_key(&key(KeyCode::Enter)),
            Reaction::Run(Command::ResetAll)
        );
    }

    #[test]
    fn enter_without_typing_is_refused() {
        let mut page = typed("");
        assert_eq!(
            page.handle_key(&key(KeyCode::Enter)),
            Reaction::Error(mistyped_message())
        );
    }

    #[test]
    fn lowercase_word_is_refused() {
        let mut page = typed("delete");
        assert_eq!(
            page.handle_key(&key(KeyCode::Enter)),
            Reaction::Error(mistyped_message())
        );
    }

    #[test]
    fn y_does_not_confirm() {
        let mut page = typed("y");
        assert_eq!(
            page.handle_key(&key(KeyCode::Enter)),
            Reaction::Error(mistyped_message())
        );
    }

    #[test]
    fn refused_enter_keeps_the_dialog_open() {
        let mut page = typed("nope");
        page.handle_key(&key(KeyCode::Enter));
        assert_eq!(page.confirm, Some("nope".into()));
    }

    #[test]
    fn esc_closes_the_dialog() {
        let mut page = typed("DELETE");
        page.handle_key(&key(KeyCode::Esc));
        assert_eq!(page.confirm, None);
    }

    #[test]
    fn esc_does_not_run_anything() {
        let mut page = typed("DELETE");
        assert_eq!(page.handle_key(&key(KeyCode::Esc)), Reaction::Handled);
    }

    #[test]
    fn ctrl_d_does_not_open_the_dialog() {
        let mut page = SettingsPage::default();
        page.handle_key(&ctrl('d'));
        assert_eq!(page.confirm, None);
    }

    #[test]
    fn reset_done_closes_the_dialog() {
        let mut page = typed("DELETE");
        page.reset_done();
        assert_eq!(page.confirm, None);
    }

    #[test]
    fn warning_names_everything_deleted_and_kept() {
        assert!(
            [
                "transactions",
                "bills",
                "categories",
                "accounts",
                "\"Other\"",
                "\"Start\""
            ]
            .iter()
            .all(|word| RESET_WARNING.concat().contains(word))
        );
    }
}
