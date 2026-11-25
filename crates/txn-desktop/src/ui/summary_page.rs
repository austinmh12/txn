//! Summary page: a month and year picker above each tracked account's
//! balance at the start and end of that month.

use std::ops::RangeInclusive;
use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AppContext as _, Context, Div, Entity, FontWeight, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, Window, px,
};
use txn_core::{Month, MonthSummary, Movement, Snapshot, picker_years};

use crate::dates::today;
use crate::grid::Align;
use crate::ui::choice::{Choice, month_choices, year_choices};
use crate::ui::style::{change_cell, empty_note, header_cell, panel, sheet_row, text_cell};

type MonthSelect = SelectState<Vec<Choice<u32>>>;
type YearSelect = SelectState<Vec<Choice<i32>>>;

const MONEY_WIDTH: f32 = 130.;

/// The Summary page view.
pub struct SummaryPage {
    data: Rc<Snapshot>,
    month: Month,
    years: RangeInclusive<i32>,
    month_select: Entity<MonthSelect>,
    year_select: Entity<YearSelect>,
    _subscriptions: Vec<Subscription>,
}

impl SummaryPage {
    /// Creates the page showing the current month.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let month_select = cx.new(|cx| SelectState::new(month_choices(), None, window, cx));
        let year_select = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let subscriptions = vec![
            cx.subscribe_in(
                &month_select,
                window,
                |this, _, event: &SelectEvent<Vec<Choice<u32>>>, window, cx| {
                    let SelectEvent::Confirm(Some(number)) = event else {
                        return;
                    };
                    if let Some(month) = Month::new(this.month.year(), *number) {
                        this.set_month(month, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &year_select,
                window,
                |this, _, event: &SelectEvent<Vec<Choice<i32>>>, window, cx| {
                    let SelectEvent::Confirm(Some(year)) = event else {
                        return;
                    };
                    if let Some(month) = Month::new(*year, this.month.number()) {
                        this.set_month(month, window, cx);
                    }
                },
            ),
        ];
        let month = Month::containing(today());
        let mut this = Self {
            data: Rc::default(),
            month,
            years: month.year()..=month.year(),
            month_select,
            year_select,
            _subscriptions: subscriptions,
        };
        this.sync_pickers(window, cx);
        this
    }

    /// Shows freshly loaded data.
    pub fn set_data(&mut self, data: Rc<Snapshot>, window: &mut Window, cx: &mut Context<Self>) {
        self.data = data;
        self.sync_pickers(window, cx);
        cx.notify();
    }

    /// The month shown.
    #[cfg(test)]
    pub fn month(&self) -> Month {
        self.month
    }

    /// Shows `month`, updating the month and year dropdowns to match.
    pub fn set_month(&mut self, month: Month, window: &mut Window, cx: &mut Context<Self>) {
        self.month = month;
        self.sync_pickers(window, cx);
        cx.notify();
    }

    /// The balances shown for the selected month.
    pub fn summary(&self) -> MonthSummary {
        self.data.month_summary(self.month)
    }

    /// Years offered in the year dropdown.
    #[cfg(test)]
    pub fn years(&self) -> RangeInclusive<i32> {
        self.years.clone()
    }

    /// Recomputes the year range (years with data, plus today's and the
    /// shown month's year) and selects the shown month in both dropdowns.
    fn sync_pickers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (number, year) = (self.month.number(), self.month.year());
        let with_data = picker_years(&self.data.transactions, today());
        self.years = (*with_data.start()).min(year)..=(*with_data.end()).max(year);
        let years = year_choices(self.years.clone());
        self.year_select.update(cx, |select, cx| {
            select.set_items(years, window, cx);
            select.set_selected_value(&year, window, cx);
        });
        self.month_select.update(cx, |select, cx| {
            select.set_selected_value(&number, window, cx);
        });
    }

    fn render_picker(&self, cx: &mut Context<Self>) -> Div {
        h_flex()
            .gap_2()
            .items_center()
            .child(
                Button::new("previous-month")
                    .label("◀")
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.set_month(this.month.previous(), window, cx);
                    })),
            )
            .child(Select::new(&self.month_select).w(px(140.)).small())
            .child(Select::new(&self.year_select).w(px(100.)).small())
            .child(
                Button::new("next-month")
                    .label("▶")
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.set_month(this.month.next(), window, cx);
                    })),
            )
            .child(
                Button::new("this-month")
                    .label("This month")
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.set_month(Month::containing(today()), window, cx);
                    })),
            )
    }
}

