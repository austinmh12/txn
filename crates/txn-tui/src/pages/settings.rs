//! Settings page: the startup tab, how often to sync with the database,
//! deleting all data behind a typed confirmation and signing out.

use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::sync;

use crate::command::Command;
use crate::reaction::Reaction;
use crate::settings::Settings;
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
    /// Minutes between automatic syncs with the database.
    SyncMinutes,
    /// Deleting all data.
    DeleteAll,
    /// Closing the connection and going back to the sign-in screen.
    SignOut,
}

impl SettingsItem {
    /// Every item, in display order.
    pub const ALL: [Self; 4] = [
        Self::StartPage,
        Self::SyncMinutes,
        Self::DeleteAll,
        Self::SignOut,
    ];

    /// The item `step` places below (positive) or above, stopping at the
    /// first and last.
    fn moved(self, step: isize) -> Self {
        let index = Self::ALL.iter().position(|&item| item == self).unwrap_or(0);
        let last = Self::ALL.len() - 1;
        Self::ALL[index.saturating_add_signed(step).min(last)]
    }
}

/// State of the Settings page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsPage {
    /// The highlighted item.
    pub selected: SettingsItem,
    /// Open "type DELETE to confirm" dialog: the text typed so far.
    pub confirm: Option<String>,
    /// Text of the "Sync every … minutes" input as typed.
    pub sync_input: String,
}

impl Default for SettingsPage {
    fn default() -> Self {
        Self {
            selected: SettingsItem::default(),
            confirm: None,
            sync_input: sync::DEFAULT_MINUTES.to_string(),
        }
    }
}

