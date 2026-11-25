//! Details page: income and debit per category for a chosen month, its
//! year to date and all time, or broken down by month across its year.

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::Snapshot;

use crate::pages::month_picker::MonthPicker;
use crate::pages::move_selection;
use crate::reaction::Reaction;
use crate::text::is_plain;

/// Which table the Details page shows (a terminal is too narrow for both).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DetailsView {
    /// Month, year to date and all time per category, with share bars.
    #[default]
    Month,
    /// January to December per category for the selected year.
    Year,
}

/// State of the Details page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailsPage {
    /// The month shown and the "go to month" prompt.
    pub picker: MonthPicker,
    /// The table shown.
    pub view: DetailsView,
    /// First table row shown (rows scrolled off the top).
    pub scroll: usize,
}

/// Table rows of a details view: per section a heading, its categories and
/// a total.
pub fn row_count(data: &Snapshot, picker: &MonthPicker, today: NaiveDate) -> usize {
    let details = data.details(picker.month, today);
    details
        .sections()
        .iter()
        .map(|section| section.lines.len() + 2)
        .sum()
}

impl DetailsPage {
    /// Shows the month containing `today`.
    pub fn new(today: NaiveDate) -> Self {
        Self {
            picker: MonthPicker::new(today),
            view: DetailsView::Month,
            scroll: 0,
        }
    }

    /// Handles a key: the [`MonthPicker`] keys, Tab or `v` to switch
    /// between the month and year tables, and ↑↓/PageUp/PageDown/Home/End
    /// to scroll.
    pub fn handle_key(&mut self, key: &KeyEvent, data: &Snapshot, today: NaiveDate) -> Reaction {
        if let Some(reaction) = self.picker.handle_key(key, today) {
            return reaction;
        }
        if move_selection(&mut self.scroll, row_count(data, &self.picker, today), key) {
            return Reaction::Handled;
        }
        if !is_plain(key) {
            return Reaction::Ignored;
        }
        match key.code {
            KeyCode::Tab | KeyCode::Char('v') => {
                self.view = match self.view {
                    DetailsView::Month => DetailsView::Year,
                    DetailsView::Year => DetailsView::Month,
                };
                Reaction::Handled
            }
            _ => Reaction::Ignored,
        }
    }
}

#[cfg(test)]
mod tests {
    use txn_core::Month;

    use super::*;
    use crate::test_support::{ch, data, key, today};

    fn after(keys: &[KeyEvent]) -> DetailsPage {
        let mut page = DetailsPage::new(today());
        for k in keys {
            page.handle_key(k, &data(), today());
        }
        page
    }

    #[test]
    fn starts_on_month_view_of_this_month() {
        let page = DetailsPage::new(today());
        assert_eq!(
            (page.view, page.picker.month),
            (DetailsView::Month, Month::new(2026, 11).unwrap())
        );
    }

    #[test]
    fn tab_switches_to_year_view() {
        assert_eq!(after(&[key(KeyCode::Tab)]).view, DetailsView::Year);
    }

    #[test]
    fn v_twice_returns_to_month_view() {
        assert_eq!(after(&[ch('v'), ch('v')]).view, DetailsView::Month);
    }

    #[test]
    fn right_shows_next_month() {
        assert_eq!(
            after(&[key(KeyCode::Right)]).picker.month,
            Month::new(2026, 12).unwrap()
        );
    }

    #[test]
    fn down_scrolls_one_row() {
        assert_eq!(after(&[key(KeyCode::Down)]).scroll, 1);
    }

    #[test]
    fn end_scrolls_to_last_row() {
        // Fixture: Income has no categories, Debit and Transfers have
        // Groceries: 2 + (1 + 2) + (1 + 2) rows, so the last row index is 7.
        assert_eq!(after(&[key(KeyCode::End)]).scroll, 7);
    }

    #[test]
    fn q_is_ignored_so_it_quits() {
        let mut page = DetailsPage::new(today());
        assert_eq!(
            page.handle_key(&ch('q'), &data(), today()),
            Reaction::Ignored
        );
    }
}