/// Name | Start | End, the end coloured by how the balance moved.
fn movement_row(name: String, movement: Movement, cx: &gpui_kit::App) -> Div {
    sheet_row(cx)
        .child(text_cell(name, None, Align::Left))
        .child(text_cell(
            movement.start.to_string(),
            Some(MONEY_WIDTH),
            Align::Right,
        ))
        .child(change_cell(
            movement.end,
            movement.tone(),
            Some(MONEY_WIDTH),
        ))
}

impl Render for SummaryPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let summary = self.summary();
        let mut table = v_flex()
            .child(
                sheet_row(cx)
                    .child(header_cell("Account", None, Align::Left))
                    .child(header_cell("Start", Some(MONEY_WIDTH), Align::Right))
                    .child(header_cell("End", Some(MONEY_WIDTH), Align::Right)),
            )
            .child(
                movement_row("Total".to_owned(), summary.total, cx).font_weight(FontWeight::BOLD),
            );
        if summary.lines.is_empty() {
            table = table.child(empty_note("No tracked accounts", cx));
        }
        for line in summary.lines {
            table = table.child(movement_row(line.account.name, line.movement, cx));
        }
        v_flex()
            .size_full()
            .gap_3()
            .p_3()
            .child(self.render_picker(cx))
            .child(
                panel(format!("Accounts · {}", summary.month), cx)
                    .w(px(520.))
                    .child(table),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{TestAppContext, VisualTestContext};

    use super::*;
    use crate::fixtures::{account, date, txn};

    fn month(year: i32, number: u32) -> Month {
        Month::new(year, number).unwrap()
    }

    fn mount(cx: &mut TestAppContext) -> (Entity<SummaryPage>, &mut VisualTestContext) {
        cx.update(gpui_kit::init);
        let (page, cx) = cx.add_window_view(SummaryPage::new);
        let checking = account(1, "Checking", true);
        let card = account(2, "Card", true);
        let shop = account(3, "Shop", false);
        let data = Rc::new(Snapshot {
            transactions: vec![
                txn(1, date(2020, 3, 5), 10_000, &shop, &checking),
                txn(2, date(2020, 4, 9), 2_500, &card, &shop),
            ],
            accounts: vec![card, checking, shop],
            ..Snapshot::default()
        });
        page.update_in(cx, |page, window, cx| page.set_data(data, window, cx));
        (page, cx)
    }

    fn show(page: &Entity<SummaryPage>, cx: &mut VisualTestContext, shown: Month) {
        page.update_in(cx, |page, window, cx| page.set_month(shown, window, cx));
    }

    #[gpui_kit::test]
    fn starts_on_this_month(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        let shown = page.read_with(cx, |page, _| page.month());
        assert_eq!(shown, Month::containing(today()));
    }

    #[gpui_kit::test]
    fn summary_lists_tracked_accounts_for_selected_month(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        show(&page, cx, month(2020, 4));
        let rows: Vec<(String, i64, i64)> = page.read_with(cx, |page, _| {
            page.summary()
                .lines
                .into_iter()
                .map(|l| {
                    (
                        l.account.name,
                        l.movement.start.cents(),
                        l.movement.end.cents(),
                    )
                })
                .collect()
        });
        assert_eq!(
            rows,
            [
                ("Card".to_owned(), 0, -2_500),
                ("Checking".to_owned(), 10_000, 10_000)
            ]
        );
    }

    #[gpui_kit::test]
    fn year_dropdown_spans_data_through_this_year(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        let years = page.read_with(cx, |page, _| page.years());
        assert_eq!(years, 2020..=Month::containing(today()).year());
    }

    #[gpui_kit::test]
    fn dropdowns_follow_the_shown_month(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        show(&page, cx, month(2020, 4));
        let selected = page.read_with(cx, |page, cx| {
            (
                page.month_select.read(cx).selected_value().copied(),
                page.year_select.read(cx).selected_value().copied(),
            )
        });
        assert_eq!(selected, (Some(4), Some(2020)));
    }

    #[gpui_kit::test]
    fn year_dropdown_grows_to_include_a_far_future_month(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        show(&page, cx, month(2099, 1));
        let years = page.read_with(cx, |page, _| page.years());
        assert_eq!(*years.end(), 2099);
    }
}
