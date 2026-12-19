//! Per-page state and key handling. Rendering lives in [`crate::ui`].

pub mod accounts;
pub mod auto_backups;
pub mod backup;
pub mod budget;
pub mod categories;
pub mod devices;
pub mod export;
pub mod import;
pub mod lookahead;
pub mod low_balance;
pub mod month_picker;
pub mod reconcile;
pub mod rename;
pub mod repeats;
pub mod settings;
pub mod summary;
pub mod transactions;
pub mod two_factor;
pub mod undo;

use ratatui::crossterm::event::{KeyCode, KeyEvent};

use crate::text::{edit_text, is_plain};

/// A list's name filter: `/` starts typing, Enter or Esc stops.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListFilter {
    /// Text names must contain (ignoring case).
    pub text: String,
    /// Whether keys go to the filter.
    pub editing: bool,
}

impl ListFilter {
    /// Handles `/` (start typing) and, while typing, edits and Enter/Esc.
    /// Returns `true` if the key was used.
    pub fn handle_key(&mut self, key: &KeyEvent) -> bool {
        if self.editing {
            if matches!(key.code, KeyCode::Enter | KeyCode::Esc) {
                self.editing = false;
                return true;
            }
            return edit_text(&mut self.text, key);
        }
        if key.code == KeyCode::Char('/') && is_plain(key) {
            self.editing = true;
            return true;
        }
        false
    }
}

/// Moves a table selection for Up/Down/Home/End/PageUp/PageDown. Returns
/// `false` for other keys.
pub fn move_selection(selected: &mut usize, len: usize, key: &KeyEvent) -> bool {
    let last = len.saturating_sub(1);
    *selected = match key.code {
        KeyCode::Up => selected.saturating_sub(1),
        KeyCode::Down => (*selected + 1).min(last),
        KeyCode::PageUp => selected.saturating_sub(PAGE),
        KeyCode::PageDown => (*selected + PAGE).min(last),
        KeyCode::Home => 0,
        KeyCode::End => last,
        _ => return false,
    };
    true
}

/// Rows moved by PageUp/PageDown.
pub const PAGE: usize = 10;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{ch, key};

    mod list_filter {
        use super::*;

        #[test]
        fn slash_starts_typing() {
            let mut filter = ListFilter::default();
            filter.handle_key(&ch('/'));
            assert!(filter.editing);
        }

        #[test]
        fn typing_edits_the_text() {
            let mut filter = ListFilter::default();
            for c in "/gas".chars() {
                filter.handle_key(&ch(c));
            }
            assert_eq!(filter.text, "gas");
        }

        #[test]
        fn esc_stops_typing_and_keeps_the_text() {
            let mut filter = ListFilter::default();
            for c in "/g".chars() {
                filter.handle_key(&ch(c));
            }
            filter.handle_key(&key(KeyCode::Esc));
            assert_eq!((filter.editing, filter.text.as_str()), (false, "g"));
        }

        #[test]
        fn other_keys_are_ignored_when_not_typing() {
            assert!(!ListFilter::default().handle_key(&ch('x')));
        }
    }

    mod move_selection {
        use super::*;

        fn moved(start: usize, code: KeyCode) -> usize {
            let mut selected = start;
            move_selection(&mut selected, 30, &key(code));
            selected
        }

        #[test]
        fn down_moves_one_row() {
            assert_eq!(moved(0, KeyCode::Down), 1);
        }

        #[test]
        fn up_stops_at_first_row() {
            assert_eq!(moved(0, KeyCode::Up), 0);
        }

        #[test]
        fn down_stops_at_last_row() {
            assert_eq!(moved(29, KeyCode::Down), 29);
        }

        #[test]
        fn page_down_moves_a_page() {
            assert_eq!(moved(0, KeyCode::PageDown), PAGE);
        }

        #[test]
        fn end_moves_to_last_row() {
            assert_eq!(moved(0, KeyCode::End), 29);
        }

        #[test]
        fn other_keys_are_not_consumed() {
            let mut selected = 0;
            assert!(!move_selection(&mut selected, 30, &ch('x')));
        }
    }
}
