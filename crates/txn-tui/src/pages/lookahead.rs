//! Lookahead page: tracked accounts' end-of-day balances from today through
//! a chosen number of days ahead.
//!
//! The "Days" input is always focused: digits, Backspace and Ctrl+U edit it,
//! Enter applies it and Esc puts back the applied value. Letters are left to
//! the global shortcuts (so `q` still quits). The table itself is built from
//! the [`Snapshot`](txn_core::Snapshot) when drawn, so it follows data reloads.

use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::lookahead::{DEFAULT_DAYS, parse_days};

use crate::pages::move_selection;
use crate::reaction::Reaction;
use crate::text::{edit_text, is_plain};

/// State of the Lookahead page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookaheadPage {
    /// Text of the "Days" input as typed.
    pub input: String,
    /// Days the table currently shows (the last valid input).
    pub days: u32,
    /// Highlighted row of the table (0 is today).
    pub row: usize,
    /// First account column shown, moved with Left/Right when the accounts
    /// do not all fit.
    pub column: usize,
}

impl Default for LookaheadPage {
    fn default() -> Self {
        Self {
            input: DEFAULT_DAYS.to_string(),
            days: DEFAULT_DAYS,
            row: 0,
            column: 0,
        }
    }
}

impl LookaheadPage {
    /// Rows in the table: today plus each day ahead.
    pub fn row_count(&self) -> usize {
        usize::try_from(self.days).map_or(usize::MAX, |days| days.saturating_add(1))
    }

    /// Whether the input differs from the applied number of days.
    pub fn is_pending(&self) -> bool {
        parse_days(&self.input) != Ok(self.days)
    }

    /// Handles a key: digits/Backspace/Ctrl+U edit the days, Enter applies
    /// them (an invalid value is reported and the table kept), Esc restores
    /// the applied value, Up/Down/PageUp/PageDown/Home/End move the row and
    /// Left/Right scroll through the `columns` account columns.
    pub fn handle_key(&mut self, key: &KeyEvent, columns: usize) -> Reaction {
        let rows = self.row_count();
        if move_selection(&mut self.row, rows, key) {
            return Reaction::Handled;
        }
        match key.code {
            KeyCode::Left => {
                self.column = self.column.saturating_sub(1);
                Reaction::Handled
            }
            KeyCode::Right => {
                self.column = (self.column + 1).min(columns.saturating_sub(1));
                Reaction::Handled
            }
            KeyCode::Enter => match parse_days(&self.input) {
                Ok(days) => {
                    self.days = days;
                    self.input = days.to_string();
                    self.row = self.row.min(self.row_count() - 1);
                    Reaction::Handled
                }
                Err(error) => Reaction::Error(error.to_string()),
            },
            KeyCode::Esc => {
                self.input = self.days.to_string();
                Reaction::Handled
            }
            // Only digits are typed, so letters stay free for global shortcuts.
            KeyCode::Char(c) if is_plain(key) && !c.is_ascii_digit() => Reaction::Ignored,
            _ => Reaction::handled_if(edit_text(&mut self.input, key)),
        }
    }
}

#[cfg(test)]
mod tests {
    use txn_core::lookahead::DaysError;

    use super::*;
    use crate::test_support::{ch, ctrl, key};

    impl LookaheadPage {
        /// Handles `key` with two account columns.
        fn press(&mut self, key: &KeyEvent) -> Reaction {
            self.handle_key(key, 2)
        }
    }

    /// A page after typing `text` (without pressing Enter).
    fn typed(text: &str) -> LookaheadPage {
        let mut page = LookaheadPage::default();
        page.press(&ctrl('u'));
        for c in text.chars() {
            page.press(&ch(c));
        }
        page
    }

    /// A page after typing `text` and pressing Enter, with the reaction.
    fn applied(text: &str) -> (LookaheadPage, Reaction) {
        let mut page = typed(text);
        let reaction = page.press(&key(KeyCode::Enter));
        (page, reaction)
    }

    #[test]
    fn starts_at_fourteen_days() {
        assert_eq!(LookaheadPage::default().days, 14);
    }

