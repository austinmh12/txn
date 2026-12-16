//! Summary page: one month shown in three parts cycled with Tab: the
//! tracked accounts' balances (with a chart of their daily balances and the
//! Budgets panel), the month table (income and debit per category or
//! account for the month, its year to date and all time) and the year table
//! (the same rows January to December).

use std::cell::Cell;

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::Snapshot;
use txn_core::chart::ChartSelection;
use txn_core::details::{DetailsView, RowScope};

use crate::pages::month_picker::MonthPicker;
use crate::pages::move_selection;
use crate::reaction::Reaction;
use crate::text::is_plain;

/// The part of the Summary page that has the focus.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SummaryPart {
    /// Balances table, chart and Budgets panel.
    #[default]
    Balances,
    /// Month, year to date and all time per category, with pies.
    Month,
    /// January to December per category for the selected year.
    Year,
}

impl SummaryPart {
    /// The next part (`forward`) or the previous one, wrapping around.
    #[must_use]
    pub const fn cycled(self, forward: bool) -> Self {
        match (self, forward) {
            (Self::Balances, true) | (Self::Year, false) => Self::Month,
            (Self::Month, true) | (Self::Balances, false) => Self::Year,
            (Self::Year, true) | (Self::Month, false) => Self::Balances,
        }
    }

    /// Whether this part is one of the two tables.
    pub const fn is_table(self) -> bool {
        !matches!(self, Self::Balances)
    }
}

/// State of the Summary page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryPage {
    /// The month shown (by every part) and the "go to month" prompt.
    pub picker: MonthPicker,
    /// The focused part.
    pub part: SummaryPart,
    /// Highlighted account (index into the summary's lines).
    pub row: usize,
    /// Accounts plotted on the chart.
    pub chart: ChartSelection,
    /// What the table rows are: categories or tracked accounts. Kept
    /// through syncs and month changes, not saved.
    pub view: DetailsView,
    /// Which rows the tables list: only those with money this month, or
    /// all. Kept like `view`, not saved.
    pub scope: RowScope,
    /// First Year table row shown (rows scrolled off the top).
    pub scroll: usize,
    /// Selected Month table row: an index over the lines and Total rows
    /// (section headings are not selectable), explained under the table.
    pub selected: usize,
    /// First Month table row shown. Set while drawing (rendering takes
    /// `&App`) so the table scrolls only as far as keeping `selected` in view.
    pub offset: Cell<usize>,
}

/// Selectable rows of the Month table: per section its lines and total.
pub fn selectable_count(
    data: &Snapshot,
    picker: &MonthPicker,
    view: DetailsView,
    scope: RowScope,
    today: NaiveDate,
) -> usize {
    let details = data.details(picker.month, today, view);
    details
        .sections()
        .iter()
        .map(|section| {
            details
                .rows(section, scope, &data.categories, &data.accounts)
                .len()
                + 1
        })
        .sum()
}

/// Table rows of a details view: per section a heading, its rows and a
/// total.
pub fn row_count(
    data: &Snapshot,
    picker: &MonthPicker,
    view: DetailsView,
    scope: RowScope,
    today: NaiveDate,
) -> usize {
    let details = data.details(picker.month, today, view);
    details
        .sections()
        .iter()
        .map(|section| {
            details
                .rows(section, scope, &data.categories, &data.accounts)
                .len()
                + 2
        })
        .sum()
}

impl SummaryPage {
    /// Shows the month containing `today`, focused on the balances.
    pub fn new(today: NaiveDate) -> Self {
        Self {
            picker: MonthPicker::new(today),
            part: SummaryPart::Balances,
            row: 0,
            chart: ChartSelection::default(),
            view: DetailsView::Category,
            scope: RowScope::Active,
            scroll: 0,
            selected: 0,
            offset: Cell::new(0),
        }
    }

    /// Keeps the highlighted account in range after the data changed.
    pub fn clamp(&mut self, data: &Snapshot) {
        let lines = data.accounts.iter().filter(|a| a.tracked).count();
        self.row = self.row.min(lines.saturating_sub(1));
    }

