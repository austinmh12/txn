//! The month and year picker shared by the Summary and Details pages.

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::Month;

use crate::prompt::{NamePrompt, PromptKey};
use crate::reaction::Reaction;
use crate::text::is_plain;

/// Shown when a typed month cannot be read.
pub const BAD_MONTH: &str = "Enter a month as M/YYYY or YYYY-MM";

/// Footer hint while the "go to month" prompt is open.
pub const PROMPT_HINT: &str = "Enter go · Esc cancel";

/// Title of the "go to month" prompt.
pub const PROMPT_TITLE: &str = "Go to Month (M/YYYY)";

/// A selected month plus the optional "go to month" prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonthPicker {
    /// The month shown.
    pub month: Month,
    /// Open "go to month" prompt.
    pub prompt: Option<NamePrompt<()>>,
}

impl MonthPicker {
    /// Shows the month containing `today`.
    pub fn new(today: NaiveDate) -> Self {
        Self {
            month: Month::containing(today),
            prompt: None,
        }
    }

    /// Handles a picker key: ←→ change month, `[`/`]` change year, `t`
    /// jumps to this month and `g` opens a prompt to type one. While the
    /// prompt is open it takes every key. `None` for keys it does not use.
    pub fn handle_key(&mut self, key: &KeyEvent, today: NaiveDate) -> Option<Reaction> {
        if let Some(prompt) = &mut self.prompt {
            return Some(match prompt.handle_key(key) {
                PromptKey::Edited => Reaction::Handled,
                PromptKey::Ignored => Reaction::Ignored,
                PromptKey::Cancel => {
                    self.prompt = None;
                    Reaction::Handled
                }
                PromptKey::Submit => match Month::parse(&prompt.text) {
                    Some(month) => {
                        self.month = month;
                        self.prompt = None;
                        Reaction::Handled
                    }
                    None => Reaction::Error(BAD_MONTH.to_owned()),
                },
            });
        }
        if !is_plain(key) {
            return None;
        }
        self.month = match key.code {
            KeyCode::Left => self.month.previous(),
            KeyCode::Right => self.month.next(),
            KeyCode::Char(']') => self.month.add_years(1),
            KeyCode::Char('[') => self.month.add_years(-1),
            KeyCode::Char('t') => Month::containing(today),
            KeyCode::Char('g') => {
                let current = format!("{}/{}", self.month.number(), self.month.year());
                self.prompt = Some(NamePrompt::rename((), &current));
                self.month
            }
            _ => return None,
        };
        Some(Reaction::Handled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{ch, key, today};

    fn month(year: i32, number: u32) -> Month {
        Month::new(year, number).unwrap()
    }

    fn after(keys: &[KeyEvent]) -> MonthPicker {
        let mut picker = MonthPicker::new(today());
        for k in keys {
            picker.handle_key(k, today());
        }
        picker
    }

    #[test]
    fn starts_on_this_month() {
        assert_eq!(MonthPicker::new(today()).month, month(2026, 11));
    }

    #[test]
    fn left_shows_previous_month() {
        assert_eq!(after(&[key(KeyCode::Left)]).month, month(2026, 10));
    }

    #[test]
    fn right_shows_next_month() {
        assert_eq!(after(&[key(KeyCode::Right)]).month, month(2026, 12));
    }

    #[test]
    fn close_bracket_shows_next_year() {
        assert_eq!(after(&[ch(']')]).month, month(2027, 11));
    }

    #[test]
    fn open_bracket_shows_previous_year() {
        assert_eq!(after(&[ch('[')]).month, month(2025, 11));
    }

    #[test]
    fn t_returns_to_this_month() {
        let keys = [ch('['), key(KeyCode::Left), ch('t')];
        assert_eq!(after(&keys).month, month(2026, 11));
    }

    #[test]
    fn g_opens_prompt_with_current_month() {
        let picker = after(&[key(KeyCode::Left), ch('g')]);
        assert_eq!(picker.prompt.map(|p| p.text), Some("10/2026".into()));
    }

    #[test]
    fn typed_month_is_shown_after_enter() {
        let mut picker = after(&[ch('g')]);
        picker.prompt = Some(NamePrompt::rename((), "2024-02"));
        picker.handle_key(&key(KeyCode::Enter), today());
        assert_eq!((picker.month, picker.prompt), (month(2024, 2), None));
    }

    #[test]
    fn unreadable_month_keeps_prompt_open_with_error() {
        let mut picker = after(&[ch('g')]);
        picker.prompt = Some(NamePrompt::rename((), "soon"));
        assert_eq!(
            picker.handle_key(&key(KeyCode::Enter), today()),
            Some(Reaction::Error(BAD_MONTH.into()))
        );
    }

    #[test]
    fn esc_closes_prompt_without_changing_month() {
        let picker = after(&[ch('g'), key(KeyCode::Backspace), key(KeyCode::Esc)]);
        assert_eq!((picker.month, picker.prompt), (month(2026, 11), None));
    }

    #[test]
    fn q_in_prompt_is_typed() {
        let picker = after(&[ch('g'), ch('q')]);
        assert_eq!(picker.prompt.map(|p| p.text), Some("11/2026q".into()));
    }

    #[test]
    fn other_keys_are_left_to_the_page() {
        let mut picker = MonthPicker::new(today());
        assert_eq!(picker.handle_key(&ch('q'), today()), None);
    }
}
