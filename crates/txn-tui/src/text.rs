//! Text and date input editing.
//!
//! Text fields keep their cursor at the end: typing appends, Backspace
//! deletes the last character and Ctrl+U clears the field.

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use txn_core::format_date;

/// Applies an editing key to `text`. Returns `true` if the key was consumed.
pub fn edit_text(text: &mut String, key: &KeyEvent) -> bool {
    match key.code {
        KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => text.clear(),
        KeyCode::Char(c) if is_plain(key) => text.push(c),
        KeyCode::Backspace => {
            text.pop();
        }
        _ => return false,
    }
    true
}

/// A key without Ctrl or Alt held (Shift is allowed).
pub fn is_plain(key: &KeyEvent) -> bool {
    !key.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
}

pub use txn_core::parse_date;

/// Editable text of a date field, shown as `M/D/YYYY`; typed text may use
/// either format [`parse_date`] accepts.
///
/// While the text is unchanged ("clean"), `+`/`-` and Up/Down step the date
/// by a day and typing replaces the whole text. Once typed into ("dirty"),
/// `-` is an ordinary character and [`DateInput::commit`] parses the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DateInput {
    text: String,
    dirty: bool,
}

impl DateInput {
    /// A clean input showing `date`.
    pub fn new(date: NaiveDate) -> Self {
        Self {
            text: format_date(date),
            dirty: false,
        }
    }

    /// The text to display.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Handles a key, stepping `date` when clean. Returns `true` if consumed.
    pub fn handle_key(&mut self, date: &mut NaiveDate, key: &KeyEvent) -> bool {
        if !is_plain(key) {
            return false;
        }
        let step = match key.code {
            KeyCode::Up => Some(date.succ_opt()),
            KeyCode::Down => Some(date.pred_opt()),
            KeyCode::Char('+') if !self.dirty => Some(date.succ_opt()),
            KeyCode::Char('-') if !self.dirty => Some(date.pred_opt()),
            _ => None,
        };
        if let Some(stepped) = step {
            if let Some(stepped) = stepped {
                *date = stepped;
            }
            self.reset(*date);
            return true;
        }
        if !self.dirty && matches!(key.code, KeyCode::Char(_)) {
            self.text.clear();
        }
        let consumed = edit_text(&mut self.text, key);
        if consumed {
            self.dirty = true;
        }
        consumed
    }

    /// Parses typed text into `date`. Invalid text is reverted to the
    /// current date.
    ///
    /// # Errors
    ///
    /// A user-facing message when the text is not a date.
    pub fn commit(&mut self, date: &mut NaiveDate) -> Result<(), String> {
        if !self.dirty {
            return Ok(());
        }
        let parsed = parse_date(&self.text);
        let result = match parsed {
            Some(parsed) => {
                *date = parsed;
                Ok(())
            }
            None => Err(format!(
                "\"{}\" is not a date; use YYYY-MM-DD or MM/DD/YYYY",
                self.text.trim()
            )),
        };
        self.reset(*date);
        result
    }

