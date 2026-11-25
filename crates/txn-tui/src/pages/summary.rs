//! Summary page: start and end balances of tracked accounts for a chosen
//! month, and a chart of their daily balances.

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::chart::ChartSelection;
use txn_core::{Month, Snapshot};

use crate::pages::move_selection;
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
    /// Highlighted account (index into the summary's lines).
    pub row: usize,
    /// Accounts plotted on the chart.
    pub chart: ChartSelection,
    /// Open "go to month" prompt.
    pub prompt: Option<NamePrompt<()>>,
}

impl SummaryPage {
    /// Shows the month containing `today`.
    pub fn new(today: NaiveDate) -> Self {
        Self {
            month: Month::containing(today),
            row: 0,
            chart: ChartSelection::default(),
            prompt: None,
        }
    }

    /// Keeps the highlighted account in range after the data changed.
    pub fn clamp(&mut self, data: &Snapshot) {
        let lines = data.accounts.iter().filter(|a| a.tracked).count();
        self.row = self.row.min(lines.saturating_sub(1));
    }

    /// Handles a key: ←→ change month, `[`/`]` change year, `t` jumps to
    /// this month, `g` opens a prompt to type one, ↑↓ pick an account,
    /// Space shows/hides it on the chart and `a` plots the largest accounts.
    pub fn handle_key(&mut self, key: &KeyEvent, data: &Snapshot, today: NaiveDate) -> Reaction {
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
        let lines = data.accounts.iter().filter(|a| a.tracked).count();
        if move_selection(&mut self.row, lines, key) {
            return Reaction::Handled;
        }
        if !is_plain(key) {
            return Reaction::Ignored;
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
                return Reaction::Handled;
            }
            KeyCode::Char(' ') => return self.toggle_highlighted(data),
            KeyCode::Char('a') => {
                self.chart.reset();
                return Reaction::Handled;
            }
            _ => return Reaction::Ignored,
        };
        Reaction::Handled
    }

    fn toggle_highlighted(&mut self, data: &Snapshot) -> Reaction {
        let summary = data.month_summary(self.month);
        let Some(line) = summary.lines.get(self.row) else {
            return Reaction::Handled;
        };
        match self.chart.toggle(line.account.id, &summary) {
            Ok(()) => Reaction::Handled,
            Err(full) => Reaction::Error(full.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use txn_core::AccountId;

    use super::*;
    use crate::test_support::{ch, data, key, today};

    fn month(year: i32, number: u32) -> Month {
        Month::new(year, number).unwrap()
    }

    fn press(page: &mut SummaryPage, key_event: &KeyEvent) -> Reaction {
        page.handle_key(key_event, &data(), today())
    }

    fn after(keys: &[KeyEvent]) -> SummaryPage {
        let mut page = SummaryPage::new(today());
        for k in keys {
            press(&mut page, k);
        }
        page
    }

    fn charted(page: &SummaryPage, id: i64) -> bool {
        let summary = data().month_summary(page.month);
        page.chart.slot_of(AccountId(id), &summary).is_some()
    }

    mod month_picker {
        use super::*;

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
        fn q_in_prompt_is_typed() {
            let page = after(&[ch('g'), ch('q')]);
            assert_eq!(page.prompt.map(|p| p.text), Some("11/2026q".into()));
        }
    }

    mod chart {
        use super::*;

        #[test]
        fn down_highlights_next_account() {
            assert_eq!(after(&[key(KeyCode::Down)]).row, 1);
        }

        #[test]
        fn down_stops_at_last_tracked_account() {
            let page = after(&[key(KeyCode::Down), key(KeyCode::Down), key(KeyCode::Down)]);
            assert_eq!(page.row, 1);
        }

        #[test]
        fn largest_accounts_are_charted_at_first() {
            let page = SummaryPage::new(today());
            assert!(charted(&page, 1) && charted(&page, 2));
        }

        #[test]
        fn space_hides_highlighted_account() {
            // Row 0 is Ally Savings (id 2); accounts are alphabetical.
            assert!(!charted(&after(&[ch(' ')]), 2));
        }

        #[test]
        fn space_twice_shows_it_again() {
            assert!(charted(&after(&[ch(' '), ch(' ')]), 2));
        }

        #[test]
        fn space_leaves_other_accounts_charted() {
            assert!(charted(&after(&[ch(' ')]), 1));
        }

        #[test]
        fn a_returns_to_largest_accounts() {
            assert!(after(&[ch(' '), ch('a')]).chart.is_automatic());
        }

        #[test]
        fn clamp_keeps_row_in_range() {
            let mut page = SummaryPage::new(today());
            page.row = 9;
            page.clamp(&data());
            assert_eq!(page.row, 1);
        }
    }

    #[test]
    fn q_is_ignored_so_it_quits() {
        let mut page = SummaryPage::new(today());
        assert_eq!(press(&mut page, &ch('q')), Reaction::Ignored);
    }
}