    /// Handles a key: the [`MonthPicker`] keys in every part, Tab and
    /// Shift+Tab to change part, then the part's own keys. Balances: ↑↓ to
    /// pick an account, Space to show/hide it on the chart, `a` to plot the
    /// largest accounts. Tables: ↑↓/PageUp/PageDown/Home/End select a row of
    /// the Month table (it is explained under the table) or scroll the Year
    /// table, `a` toggles category/account rows and `s` active/all rows.
    pub fn handle_key(&mut self, key: &KeyEvent, data: &Snapshot, today: NaiveDate) -> Reaction {
        if let Some(reaction) = self.picker.handle_key(key, today) {
            return reaction;
        }
        if is_plain(key) && matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
            self.part = self.part.cycled(key.code == KeyCode::Tab);
            self.scroll = 0;
            self.selected = 0;
            self.offset.set(0);
            return Reaction::Handled;
        }
        if self.part.is_table() {
            self.handle_table_key(key, data, today)
        } else {
            self.handle_balances_key(key, data)
        }
    }

    fn handle_balances_key(&mut self, key: &KeyEvent, data: &Snapshot) -> Reaction {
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

    fn handle_table_key(&mut self, key: &KeyEvent, data: &Snapshot, today: NaiveDate) -> Reaction {
        if self.part == SummaryPart::Month {
            let rows = selectable_count(data, &self.picker, self.view, self.scope, today);
            self.selected = self.selected.min(rows.saturating_sub(1));
            if move_selection(&mut self.selected, rows, key) {
                return Reaction::Handled;
            }
        } else {
            let rows = row_count(data, &self.picker, self.view, self.scope, today);
            if move_selection(&mut self.scroll, rows, key) {
                return Reaction::Handled;
            }
        }
        if !is_plain(key) {
            return Reaction::Ignored;
        }
        match key.code {
            KeyCode::Char('a') => self.view = self.view.toggled(),
            KeyCode::Char('s') => self.scope = self.scope.toggled(),
            _ => return Reaction::Ignored,
        }
        // The new rows can be fewer.
        let rows = row_count(data, &self.picker, self.view, self.scope, today);
        self.scroll = self.scroll.min(rows.saturating_sub(1));
        let selectable = selectable_count(data, &self.picker, self.view, self.scope, today);
        self.selected = self.selected.min(selectable.saturating_sub(1));
        Reaction::Handled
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

    fn in_part(part: SummaryPart) -> SummaryPage {
        let mut page = SummaryPage::new(today());
        page.part = part;
        page
    }

    fn pressed(mut page: SummaryPage, keys: &[KeyEvent]) -> SummaryPage {
        for k in keys {
            press(&mut page, k);
        }
        page
    }

    fn shift_tab() -> KeyEvent {
        key(KeyCode::BackTab)
    }

    #[test]
    fn starts_on_the_balances() {
        assert_eq!(SummaryPage::new(today()).part, SummaryPart::Balances);
    }

    #[test]
    fn tab_goes_balances_month_year_and_around() {
        let tab = key(KeyCode::Tab);
        let parts: Vec<SummaryPart> = (1..=3).map(|n| after(&vec![tab; n]).part).collect();
        assert_eq!(
            parts,
            [SummaryPart::Month, SummaryPart::Year, SummaryPart::Balances]
        );
    }

    #[test]
    fn shift_tab_goes_back_to_the_year_table() {
        assert_eq!(after(&[shift_tab()]).part, SummaryPart::Year);
    }

    #[test]
    fn tab_then_shift_tab_returns() {
        assert_eq!(
            after(&[key(KeyCode::Tab), shift_tab()]).part,
            SummaryPart::Balances
        );
    }

    #[test]
    fn month_keys_work_in_every_part() {
        for part in [SummaryPart::Balances, SummaryPart::Month, SummaryPart::Year] {
            let page = pressed(
                in_part(part),
                &[key(KeyCode::Left), ch('['), ch('t'), ch(']')],
            );
            assert_eq!(page.picker.month, Month::new(2027, 11).unwrap(), "{part:?}");
        }
    }

    #[test]
    fn go_to_month_prompt_opens_in_a_table_part() {
        assert!(
            pressed(in_part(SummaryPart::Year), &[ch('g')])
                .picker
                .prompt
                .is_some()
        );
    }

    #[test]
    fn tab_in_the_prompt_does_not_change_part() {
        assert_eq!(
            after(&[ch('g'), key(KeyCode::Tab)]).part,
            SummaryPart::Balances
        );
    }

    #[test]
    fn space_does_not_toggle_the_chart_in_a_table() {
        assert!(
            pressed(in_part(SummaryPart::Month), &[ch(' ')])
                .chart
                .is_automatic()
        );
    }

    #[test]
    fn down_selects_the_next_month_table_row_not_the_account_row() {
        let page = pressed(in_part(SummaryPart::Month), &[key(KeyCode::Down)]);
        assert_eq!((page.selected, page.scroll, page.row), (1, 0, 0));
    }

    #[test]
    fn down_scrolls_the_year_table() {
        let page = pressed(in_part(SummaryPart::Year), &[key(KeyCode::Down)]);
        assert_eq!((page.scroll, page.selected), (1, 0));
    }

    #[test]
    fn tab_resets_the_selected_row() {
        let page = pressed(
            in_part(SummaryPart::Month),
            &[key(KeyCode::Down), key(KeyCode::Tab)],
        );
        assert_eq!(page.selected, 0);
    }

    #[test]
    fn a_selected_row_past_the_end_is_pulled_back_when_rows_shrink() {
        let mut page = in_part(SummaryPart::Month);
        page.selected = 40;
        press(&mut page, &ch('a'));
        assert!(page.selected < 40);
    }

    #[test]
    fn down_in_the_balances_leaves_the_scroll() {
        assert_eq!(after(&[key(KeyCode::Down)]).scroll, 0);
    }

    #[test]
    fn a_switches_table_rows_to_accounts() {
        assert_eq!(
            pressed(in_part(SummaryPart::Month), &[ch('a')]).view,
            DetailsView::Account
        );
    }

    #[test]
    fn a_in_the_balances_keeps_category_rows() {
        assert_eq!(after(&[ch('a')]).view, DetailsView::Category);
    }

    #[test]
    fn s_in_the_balances_keeps_active_rows() {
        assert_eq!(after(&[ch('s')]).scope, RowScope::Active);
    }

    #[test]
    fn s_shows_all_rows_and_twice_returns() {
        let once = pressed(in_part(SummaryPart::Year), &[ch('s')]).scope;
        let twice = pressed(in_part(SummaryPart::Year), &[ch('s'), ch('s')]).scope;
        assert_eq!((once, twice), (RowScope::All, RowScope::Active));
    }

    #[test]
    fn v_is_ignored_in_a_table() {
        let mut page = in_part(SummaryPart::Month);
        assert_eq!(press(&mut page, &ch('v')), Reaction::Ignored);
    }

    #[test]
    fn scope_and_view_survive_month_changes_and_part_changes() {
        let page = pressed(
            in_part(SummaryPart::Month),
            &[
                ch('s'),
                ch('a'),
                key(KeyCode::Right),
                key(KeyCode::Tab),
                key(KeyCode::Tab),
            ],
        );
        assert_eq!(
            (page.scope, page.view),
            (RowScope::All, DetailsView::Account)
        );
    }

    #[test]
    fn all_rows_extend_selecting() {
        let all = pressed(in_part(SummaryPart::Month), &[ch('s'), key(KeyCode::End)]).selected;
        let active = pressed(in_part(SummaryPart::Month), &[key(KeyCode::End)]).selected;
        assert!(all > active);
    }

    #[test]
    fn end_selects_the_last_row() {
        // Fixture: Income has no categories, Debit and Transfers have
        // Groceries: 1 + 2 + 2 selectable rows (lines and totals), so the
        // last index is 4.
        assert_eq!(
            pressed(in_part(SummaryPart::Month), &[key(KeyCode::End)]).selected,
            4
        );
    }

    #[test]
    fn end_scrolls_the_year_table_to_its_last_row() {
        // 2 + (1 + 2) + (1 + 2) table rows, so the last row index is 7.
        assert_eq!(
            pressed(in_part(SummaryPart::Year), &[key(KeyCode::End)]).scroll,
            7
        );
    }

    #[test]
    fn s_types_into_the_month_prompt() {
        let page = pressed(in_part(SummaryPart::Month), &[ch('g'), ch('s')]);
        assert_eq!(page.scope, RowScope::Active);
    }

    #[test]
    fn q_is_ignored_in_a_table_so_it_quits() {
        let mut page = in_part(SummaryPart::Month);
        assert_eq!(press(&mut page, &ch('q')), Reaction::Ignored);
    }
}