    /// Discards typed text and shows `date`.
    pub fn reset(&mut self, date: NaiveDate) {
        *self = Self::new(date);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{ch, ctrl, date, key, today};

    mod edit_text {
        use super::*;

        #[test]
        fn appends_typed_character() {
            let mut text = "Nat".to_owned();
            edit_text(&mut text, &ch(' '));
            assert_eq!(text, "Nat ");
        }

        #[test]
        fn appends_shifted_character() {
            let mut text = String::new();
            edit_text(
                &mut text,
                &KeyEvent::new(KeyCode::Char('N'), KeyModifiers::SHIFT),
            );
            assert_eq!(text, "N");
        }

        #[test]
        fn backspace_removes_last_character() {
            let mut text = "Grid".to_owned();
            edit_text(&mut text, &key(KeyCode::Backspace));
            assert_eq!(text, "Gri");
        }

        #[test]
        fn ctrl_u_clears() {
            let mut text = "Grid".to_owned();
            edit_text(&mut text, &ctrl('u'));
            assert_eq!(text, "");
        }

        #[test]
        fn does_not_consume_other_control_keys() {
            let mut text = String::new();
            assert!(!edit_text(&mut text, &ctrl('s')));
        }

        #[test]
        fn does_not_consume_tab() {
            let mut text = String::new();
            assert!(!edit_text(&mut text, &key(KeyCode::Tab)));
        }
    }

    mod date_input {
        use super::*;

        fn stepped(key_event: &KeyEvent) -> NaiveDate {
            let mut current = today();
            DateInput::new(current).handle_key(&mut current, key_event);
            current
        }

        #[test]
        fn plus_steps_forward_when_clean() {
            assert_eq!(stepped(&ch('+')), date(2026, 11, 25));
        }

        #[test]
        fn minus_steps_back_when_clean() {
            assert_eq!(stepped(&ch('-')), date(2026, 11, 23));
        }

        #[test]
        fn up_steps_forward() {
            assert_eq!(stepped(&key(KeyCode::Up)), date(2026, 11, 25));
        }

        #[test]
        fn down_steps_back() {
            assert_eq!(stepped(&key(KeyCode::Down)), date(2026, 11, 23));
        }

        #[test]
        fn stepping_updates_text() {
            let mut current = today();
            let mut input = DateInput::new(current);
            input.handle_key(&mut current, &ch('+'));
            assert_eq!(input.text(), "11/25/2026");
        }

        #[test]
        fn typing_replaces_clean_text() {
            let mut current = today();
            let mut input = DateInput::new(current);
            input.handle_key(&mut current, &ch('1'));
            assert_eq!(input.text(), "1");
        }

        #[test]
        fn minus_is_typed_when_dirty() {
            let mut current = today();
            let mut input = DateInput::new(current);
            for c in "2026-".chars() {
                input.handle_key(&mut current, &ch(c));
            }
            assert_eq!(input.text(), "2026-");
        }

        #[test]
        fn typing_does_not_change_date_before_commit() {
            let mut current = today();
            let mut input = DateInput::new(current);
            input.handle_key(&mut current, &ch('1'));
            assert_eq!(current, today());
        }

        #[test]
        fn commit_applies_typed_date() {
            let mut current = today();
            let mut input = DateInput::new(current);
            for c in "12/01/2026".chars() {
                input.handle_key(&mut current, &ch(c));
            }
            input.commit(&mut current).unwrap();
            assert_eq!(current, date(2026, 12, 1));
        }

        #[test]
        fn commit_normalises_text() {
            let mut current = today();
            let mut input = DateInput::new(current);
            for c in "12/01/2026".chars() {
                input.handle_key(&mut current, &ch(c));
            }
            input.commit(&mut current).unwrap();
            assert_eq!(input.text(), "12/1/2026");
        }

        #[test]
        fn commit_accepts_iso_text() {
            let mut current = today();
            let mut input = DateInput::new(current);
            for c in "2026-12-01".chars() {
                input.handle_key(&mut current, &ch(c));
            }
            input.commit(&mut current).unwrap();
            assert_eq!(current, date(2026, 12, 1));
        }

        #[test]
        fn commit_rejects_invalid_text() {
            let mut current = today();
            let mut input = DateInput::new(current);
            input.handle_key(&mut current, &ch('9'));
            assert!(input.commit(&mut current).is_err());
        }

        #[test]
        fn commit_reverts_invalid_text() {
            let mut current = today();
            let mut input = DateInput::new(current);
            input.handle_key(&mut current, &ch('9'));
            let _ = input.commit(&mut current);
            assert_eq!(input.text(), "11/24/2026");
        }

        #[test]
        fn commit_of_clean_input_succeeds() {
            let mut current = today();
            assert_eq!(DateInput::new(current).commit(&mut current), Ok(()));
        }
    }
}
