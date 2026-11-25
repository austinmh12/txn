//! Summary page: a month and year picker above each tracked account's
//! balance at the start and end of that month, beside a chart of the
//! ticked accounts' daily balances.

use std::ops::RangeInclusive;
use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::chart::AreaChart;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AppContext as _, Context, Div, Entity, EventEmitter, FontWeight, Hsla, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div, px, rgb,
    transparent_black,
};
use txn_core::chart::{Axis, ChartSelection, ChartSeries, SERIES_COLORS_LIGHT, compact_dollars};
use txn_core::{AccountId, Money, Month, MonthSummary, Movement, Snapshot, picker_years};

use crate::dates::today;
use crate::grid::Align;
use crate::ui::choice::{Choice, month_choices, year_choices};
use crate::ui::style::{change_cell, empty_note, header_cell, panel, sheet_row, text_cell};
use crate::ui::{PageEvent, row_id};

type MonthSelect = SelectState<Vec<Choice<u32>>>;
type YearSelect = SelectState<Vec<Choice<i32>>>;

const MONEY_WIDTH: f32 = 130.;
/// Width of the chart toggle column (checkbox and colour swatch).
const CHART_WIDTH: f32 = 70.;

/// The Summary page view.
pub struct SummaryPage {
    data: Rc<Snapshot>,
    month: Month,
    years: RangeInclusive<i32>,
    chart: ChartSelection,
    month_select: Entity<MonthSelect>,
    year_select: Entity<YearSelect>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PageEvent> for SummaryPage {}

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
            chart: ChartSelection::default(),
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

    /// Ids of the charted accounts, in table order.
    #[cfg(test)]
    pub fn charted_ids(&self) -> Vec<AccountId> {
        self.chart
            .series(&self.summary())
            .iter()
            .map(|s| s.account.id)
            .collect()
    }

    /// Shows `id` on the chart, or hides it if shown. Asks the app to show
    /// an error when the chart is already full.
    pub fn toggle_chart(&mut self, id: AccountId, cx: &mut Context<Self>) {
        if let Err(full) = self.chart.toggle(id, &self.summary()) {
            cx.emit(PageEvent::Error(full.to_string()));
        }
        cx.notify();
    }

    /// Goes back to charting the largest accounts.
    pub fn reset_chart(&mut self, cx: &mut Context<Self>) {
        self.chart.reset();
        cx.notify();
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

/// One day of the chart: its label and each charted account's balance in dollars.
struct ChartDay {
    label: SharedString,
    balances: Vec<f64>,
}

/// Dollars as a float, for chart coordinates.
#[expect(
    clippy::cast_precision_loss,
    reason = "chart positions do not need cent precision"
)]
fn dollars(amount: Money) -> f64 {
    amount.cents() as f64 / 100.0
}

/// Back from chart dollars to money, for labels.
#[expect(
    clippy::cast_possible_truncation,
    reason = "chart values come from money amounts"
)]
fn from_dollars(value: f64) -> Money {
    Money::from_cents((value * 100.0).round() as i64)
}

/// The colour of chart series `slot` on the light window background.
fn series_color(slot: usize) -> Hsla {
    rgb(SERIES_COLORS_LIGHT[slot % SERIES_COLORS_LIGHT.len()]).into()
}

/// A small filled circle in the series colour.
fn swatch(slot: usize) -> Div {
    div()
        .size(px(10.))
        .flex_shrink_0()
        .rounded_full()
        .bg(series_color(slot))
}

