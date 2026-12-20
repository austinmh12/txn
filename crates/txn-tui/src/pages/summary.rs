//! Summary page: one month shown in three parts cycled with Tab: the
//! tracked accounts' balances (with a chart of their daily balances and the
//! Budgets panel), the month table (income and debit per category or
//! account for the month, its year to date and all time) and the year table
//! (the same rows January to December).

use std::cell::Cell;

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::chart::ChartSelection;
use txn_core::checklist::Checklist;
use txn_core::details::{Details, DetailsView, Line, RowScope, Section, toggle_group};
use txn_core::{CategoryGroupId, Snapshot, SummarySection, UserSettings};

use crate::command::{Command, SettingChange};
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

    /// The saved section that folds this whole part.
    pub const fn section(self) -> SummarySection {
        match self {
            Self::Balances => SummarySection::Balances,
            Self::Month => SummarySection::Month,
            Self::Year => SummarySection::Year,
        }
    }

    /// Whether the user folded this part.
    pub fn is_folded(self, settings: &UserSettings) -> bool {
        settings.is_folded(self.section())
    }

    /// The next (`forward`) or previous part that is not folded, wrapping
    /// around and ending on `self` when it is the only one open; `None` when
    /// every part is folded.
    pub fn next_open(self, forward: bool, settings: &UserSettings) -> Option<Self> {
        let mut part = self;
        for _ in 0..3 {
            part = part.cycled(forward);
            if !part.is_folded(settings) {
                return Some(part);
            }
        }
        None
    }
}

/// A command that saves `settings` after `change`.
fn save(settings: UserSettings, change: SettingChange) -> Reaction {
    Reaction::Run(Command::SaveSettings { settings, change })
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
    /// Category groups whose categories the tables list under them (Enter
    /// on a group row of the Month table toggles it). Kept like `view`.
    pub open_groups: Vec<CategoryGroupId>,
}

/// Selectable rows of the Month table: per section its lines and total.
pub fn selectable_count(data: &Snapshot, page: &SummaryPage, today: NaiveDate) -> usize {
    let details = data.details(page.picker.month, today, page.view);
    details
        .sections()
        .iter()
        .map(|section| page.rows(&details, section, data).len() + 1)
        .sum()
}

