//! Summary page: start and end balances of tracked accounts for a chosen month.

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::Month;

use crate::prompt::{NamePrompt, PromptKey};
use crate::reaction::Reaction;
use crate::text::is_plain;

/// Shown when a typed month cannot be read.
pub const BAD_MONTH: &str = "Enter a month as M/YYYY or YYYY-MM";

/// State of the Summary page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryPage {
    /// The month shown.
    pub month: Month,
    /// Open "go to month" prompt.
    pub prompt: Option<NamePrompt<()>>,
}

impl SummaryPage {
    /// Shows the month containing `today`.
    pub fn new(today: NaiveDate) -> Self {
        Self {
            month: Month::containing(today),
            prompt: None,
        }
    }

    /// Handles a key: ←→ change month, ↑↓ change year, `t` jumps to this
    /// month and `g`/Enter opens a prompt to type one.
    pub fn handle_key(&mut self, key: &KeyEvent, today: NaiveDate) -> Reaction {
        if let Some(prompt) = &mut self.prompt {
            return match prompt.handle_key(key) {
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
            };
        }
        if !is_plain(key) {
            return Reaction::Ignored;
        }
        self.month = match key.code {
            KeyCode::Left => self.month.previous(),
            KeyCode::Right => self.month.next(),
            KeyCode::Up => self.month.add_years(1),
            KeyCode::Down => self.month.add_years(-1),
            KeyCode::Char('t') => Month::containing(today),
            KeyCode::Char('g') | KeyCode::Enter => {
                let current = format!("{}/{}", self.month.number(), self.month.year());
                self.prompt = Some(NamePrompt::rename((), &current));
                return Reaction::Handled;
            }
            _ => return Reaction::Ignored,
        };
        Reaction::Handled
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{ch, key, today};

    fn month(year: i32, number: u32) -> Month {
        Month::new(year, number).unwrap()
    }

    fn press(page: &mut SummaryPage, key_event: &KeyEvent) -> Reaction {
        page.handle_key(key_event, today())
    }

    fn after(keys: &[KeyEvent]) -> SummaryPage {
        let mut page = SummaryPage::new(today());
        for k in keys {
            press(&mut page, k);
        }
        page
    }

    #[test]
    fn starts_on_this_month() {
        assert_eq!(SummaryPage::new(today()).month, month(2026, 11));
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
    fn up_shows_next_year() {
        assert_eq!(after(&[key(KeyCode::Up)]).month, month(2027, 11));
    }

    #[test]
    fn down_shows_previous_year() {
        assert_eq!(after(&[key(KeyCode::Down)]).month, month(2025, 11));
    }

    #[test]
    fn t_returns_to_this_month() {
        let keys = [key(KeyCode::Down), key(KeyCode::Left), ch('t')];
        assert_eq!(after(&keys).month, month(2026, 11));
    }

    #[test]
    fn g_opens_prompt_with_current_month() {
        let page = after(&[key(KeyCode::Left), ch('g')]);
        assert_eq!(page.prompt.map(|p| p.text), Some("10/2026".into()));
    }

    #[test]
    fn typed_month_is_shown_after_enter() {
        let mut page = after(&[ch('g')]);
        page.prompt = Some(NamePrompt::rename((), "2024-02"));
        press(&mut page, &key(KeyCode::Enter));
        assert_eq!((page.month, page.prompt), (month(2024, 2), None));
    }

    #[test]
    fn unreadable_month_keeps_prompt_open_with_error() {
        let mut page = after(&[ch('g')]);
        page.prompt = Some(NamePrompt::rename((), "soon"));
        assert_eq!(
            press(&mut page, &key(KeyCode::Enter)),
            Reaction::Error(BAD_MONTH.into())
        );
    }

    #[test]
    fn esc_closes_prompt_without_changing_month() {
        let page = after(&[ch('g'), key(KeyCode::Backspace), key(KeyCode::Esc)]);
        assert_eq!((page.month, page.prompt), (month(2026, 11), None));
    }

    #[test]
    fn q_is_ignored_so_it_quits() {
        let mut page = SummaryPage::new(today());
        assert_eq!(press(&mut page, &ch('q')), Reaction::Ignored);
    }

    #[test]
    fn q_in_prompt_is_typed() {
        let page = after(&[ch('g'), ch('q')]);
        assert_eq!(page.prompt.map(|p| p.text), Some("11/2026q".into()));
    }
}