impl SettingsPage {
    /// Handles a key given the saved `preferences`: ↑/↓ select an item; on
    /// the startup tab ←/→ (or Space) pick the previous/next page; on the
    /// sync item digits, Backspace and Ctrl+U edit the minutes, Enter applies
    /// them (an invalid value is reported and the saved one kept) and Esc
    /// puts back the saved value; `d`/Delete, or Enter on "Delete all data",
    /// opens the delete-all dialog; `s`, or Enter on "Sign out", signs out. In the dialog, typing edits, Enter
    /// confirms only when exactly [`CONFIRM_WORD`] was typed and Esc cancels.
    pub fn handle_key(&mut self, key: &KeyEvent, preferences: &Settings) -> Reaction {
        let start_page = preferences.start_page;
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
        if self.selected == SettingsItem::SyncMinutes
            && let Some(reaction) = self.handle_sync_key(key, preferences.sync_minutes)
        {
            return reaction;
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
            (KeyCode::Char('s'), _) | (KeyCode::Enter, SettingsItem::SignOut) => {
                Reaction::Run(Command::SignOut)
            }
            (KeyCode::Up, _) => {
                self.selected = self.selected.moved(-1);
                Reaction::Handled
            }
            (KeyCode::Down, _) => {
                self.selected = self.selected.moved(1);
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

    /// The sync item's keys, given the saved interval `saved`; `None` leaves
    /// the key to the rest of the page (letters stay free for `d`, `s` and
    /// `q`).
    fn handle_sync_key(&mut self, key: &KeyEvent, saved: u32) -> Option<Reaction> {
        match key.code {
            KeyCode::Enter => Some(match sync::parse_minutes(&self.sync_input) {
                Ok(minutes) => {
                    self.show_sync_minutes(minutes);
                    Reaction::SetSyncMinutes(minutes)
                }
                Err(error) => Reaction::Error(error.to_string()),
            }),
            KeyCode::Esc => {
                self.show_sync_minutes(saved);
                Some(Reaction::Handled)
            }
            // Only digits are typed, so letters stay free for the shortcuts.
            KeyCode::Char(c) if is_plain(key) && !c.is_ascii_digit() => None,
            _ => edit_text(&mut self.sync_input, key).then_some(Reaction::Handled),
        }
    }

    /// Shows the saved interval `minutes` in the sync input.
    pub fn show_sync_minutes(&mut self, minutes: u32) {
        self.sync_input = minutes.to_string();
    }

    /// Whether the sync input differs from the saved `minutes`.
    pub fn is_sync_pending(&self, minutes: u32) -> bool {
        sync::parse_minutes(&self.sync_input) != Ok(minutes)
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
    use crate::app::Page;
    use crate::test_support::{ch, ctrl, key};

    /// Sends `key` to `page` with the default settings (Summary as the
    /// startup tab, syncing every 60 minutes).
    fn press(page: &mut SettingsPage, key: &KeyEvent) -> Reaction {
        page.handle_key(key, &Settings::default())
    }

    /// Settings with `start_page` as the startup tab.
    fn starting_on(start_page: Page) -> Settings {
        Settings {
            start_page,
            ..Settings::default()
        }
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

    /// Page with "Sync every … minutes" selected.
    fn on_sync() -> SettingsPage {
        let mut page = SettingsPage::default();
        press(&mut page, &key(KeyCode::Down));
        page
    }

    /// Page with "Delete all data" selected.
    fn on_delete_all() -> SettingsPage {
        let mut page = on_sync();
        press(&mut page, &key(KeyCode::Down));
        page
    }

    /// Page with "Sign out" selected.
    fn on_sign_out() -> SettingsPage {
        let mut page = on_delete_all();
        press(&mut page, &key(KeyCode::Down));
        page
    }

    /// Page with the sync item selected, its input cleared and `text` typed.
    fn sync_typed(text: &str) -> SettingsPage {
        let mut page = on_sync();
        press(&mut page, &ctrl('u'));
        for c in text.chars() {
            press(&mut page, &ch(c));
        }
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
                SettingsPage::default().handle_key(&key(KeyCode::Right), &starting_on(Page::Entry)),
                Reaction::SetStartPage(Page::Lookahead)
            );
        }

        #[test]
        fn left_picks_the_previous_page() {
            assert_eq!(
                SettingsPage::default().handle_key(&key(KeyCode::Left), &starting_on(Page::Entry)),
                Reaction::SetStartPage(Page::Details)
            );
        }

        #[test]
        fn space_picks_the_next_page() {
            assert_eq!(
                SettingsPage::default().handle_key(&ch(' '), &starting_on(Page::Settings)),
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
        fn down_from_delete_all_selects_sign_out() {
            assert_eq!(on_sign_out().selected, SettingsItem::SignOut);
        }

        #[test]
        fn down_stays_on_the_last_item() {
            let mut page = on_sign_out();
            press(&mut page, &key(KeyCode::Down));
            assert_eq!(page.selected, SettingsItem::SignOut);
        }

        #[test]
        fn up_from_sign_out_selects_delete_all() {
            let mut page = on_sign_out();
            press(&mut page, &key(KeyCode::Up));
            assert_eq!(page.selected, SettingsItem::DeleteAll);
        }

        #[test]
        fn up_from_delete_all_selects_sync() {
            let mut page = on_delete_all();
            press(&mut page, &key(KeyCode::Up));
            assert_eq!(page.selected, SettingsItem::SyncMinutes);
        }

        #[test]
        fn up_selects_the_startup_tab() {
            let mut page = on_sync();
            press(&mut page, &key(KeyCode::Up));
            assert_eq!(page.selected, SettingsItem::StartPage);
        }

        #[test]
        fn up_stays_on_the_first_item() {
            let mut page = SettingsPage::default();
            press(&mut page, &key(KeyCode::Up));
            assert_eq!(page.selected, SettingsItem::StartPage);
        }

        #[test]
        fn down_from_the_startup_tab_selects_sync() {
            assert_eq!(on_sync().selected, SettingsItem::SyncMinutes);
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

    mod sync_minutes {
        use txn_core::sync::MinutesError;

        use super::*;

        #[test]
        fn input_starts_at_sixty() {
            assert_eq!(SettingsPage::default().sync_input, "60");
        }

        #[test]
        fn showing_saved_minutes_fills_the_input() {
            let mut page = SettingsPage::default();
            page.show_sync_minutes(15);
            assert_eq!(page.sync_input, "15");
        }

        #[test]
        fn digits_are_typed() {
            assert_eq!(sync_typed("15").sync_input, "15");
        }

        #[test]
        fn typing_runs_nothing() {
            let mut page = sync_typed("");
            assert_eq!(press(&mut page, &ch('5')), Reaction::Handled);
        }

        #[test]
        fn backspace_deletes() {
            let mut page = sync_typed("15");
            press(&mut page, &key(KeyCode::Backspace));
            assert_eq!(page.sync_input, "1");
        }

        #[test]
        fn digits_are_not_typed_on_other_items() {
            let mut page = SettingsPage::default();
            press(&mut page, &ch('5'));
            assert_eq!(page.sync_input, "60");
        }

        #[test]
        fn letters_are_left_for_shortcuts() {
            let mut page = on_sync();
            assert_eq!(press(&mut page, &ch('q')), Reaction::Ignored);
        }

        #[test]
        fn d_still_opens_the_delete_dialog() {
            let mut page = on_sync();
            press(&mut page, &ch('d'));
            assert_eq!(page.confirm, Some(String::new()));
        }

        #[test]
        fn enter_applies_a_valid_value() {
            let mut page = sync_typed("15");
            assert_eq!(
                press(&mut page, &key(KeyCode::Enter)),
                Reaction::SetSyncMinutes(15)
            );
        }

        #[test]
        fn applied_value_is_tidied() {
            let mut page = sync_typed("05");
            press(&mut page, &key(KeyCode::Enter));
            assert_eq!(page.sync_input, "5");
        }

        #[test]
        fn zero_is_refused() {
            let mut page = sync_typed("0");
            assert_eq!(
                press(&mut page, &key(KeyCode::Enter)),
                Reaction::Error(MinutesError.to_string())
            );
        }

        #[test]
        fn more_than_sixty_is_refused() {
            let mut page = sync_typed("61");
            assert_eq!(
                press(&mut page, &key(KeyCode::Enter)),
                Reaction::Error(MinutesError.to_string())
            );
        }

        #[test]
        fn blank_is_refused() {
            let mut page = sync_typed("");
            assert_eq!(
                press(&mut page, &key(KeyCode::Enter)),
                Reaction::Error(MinutesError.to_string())
            );
        }

        #[test]
        fn refused_value_stays_in_the_input() {
            let mut page = sync_typed("99");
            press(&mut page, &key(KeyCode::Enter));
            assert_eq!(page.sync_input, "99");
        }

        #[test]
        fn esc_puts_back_the_saved_value() {
            let mut page = sync_typed("99");
            page.handle_key(
                &key(KeyCode::Esc),
                &Settings {
                    sync_minutes: 20,
                    ..Settings::default()
                },
            );
            assert_eq!(page.sync_input, "20");
        }

        #[test]
        fn arrows_do_not_change_the_startup_tab() {
            assert!(!matches!(
                press(&mut on_sync(), &key(KeyCode::Right)),
                Reaction::SetStartPage(_)
            ));
        }

        #[test]
        fn typed_value_is_pending() {
            assert!(sync_typed("15").is_sync_pending(60));
        }

        #[test]
        fn saved_value_is_not_pending() {
            assert!(!sync_typed("60").is_sync_pending(60));
        }
    }

    mod sign_out {
        use super::*;

        #[test]
        fn s_signs_out() {
            assert_eq!(
                press(&mut SettingsPage::default(), &ch('s')),
                Reaction::Run(Command::SignOut)
            );
        }

        #[test]
        fn s_signs_out_from_the_sync_item() {
            assert_eq!(
                press(&mut on_sync(), &ch('s')),
                Reaction::Run(Command::SignOut)
            );
        }

        #[test]
        fn enter_on_sign_out_signs_out() {
            assert_eq!(
                press(&mut on_sign_out(), &key(KeyCode::Enter)),
                Reaction::Run(Command::SignOut)
            );
        }

        #[test]
        fn enter_on_sign_out_does_not_open_the_delete_dialog() {
            let mut page = on_sign_out();
            press(&mut page, &key(KeyCode::Enter));
            assert_eq!(page.confirm, None);
        }

        #[test]
        fn s_in_the_delete_dialog_is_typed() {
            let mut page = typed("");
            press(&mut page, &ch('s'));
            assert_eq!(page.confirm, Some("s".into()));
        }

        #[test]
        fn ctrl_s_does_not_sign_out() {
            assert_eq!(
                press(&mut SettingsPage::default(), &ctrl('s')),
                Reaction::Ignored
            );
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
