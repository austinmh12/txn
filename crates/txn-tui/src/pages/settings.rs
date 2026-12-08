//! Settings page: the startup tab and deleting all data behind a typed
//! confirmation.

use ratatui::crossterm::event::{KeyCode, KeyEvent};

use crate::app::Page;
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

/// An item of the Settings page, in display order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SettingsItem {
    /// The page shown on launch.
    #[default]
    StartPage,
    /// Deleting all data.
    DeleteAll,
}

/// State of the Settings page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettingsPage {
    /// The highlighted item.
    pub selected: SettingsItem,
    /// Open "type DELETE to confirm" dialog: the text typed so far.
    pub confirm: Option<String>,
}

impl SettingsPage {
    /// Handles a key given the current startup tab `start_page`: ↑/↓ select
    /// an item; on the startup tab ←/→ (or Space) pick the previous/next
    /// page; `d`/Delete, or Enter on "Delete all data", opens the delete-all
    /// dialog. In the dialog, typing edits, Enter confirms only when exactly
    /// [`CONFIRM_WORD`] was typed and Esc cancels.
    pub fn handle_key(&mut self, key: &KeyEvent, start_page: Page) -> Reaction {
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
        match (key.code, self.selected) {
            (KeyCode::Char('d') | KeyCode::Delete, _)
            | (KeyCode::Enter, SettingsItem::DeleteAll) => {
                self.confirm = Some(String::new());
                Reaction::Handled
            }
            (KeyCode::Up, _) => {
                self.selected = SettingsItem::StartPage;
                Reaction::Handled
            }
            (KeyCode::Down, _) => {
                self.selected = SettingsItem::DeleteAll;
                Reaction::Handled
            }
            (KeyCode::Right | KeyCode::Char(' '), SettingsItem::StartPage) => {
                Reaction::SetStartPage(start_page.cycled(true))
            }
            (KeyCode::Left, SettingsItem::StartPage) => {
                Reaction::SetStartPage(start_page.cycled(false))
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

    /// Sends `key` to `page` with Summary as the startup tab.
    fn press(page: &mut SettingsPage, key: &KeyEvent) -> Reaction {
        page.handle_key(key, Page::Summary)
    }

    /// Page with the dialog open and `text` typed.
    fn typed(text: &str) -> SettingsPage {
        let mut page = SettingsPage::default();
        press(&mut page, &ch('d'));
        for c in text.chars() {
            press(&mut page, &ch(c));
        }
        page
    }

    /// Page with "Delete all data" selected.
    fn on_delete_all() -> SettingsPage {
        let mut page = SettingsPage::default();
        press(&mut page, &key(KeyCode::Down));
        page
    }

    mod startup_tab {
        use super::*;

        #[test]
        fn is_selected_first() {
            assert_eq!(SettingsPage::default().selected, SettingsItem::StartPage);
        }

        #[test]
        fn right_picks_the_next_page() {
            assert_eq!(
                SettingsPage::default().handle_key(&key(KeyCode::Right), Page::Entry),
                Reaction::SetStartPage(Page::Lookahead)
            );
        }

        #[test]
        fn left_picks_the_previous_page() {
            assert_eq!(
                SettingsPage::default().handle_key(&key(KeyCode::Left), Page::Entry),
                Reaction::SetStartPage(Page::Details)
            );
        }

        #[test]
        fn space_picks_the_next_page() {
            assert_eq!(
                SettingsPage::default().handle_key(&ch(' '), Page::Settings),
                Reaction::SetStartPage(Page::Summary)
            );
        }

        #[test]
        fn enter_does_not_open_the_dialog() {
            let mut page = SettingsPage::default();
            press(&mut page, &key(KeyCode::Enter));
            assert_eq!(page.confirm, None);
        }

        #[test]
        fn arrows_do_nothing_on_delete_all() {
            assert_eq!(
                press(&mut on_delete_all(), &key(KeyCode::Right)),
                Reaction::Ignored
            );
        }

        #[test]
        fn arrows_in_the_dialog_do_not_change_it() {
            assert!(!matches!(
                press(&mut typed(""), &key(KeyCode::Right)),
                Reaction::SetStartPage(_)
            ));
        }
    }

    mod selection {
        use super::*;

        #[test]
        fn down_selects_delete_all() {
            assert_eq!(on_delete_all().selected, SettingsItem::DeleteAll);
        }

        #[test]
        fn down_stays_on_the_last_item() {
            let mut page = on_delete_all();
            press(&mut page, &key(KeyCode::Down));
            assert_eq!(page.selected, SettingsItem::DeleteAll);
        }

        #[test]
        fn up_selects_the_startup_tab() {
            let mut page = on_delete_all();
            press(&mut page, &key(KeyCode::Up));
            assert_eq!(page.selected, SettingsItem::StartPage);
        }

        #[test]
        fn moving_is_handled() {
            assert_eq!(
                press(&mut SettingsPage::default(), &key(KeyCode::Down)),
                Reaction::Handled
            );
        }

        #[test]
        fn d_opens_the_dialog_from_the_startup_tab() {
            let mut page = SettingsPage::default();
            press(&mut page, &ch('d'));
            assert_eq!(page.confirm, Some(String::new()));
        }
    }

    #[test]
    fn d_opens_the_dialog() {
        assert_eq!(typed("").confirm, Some(String::new()));
    }

    #[test]
    fn enter_on_delete_all_opens_the_dialog() {
        let mut page = on_delete_all();
        press(&mut page, &key(KeyCode::Enter));
        assert_eq!(page.confirm, Some(String::new()));
    }

    #[test]
    fn delete_key_opens_the_dialog() {
        let mut page = SettingsPage::default();
        press(&mut page, &key(KeyCode::Delete));
        assert_eq!(page.confirm, Some(String::new()));
    }

    #[test]
    fn opening_the_dialog_runs_nothing() {
        let mut page = SettingsPage::default();
        assert_eq!(press(&mut page, &ch('d')), Reaction::Handled);
    }

    #[test]
    fn q_outside_the_dialog_is_ignored() {
        assert_eq!(
            press(&mut SettingsPage::default(), &ch('q')),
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
        assert_eq!(press(&mut page, &ch('q')), Reaction::Handled);
    }

    #[test]
    fn typing_delete_and_enter_resets_all_data() {
        let mut page = typed(CONFIRM_WORD);
        assert_eq!(
            press(&mut page, &key(KeyCode::Enter)),
            Reaction::Run(Command::ResetAll)
        );
    }

    #[test]
    fn surrounding_spaces_are_allowed() {
        let mut page = typed(" DELETE ");
        assert_eq!(
            press(&mut page, &key(KeyCode::Enter)),
            Reaction::Run(Command::ResetAll)
        );
    }

    #[test]
    fn enter_without_typing_is_refused() {
        let mut page = typed("");
        assert_eq!(
            press(&mut page, &key(KeyCode::Enter)),
            Reaction::Error(mistyped_message())
        );
    }

    #[test]
    fn lowercase_word_is_refused() {
        let mut page = typed("delete");
        assert_eq!(
            press(&mut page, &key(KeyCode::Enter)),
            Reaction::Error(mistyped_message())
        );
    }

    #[test]
    fn y_does_not_confirm() {
        let mut page = typed("y");
        assert_eq!(
            press(&mut page, &key(KeyCode::Enter)),
            Reaction::Error(mistyped_message())
        );
    }

    #[test]
    fn refused_enter_keeps_the_dialog_open() {
        let mut page = typed("nope");
        press(&mut page, &key(KeyCode::Enter));
        assert_eq!(page.confirm, Some("nope".into()));
    }

    #[test]
    fn esc_closes_the_dialog() {
        let mut page = typed("DELETE");
        press(&mut page, &key(KeyCode::Esc));
        assert_eq!(page.confirm, None);
    }

    #[test]
    fn esc_does_not_run_anything() {
        let mut page = typed("DELETE");
        assert_eq!(press(&mut page, &key(KeyCode::Esc)), Reaction::Handled);
    }

    #[test]
    fn ctrl_d_does_not_open_the_dialog() {
        let mut page = SettingsPage::default();
        press(&mut page, &ctrl('d'));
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