/// Daily balances of the charted accounts on one shared dollar axis, with a
/// legend; a note when nothing is charted.
fn balance_chart(summary: &MonthSummary, series: &[ChartSeries<'_>], cx: &gpui_kit::App) -> Div {
    if series.is_empty() {
        return div().child(empty_note(
            "No accounts charted. Tick accounts in the table to plot them.",
            cx,
        ));
    }
    let axis = Axis::fit(series.iter().flat_map(|s| s.points.iter().copied()));
    let days: Vec<ChartDay> = summary
        .days
        .iter()
        .enumerate()
        .map(|(day, row)| ChartDay {
            label: row.date.format("%b %-d").to_string().into(),
            balances: series
                .iter()
                .map(|s| s.points.get(day).copied().map_or(0.0, dollars))
                .collect(),
        })
        .collect();
    let mut chart = AreaChart::new(days)
        .id(SharedString::from(format!(
            "balances-{}",
            summary.month.input_value()
        )))
        .x(|day: &ChartDay| day.label.clone())
        .y_domain(dollars(axis.min), dollars(axis.max))
        .y_tick_count(axis.ticks().len())
        .y_tick_format(|value| compact_dollars(from_dollars(value)))
        .tick_margin(7)
        .tooltip_value(|_, _, value| from_dollars(value).to_string().into());
    for (i, s) in series.iter().enumerate() {
        chart = chart
            .y(move |day: &ChartDay| day.balances.get(i).copied().unwrap_or_default())
            .stroke(series_color(s.slot))
            .fill(transparent_black())
            .linear()
            .name(s.account.name.clone());
    }
    let legend = h_flex()
        .flex_wrap()
        .gap_x_4()
        .gap_y_1()
        .px_2()
        .text_sm()
        .children(series.iter().map(|s| {
            h_flex()
                .gap_1()
                .items_center()
                .child(swatch(s.slot))
                .child(s.account.name.clone())
        }));
    v_flex()
        .gap_2()
        .p_2()
        .child(legend)
        .child(div().h(px(340.)).child(chart))
}

/// Name | Start | End cells, the end coloured by how the balance moved.
fn movement_cells(name: String, movement: Movement) -> [Div; 3] {
    [
        text_cell(name, None, Align::Left),
        text_cell(movement.start.to_string(), Some(MONEY_WIDTH), Align::Right),
        change_cell(movement.end, movement.tone(), Some(MONEY_WIDTH)),
    ]
}

impl Render for SummaryPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let summary = self.summary();
        let series = self.chart.series(&summary);
        let mut table = v_flex()
            .child(
                sheet_row(cx)
                    .child(header_cell("Chart", Some(CHART_WIDTH), Align::Left))
                    .child(header_cell("Account", None, Align::Left))
                    .child(header_cell("Start", Some(MONEY_WIDTH), Align::Right))
                    .child(header_cell("End", Some(MONEY_WIDTH), Align::Right)),
            )
            .child(
                sheet_row(cx)
                    .font_weight(FontWeight::BOLD)
                    .child(div().w(px(CHART_WIDTH)).flex_shrink_0())
                    .children(movement_cells("Total".to_owned(), summary.total)),
            );
        if summary.lines.is_empty() {
            table = table.child(empty_note("No tracked accounts", cx));
        }
        for (i, line) in summary.lines.iter().enumerate() {
            let id = line.account.id;
            let slot = series.iter().find(|s| s.line == i).map(|s| s.slot);
            let toggle = h_flex()
                .w(px(CHART_WIDTH))
                .flex_shrink_0()
                .px_2()
                .gap_2()
                .items_center()
                .child(
                    Checkbox::new(row_id("chart", id))
                        .checked(slot.is_some())
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_chart(id, cx))),
                )
                .children(slot.map(swatch));
            table = table.child(
                sheet_row(cx)
                    .child(toggle)
                    .children(movement_cells(line.account.name.clone(), line.movement)),
            );
        }
        let reset = (!self.chart.is_automatic()).then(|| {
            Button::new("largest-accounts")
                .label("Largest accounts")
                .xsmall()
                .on_click(cx.listener(|this, _, _, cx| this.reset_chart(cx)))
        });
        v_flex()
            .size_full()
            .gap_3()
            .p_3()
            .child(self.render_picker(cx))
            .child(
                h_flex()
                    .items_start()
                    .gap_3()
                    .child(
                        panel(format!("Accounts · {}", summary.month), cx)
                            .w(px(560.))
                            .flex_shrink_0()
                            .child(table),
                    )
                    .child(
                        panel(format!("Balances · {}", summary.month), cx)
                            .flex_1()
                            .min_w(px(360.))
                            .child(balance_chart(&summary, &series, cx).children(reset)),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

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

    fn charted(page: &Entity<SummaryPage>, cx: &mut VisualTestContext) -> Vec<AccountId> {
        page.read_with(cx, |page, _| page.charted_ids())
    }

    /// Listens for the page's events.
    fn events(
        page: &Entity<SummaryPage>,
        cx: &mut VisualTestContext,
    ) -> Rc<RefCell<Vec<PageEvent>>> {
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        cx.update(|_, cx| {
            cx.subscribe(page, move |_, event: &PageEvent, _| {
                sink.borrow_mut().push(event.clone());
            })
            .detach();
        });
        events
    }

    #[gpui_kit::test]
    fn charts_largest_accounts_at_first(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        assert_eq!(charted(&page, cx), [AccountId(2), AccountId(1)]);
    }

    #[gpui_kit::test]
    fn toggling_hides_an_account_from_the_chart(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        page.update_in(cx, |page, _, cx| page.toggle_chart(AccountId(2), cx));
        assert_eq!(charted(&page, cx), [AccountId(1)]);
    }

    #[gpui_kit::test]
    fn largest_accounts_button_undoes_toggles(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        page.update_in(cx, |page, _, cx| {
            page.toggle_chart(AccountId(2), cx);
            page.reset_chart(cx);
        });
        assert_eq!(charted(&page, cx), [AccountId(2), AccountId(1)]);
    }

    #[gpui_kit::test]
    fn charting_a_ninth_account_reports_an_error(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        let accounts: Vec<_> = (1..=9)
            .map(|i| account(i, &format!("A{i}"), true))
            .collect();
        let data = Rc::new(Snapshot {
            accounts,
            ..Snapshot::default()
        });
        page.update_in(cx, |page, window, cx| page.set_data(data, window, cx));
        let events = events(&page, cx);
        page.update_in(cx, |page, _, cx| page.toggle_chart(AccountId(9), cx));
        cx.run_until_parked();
        assert!(matches!(events.borrow().as_slice(), [PageEvent::Error(_)]));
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
