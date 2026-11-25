//! Per-page state and key handling. Rendering lives in [`crate::ui`].

pub mod accounts;
pub mod bills;
pub mod categories;
pub mod details;
pub mod import;
pub mod month_picker;
pub mod summary;
pub mod transactions;

use ratatui::crossterm::event::{KeyCode, KeyEvent};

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
