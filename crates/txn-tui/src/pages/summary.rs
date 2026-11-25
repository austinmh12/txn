//! Summary page: start and end balances of tracked accounts for a chosen
//! month, and a chart of their daily balances.

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::Snapshot;
use txn_core::chart::ChartSelection;

use crate::pages::month_picker::MonthPicker;
use crate::pages::move_selection;
use crate::reaction::Reaction;
use crate::text::is_plain;

/// State of the Summary page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryPage {
    /// The month shown and the "go to month" prompt.
    pub picker: MonthPicker,
    /// Highlighted account (index into the summary's lines).
    pub row: usize,
    /// Accounts plotted on the chart.
    pub chart: ChartSelection,
}

impl SummaryPage {
    /// Shows the month containing `today`.
    pub fn new(today: NaiveDate) -> Self {
        Self {
            picker: MonthPicker::new(today),
            row: 0,
            chart: ChartSelection::default(),
        }
    }

    /// Keeps the highlighted account in range after the data changed.
    pub fn clamp(&mut self, data: &Snapshot) {
        let lines = data.accounts.iter().filter(|a| a.tracked).count();
        self.row = self.row.min(lines.saturating_sub(1));
    }

    /// Handles a key: the [`MonthPicker`] keys, ↑↓ to pick an account,
    /// Space to show/hide it on the chart and `a` to plot the largest
    /// accounts.
    pub fn handle_key(&mut self, key: &KeyEvent, data: &Snapshot, today: NaiveDate) -> Reaction {
        if let Some(reaction) = self.picker.handle_key(key, today) {
            return reaction;
        }
        let lines = data.accounts.iter().filter(|a| a.tracked).count();
        if move_selection(&mut self.row, lines, key) {
            return Reaction::Handled;
        }
        if !is_plain(key) {
            return Reaction::Ignored;
        }
        match key.code {
            KeyCode::Char(' ') => self.toggle_highlighted(data),
            KeyCode::Char('a') => {
                self.chart.reset();
                Reaction::Handled
            }
            _ => Reaction::Ignored,
        }
    }

    fn toggle_highlighted(&mut self, data: &Snapshot) -> Reaction {
        let summary = data.month_summary(self.picker.month);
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
    use txn_core::{AccountId, Month};

    use super::*;
    use crate::test_support::{ch, data, key, today};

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
        let summary = data().month_summary(page.picker.month);
        page.chart.slot_of(AccountId(id), &summary).is_some()
    }

    #[test]
    fn left_shows_previous_month() {
        assert_eq!(
            after(&[key(KeyCode::Left)]).picker.month,
            Month::new(2026, 10).unwrap()
        );
    }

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
    fn space_in_prompt_is_typed_not_toggled() {
        let page = after(&[ch('g'), ch(' ')]);
        assert!(page.chart.is_automatic());
    }

    #[test]
    fn clamp_keeps_row_in_range() {
        let mut page = SummaryPage::new(today());
        page.row = 9;
        page.clamp(&data());
        assert_eq!(page.row, 1);
    }

    #[test]
    fn q_is_ignored_so_it_quits() {
        let mut page = SummaryPage::new(today());
        assert_eq!(press(&mut page, &ch('q')), Reaction::Ignored);
    }
}