    #[test]
    fn input_starts_as_fourteen() {
        assert_eq!(LookaheadPage::default().input, "14");
    }

    #[test]
    fn default_has_fifteen_rows() {
        assert_eq!(LookaheadPage::default().row_count(), 15);
    }

    #[test]
    fn typing_digits_appends_to_the_input() {
        let mut page = LookaheadPage::default();
        page.press(&ch('0'));
        assert_eq!(page.input, "140");
    }

    #[test]
    fn backspace_deletes_a_digit() {
        let mut page = LookaheadPage::default();
        page.press(&key(KeyCode::Backspace));
        assert_eq!(page.input, "1");
    }

    #[test]
    fn ctrl_u_clears_the_input() {
        assert_eq!(typed("").input, "");
    }

    #[test]
    fn typing_does_not_apply_until_enter() {
        assert_eq!(typed("30").days, 14);
    }

    #[test]
    fn typed_value_is_pending() {
        assert!(typed("30").is_pending());
    }

    #[test]
    fn enter_applies_a_new_value() {
        assert_eq!(applied("30").0.days, 30);
    }

    #[test]
    fn applying_is_handled() {
        assert_eq!(applied("30").1, Reaction::Handled);
    }

    #[test]
    fn applied_value_is_not_pending() {
        assert!(!applied("30").0.is_pending());
    }

    #[test]
    fn zero_is_an_error() {
        assert_eq!(applied("0").1, Reaction::Error(DaysError.to_string()));
    }

    #[test]
    fn too_many_days_is_an_error() {
        assert_eq!(applied("366").1, Reaction::Error(DaysError.to_string()));
    }

    #[test]
    fn blank_is_an_error() {
        assert_eq!(applied("").1, Reaction::Error(DaysError.to_string()));
    }

    #[test]
    fn invalid_value_keeps_the_previous_days() {
        assert_eq!(applied("0").0.days, 14);
    }

    #[test]
    fn invalid_value_keeps_the_typed_text() {
        assert_eq!(applied("0").0.input, "0");
    }

    #[test]
    fn esc_restores_the_applied_value() {
        let mut page = typed("99");
        page.press(&key(KeyCode::Esc));
        assert_eq!(page.input, "14");
    }

    #[test]
    fn letters_are_left_for_global_shortcuts() {
        assert_eq!(LookaheadPage::default().press(&ch('q')), Reaction::Ignored);
    }

    #[test]
    fn letters_are_not_typed() {
        let mut page = LookaheadPage::default();
        page.press(&ch('x'));
        assert_eq!(page.input, "14");
    }

    #[test]
    fn down_moves_to_the_next_row() {
        let mut page = LookaheadPage::default();
        page.press(&key(KeyCode::Down));
        assert_eq!(page.row, 1);
    }

    #[test]
    fn page_down_stops_at_the_last_row() {
        let mut page = LookaheadPage::default();
        page.press(&key(KeyCode::PageDown));
        page.press(&key(KeyCode::PageDown));
        assert_eq!(page.row, 14);
    }

    #[test]
    fn fewer_days_pulls_the_row_back_into_range() {
        let mut page = LookaheadPage::default();
        page.press(&key(KeyCode::End));
        page.press(&ctrl('u'));
        page.press(&ch('3'));
        page.press(&key(KeyCode::Enter));
        assert_eq!(page.row, 3);
    }

    #[test]
    fn right_scrolls_to_the_next_column() {
        let mut page = LookaheadPage::default();
        page.press(&key(KeyCode::Right));
        assert_eq!(page.column, 1);
    }

    #[test]
    fn right_stops_at_the_last_column() {
        let mut page = LookaheadPage::default();
        page.press(&key(KeyCode::Right));
        page.press(&key(KeyCode::Right));
        assert_eq!(page.column, 1);
    }

    #[test]
    fn left_stops_at_the_first_column() {
        let mut page = LookaheadPage::default();
        page.press(&key(KeyCode::Left));
        assert_eq!(page.column, 0);
    }
}