/// Table rows of a details view: per section a heading, its rows and a
/// total.
pub fn row_count(data: &Snapshot, page: &SummaryPage, today: NaiveDate) -> usize {
    let details = data.details(page.picker.month, today, page.view);
    details
        .sections()
        .iter()
        .map(|section| page.rows(&details, section, data).len() + 2)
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
            open_groups: Vec::new(),
        }
    }

    /// The rows the tables list for `section`: [`Details::grouped_rows`]
    /// with this page's scope and open groups.
    pub fn rows(&self, details: &Details, section: &Section, data: &Snapshot) -> Vec<Line> {
        details.grouped_rows(
            section,
            self.scope,
            &data.categories,
            &data.accounts,
            &data.category_groups,
            &self.open_groups,
        )
    }

    /// The selected Month table line (`None` on a Total row).
    fn selected_line(&self, data: &Snapshot, today: NaiveDate) -> Option<Line> {
        let details = data.details(self.picker.month, today, self.view);
        let mut remaining = self.selected;
        for section in details.sections() {
            let rows = self.rows(&details, section, data);
            if remaining < rows.len() {
                return rows.into_iter().nth(remaining);
            }
            // The Total row.
            if remaining == rows.len() {
                return None;
            }
            remaining -= rows.len() + 1;
        }
        None
    }

    /// Keeps the highlighted account in range after the data changed.
    pub fn clamp(&mut self, data: &Snapshot) {
        let lines = data.accounts.iter().filter(|a| a.tracked).count();
        self.row = self.row.min(lines.saturating_sub(1));
    }

    /// The part that has the focus: the one Tab chose unless it is folded
    /// (by `f`, the Settings page or another device), then the next open
    /// part; `None` when every part is folded.
    pub fn focused(&self, settings: &UserSettings) -> Option<SummaryPart> {
        if self.part.is_folded(settings) {
            self.part.next_open(true, settings)
        } else {
            Some(self.part)
        }
    }

    /// Moves the focus to `part`, starting its scrolling and selection over.
    fn focus_on(&mut self, part: SummaryPart) {
        self.part = part;
        self.scroll = 0;
        self.selected = 0;
        self.offset.set(0);
    }

    /// Handles a key: the [`MonthPicker`] keys in every part, Tab and
    /// Shift+Tab to change part (folded parts are skipped), `f` to fold the
    /// focused part, `u` to unfold everything and `h` to hide the first-run
    /// checklist while it shows (each saves the settings), then the part's
    /// own keys. Balances: ↑↓ to
    /// pick an account, Space to show/hide it on the chart, `a` to plot the
    /// largest accounts. Tables: ↑↓/PageUp/PageDown/Home/End select a row of
    /// the Month table (it is explained under the table) or scroll the Year
    /// table, `a` toggles category/account rows and `s` active/all rows.
    pub fn handle_key(
        &mut self,
        key: &KeyEvent,
        data: &Snapshot,
        today: NaiveDate,
        settings: &UserSettings,
    ) -> Reaction {
        if let Some(reaction) = self.picker.handle_key(key, today) {
            return reaction;
        }
        if is_plain(key)
            && let Some(reaction) = self.handle_page_key(key.code, data, settings)
        {
            return reaction;
        }
        let Some(part) = self.focused(settings) else {
            return Reaction::Ignored;
        };
        self.part = part;
        if self.part.is_table() {
            self.handle_table_key(key, data, today)
        } else {
            self.handle_balances_key(key, data)
        }
    }

    /// Tab, `f`, `u` and `h`, which work in every part.
    fn handle_page_key(
        &mut self,
        code: KeyCode,
        data: &Snapshot,
        settings: &UserSettings,
    ) -> Option<Reaction> {
        let focus = self.focused(settings);
        match (code, focus) {
            (KeyCode::Tab | KeyCode::BackTab, Some(part)) => {
                let next = part.next_open(code == KeyCode::Tab, settings)?;
                self.focus_on(next);
                Some(Reaction::Handled)
            }
            (KeyCode::Char('f'), Some(part)) => {
                let mut folded = settings.clone();
                folded.set_folded(part.section(), true);
                if let Some(next) = part.next_open(true, &folded) {
                    self.focus_on(next);
                }
                Some(save(folded, SettingChange::Folding))
            }
            (KeyCode::Char('u'), _) => {
                if settings.folded.is_empty() {
                    return Some(Reaction::Handled);
                }
                let mut open = settings.clone();
                open.unfold_all();
                Some(save(open, SettingChange::Folding))
            }
            (KeyCode::Char('h'), _) if Checklist::visible(data, settings) => {
                let hidden = UserSettings {
                    checklist_hidden: true,
                    ..settings.clone()
                };
                Some(save(hidden, SettingChange::ChecklistHidden))
            }
            _ => None,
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
            let rows = selectable_count(data, self, today);
            self.selected = self.selected.min(rows.saturating_sub(1));
            if move_selection(&mut self.selected, rows, key) {
                return Reaction::Handled;
            }
            if matches!(key.code, KeyCode::Enter | KeyCode::Char(' '))
                && let Some(group) = self.selected_line(data, today).and_then(|l| l.group())
            {
                toggle_group(&mut self.open_groups, group);
                return Reaction::Handled;
            }
        } else {
            let rows = row_count(data, self, today);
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
        let rows = row_count(data, self, today);
        self.scroll = self.scroll.min(rows.saturating_sub(1));
        let selectable = selectable_count(data, self, today);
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
        page.handle_key(key_event, &data(), today(), &UserSettings::default())
    }

    fn after(keys: &[KeyEvent]) -> SummaryPage {
        let mut page = SummaryPage::new(today());
        for k in keys {
            press(&mut page, k);
        }
        page
    }

    #[test]
    fn enter_on_a_group_row_opens_then_closes_it() {
        let data = crate::test_support::with_food_group();
        let mut page = SummaryPage::new(today());
        let settings = UserSettings::default();
        for k in [key(KeyCode::Tab), key(KeyCode::Down), key(KeyCode::Enter)] {
            page.handle_key(&k, &data, today(), &settings);
        }
        let opened = page.open_groups.clone();
        page.handle_key(&key(KeyCode::Enter), &data, today(), &settings);
        assert_eq!(
            (opened, page.open_groups),
            (vec![CategoryGroupId(7)], Vec::new())
        );
    }

    #[test]
    fn an_open_group_adds_its_categories_to_the_rows() {
        let data = crate::test_support::with_food_group();
        let mut page = SummaryPage::new(today());
        let closed = selectable_count(&data, &page, today());
        page.open_groups.push(CategoryGroupId(7));
        // Groceries is in the Debit and the Transfers section.
        assert_eq!(selectable_count(&data, &page, today()), closed + 2);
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

    mod folding {
        use super::*;

        fn folded(sections: &[SummarySection]) -> UserSettings {
            let mut settings = UserSettings::default();
            for section in sections {
                settings.set_folded(*section, true);
            }
            settings
        }

        fn press_with(page: &mut SummaryPage, k: &KeyEvent, settings: &UserSettings) -> Reaction {
            page.handle_key(k, &data(), today(), settings)
        }

        /// The settings a `Reaction::Run(SaveSettings)` saves.
        fn saved(reaction: Reaction) -> UserSettings {
            match reaction {
                Reaction::Run(Command::SaveSettings { settings, .. }) => settings,
                other => panic!("not a settings save: {other:?}"),
            }
        }

        #[test]
        fn f_folds_the_focused_part_and_saves() {
            let mut page = SummaryPage::new(today());
            let reaction = press_with(&mut page, &ch('f'), &UserSettings::default());
            assert_eq!(saved(reaction).folded, [SummarySection::Balances]);
        }

        #[test]
        fn f_moves_the_focus_to_the_next_open_part() {
            let mut page = SummaryPage::new(today());
            press_with(&mut page, &ch('f'), &UserSettings::default());
            assert_eq!(page.part, SummaryPart::Month);
        }

        #[test]
        fn f_skips_a_folded_part_when_moving_on() {
            let mut page = SummaryPage::new(today());
            press_with(&mut page, &ch('f'), &folded(&[SummarySection::Month]));
            assert_eq!(page.part, SummaryPart::Year);
        }

        #[test]
        fn f_in_the_month_part_folds_month() {
            let mut page = in_part(SummaryPart::Month);
            let reaction = press_with(&mut page, &ch('f'), &UserSettings::default());
            assert_eq!(saved(reaction).folded, [SummarySection::Month]);
        }

        #[test]
        fn f_keeps_other_folded_sections_and_other_settings() {
            let mut page = in_part(SummaryPart::Year);
            let mut settings = folded(&[SummarySection::Chart]);
            settings.pie_slices = 3;
            let saved = saved(press_with(&mut page, &ch('f'), &settings));
            assert_eq!(
                (saved.folded, saved.pie_slices),
                (vec![SummarySection::Chart, SummarySection::Year], 3)
            );
        }

        #[test]
        fn f_saves_with_the_folding_change() {
            let mut page = SummaryPage::new(today());
            let reaction = press_with(&mut page, &ch('f'), &UserSettings::default());
            assert!(matches!(
                reaction,
                Reaction::Run(Command::SaveSettings {
                    change: SettingChange::Folding,
                    ..
                })
            ));
        }

        #[test]
        fn tab_skips_a_folded_part() {
            let mut page = SummaryPage::new(today());
            press_with(
                &mut page,
                &key(KeyCode::Tab),
                &folded(&[SummarySection::Month]),
            );
            assert_eq!(page.part, SummaryPart::Year);
        }

        #[test]
        fn shift_tab_skips_a_folded_part() {
            let mut page = SummaryPage::new(today());
            press_with(
                &mut page,
                &key(KeyCode::BackTab),
                &folded(&[SummarySection::Year]),
            );
            assert_eq!(page.part, SummaryPart::Month);
        }

        #[test]
        fn tab_stays_when_it_is_the_only_open_part() {
            let mut page = SummaryPage::new(today());
            let settings = folded(&[SummarySection::Month, SummarySection::Year]);
            press_with(&mut page, &key(KeyCode::Tab), &settings);
            assert_eq!(page.part, SummaryPart::Balances);
        }

        #[test]
        fn a_folded_focus_falls_to_the_next_open_part() {
            let page = SummaryPage::new(today());
            assert_eq!(
                page.focused(&folded(&[SummarySection::Balances])),
                Some(SummaryPart::Month)
            );
        }

        #[test]
        fn nothing_is_focused_when_every_part_is_folded() {
            let page = SummaryPage::new(today());
            let all = folded(&[
                SummarySection::Balances,
                SummarySection::Month,
                SummarySection::Year,
            ]);
            assert_eq!(page.focused(&all), None);
        }

        #[test]
        fn folding_chart_or_budgets_alone_keeps_every_part() {
            let page = SummaryPage::new(today());
            let settings = folded(&[SummarySection::Chart, SummarySection::Budgets]);
            assert_eq!(page.focused(&settings), Some(SummaryPart::Balances));
        }

        #[test]
        fn u_unfolds_every_section_and_saves() {
            let mut page = SummaryPage::new(today());
            let settings = folded(&[SummarySection::Chart, SummarySection::Year]);
            let reaction = press_with(&mut page, &ch('u'), &settings);
            assert_eq!(saved(reaction).folded, Vec::<SummarySection>::new());
        }

        #[test]
        fn u_works_when_every_part_is_folded() {
            let mut page = SummaryPage::new(today());
            let all = folded(&[
                SummarySection::Balances,
                SummarySection::Month,
                SummarySection::Year,
            ]);
            assert_eq!(
                saved(press_with(&mut page, &ch('u'), &all)).folded,
                Vec::<SummarySection>::new()
            );
        }

        #[test]
        fn u_with_nothing_folded_saves_nothing() {
            let mut page = SummaryPage::new(today());
            assert_eq!(
                press_with(&mut page, &ch('u'), &UserSettings::default()),
                Reaction::Handled
            );
        }

        #[test]
        fn f_does_nothing_when_every_part_is_folded() {
            let mut page = SummaryPage::new(today());
            let all = folded(&[
                SummarySection::Balances,
                SummarySection::Month,
                SummarySection::Year,
            ]);
            assert_eq!(press_with(&mut page, &ch('f'), &all), Reaction::Ignored);
        }

        #[test]
        fn q_still_quits_when_every_part_is_folded() {
            let mut page = SummaryPage::new(today());
            let all = folded(&[
                SummarySection::Balances,
                SummarySection::Month,
                SummarySection::Year,
            ]);
            assert_eq!(press_with(&mut page, &ch('q'), &all), Reaction::Ignored);
        }

        #[test]
        fn f_typed_into_the_month_prompt_does_not_fold() {
            let mut page = SummaryPage::new(today());
            press_with(&mut page, &ch('g'), &UserSettings::default());
            let reaction = press_with(&mut page, &ch('f'), &UserSettings::default());
            assert_eq!(reaction, Reaction::Handled);
        }

        #[test]
        fn h_hides_the_checklist_for_good() {
            let mut page = SummaryPage::new(today());
            let reaction = page.handle_key(
                &ch('h'),
                &Snapshot::default(),
                today(),
                &UserSettings::default(),
            );
            assert!(saved(reaction).checklist_hidden);
        }

        #[test]
        fn h_saves_with_the_checklist_change() {
            let mut page = SummaryPage::new(today());
            let reaction = page.handle_key(
                &ch('h'),
                &Snapshot::default(),
                today(),
                &UserSettings::default(),
            );
            assert!(matches!(
                reaction,
                Reaction::Run(Command::SaveSettings {
                    change: SettingChange::ChecklistHidden,
                    ..
                })
            ));
        }

        #[test]
        fn h_is_ignored_once_the_checklist_is_hidden() {
            let mut page = SummaryPage::new(today());
            let hidden = UserSettings {
                checklist_hidden: true,
                ..UserSettings::default()
            };
            let reaction = page.handle_key(&ch('h'), &Snapshot::default(), today(), &hidden);
            assert_eq!(reaction, Reaction::Ignored);
        }
    }
}
