//! Details page: income and debit per category (or per tracked account) for
//! a chosen month, its year to date and all time, or broken down by month
//! across its year.

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::Snapshot;
use txn_core::details::DetailsView;

use crate::pages::month_picker::MonthPicker;
use crate::pages::move_selection;
use crate::reaction::Reaction;
use crate::text::is_plain;

/// Which table the Details page shows (a terminal is too narrow for both).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DetailsTable {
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
    pub table: DetailsTable,
    /// What the rows are: categories or tracked accounts. Kept through
    /// syncs and month changes, not saved.
    pub view: DetailsView,
    /// First table row shown (rows scrolled off the top).
    pub scroll: usize,
}

/// Table rows of a details view: per section a heading, its rows and a
/// total.
pub fn row_count(
    data: &Snapshot,
    picker: &MonthPicker,
    view: DetailsView,
    today: NaiveDate,
) -> usize {
    let details = data.details(picker.month, today, view);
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
            table: DetailsTable::Month,
            view: DetailsView::Category,
            scroll: 0,
        }
    }

    /// Handles a key: the [`MonthPicker`] keys, Tab or `v` to switch
    /// between the month and year tables, `a` to toggle between category
    /// and account rows, and ↑↓/PageUp/PageDown/Home/End to scroll.
    pub fn handle_key(&mut self, key: &KeyEvent, data: &Snapshot, today: NaiveDate) -> Reaction {
        if let Some(reaction) = self.picker.handle_key(key, today) {
            return reaction;
        }
        let rows = row_count(data, &self.picker, self.view, today);
        if move_selection(&mut self.scroll, rows, key) {
            return Reaction::Handled;
        }
        if !is_plain(key) {
            return Reaction::Ignored;
        }
        match key.code {
            KeyCode::Tab | KeyCode::Char('v') => {
                self.table = match self.table {
                    DetailsTable::Month => DetailsTable::Year,
                    DetailsTable::Year => DetailsTable::Month,
                };
                Reaction::Handled
            }
            KeyCode::Char('a') => {
                self.view = self.view.toggled();
                // The new view can have fewer rows.
                let rows = row_count(data, &self.picker, self.view, today);
                self.scroll = self.scroll.min(rows.saturating_sub(1));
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
            (page.table, page.picker.month),
            (DetailsTable::Month, Month::new(2026, 11).unwrap())
        );
    }

    #[test]
    fn tab_switches_to_year_view() {
        assert_eq!(after(&[key(KeyCode::Tab)]).table, DetailsTable::Year);
    }

    #[test]
    fn v_twice_returns_to_month_view() {
        assert_eq!(after(&[ch('v'), ch('v')]).table, DetailsTable::Month);
    }

    #[test]
    fn starts_on_category_rows() {
        assert_eq!(DetailsPage::new(today()).view, DetailsView::Category);
    }

    #[test]
    fn a_switches_to_account_rows() {
        assert_eq!(after(&[ch('a')]).view, DetailsView::Account);
    }

    #[test]
    fn a_twice_returns_to_category_rows() {
        assert_eq!(after(&[ch('a'), ch('a')]).view, DetailsView::Category);
    }

    #[test]
    fn a_keeps_the_month_and_year_table() {
        assert_eq!(
            after(&[key(KeyCode::Tab), ch('a')]).table,
            DetailsTable::Year
        );
    }

    #[test]
    fn changing_month_keeps_account_rows() {
        assert_eq!(
            after(&[ch('a'), key(KeyCode::Right), ch('t')]).view,
            DetailsView::Account
        );
    }

    #[test]
    fn a_types_into_the_month_prompt() {
        let page = after(&[ch('g'), ch('a')]);
        assert_eq!(
            (page.view, page.picker.prompt.map(|p| p.text)),
            (DetailsView::Category, Some("11/2026a".to_owned()))
        );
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
