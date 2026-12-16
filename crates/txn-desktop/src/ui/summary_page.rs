//! Summary page: a month and year picker above each tracked account's
//! balance at the start and end of that month, beside a chart of the
//! ticked accounts' daily balances. Below the balances, a Budgets panel
//! shows each budgeted category's spending for the month as a bar.

use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::chart::AreaChart;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, EventEmitter, FontWeight, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div, px, relative,
    transparent_black,
};
use txn_core::budgets::{BudgetBar, BudgetsPanel};
use txn_core::chart::{Axis, ChartSelection, ChartSeries, compact_dollars};
use txn_core::messages::BUDGETS_TITLE;
use txn_core::{AccountId, Money, Month, MonthSummary, Movement, Snapshot};

use crate::dates::today;
use crate::grid::Align;
use crate::ui::month_picker::{MonthChanged, MonthPicker};
use crate::ui::palette::{active_palette, cell_colors, to_hsla};
use crate::ui::style::{
    change_cell, empty_note, header_cell, panel, series_color, sheet_row, swatch, text_cell,
};
use crate::ui::{PageEvent, row_id};

const MONEY_WIDTH: f32 = 130.;
/// Width of the chart toggle column (checkbox and colour swatch).
const CHART_WIDTH: f32 = 70.;

/// The Summary page view.
pub struct SummaryPage {
    data: Rc<Snapshot>,
    month: Month,
    chart: ChartSelection,
    picker: Entity<MonthPicker>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PageEvent> for SummaryPage {}

impl SummaryPage {
    /// Creates the page showing the current month.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let picker = cx.new(|cx| MonthPicker::new(window, cx));
        let subscriptions = vec![cx.subscribe(&picker, |this, _, event: &MonthChanged, cx| {
            this.month = event.0;
            cx.notify();
        })];
        Self {
            data: Rc::default(),
            month: picker.read(cx).month(),
            chart: ChartSelection::default(),
            picker,
            _subscriptions: subscriptions,
        }
    }

    /// Shows freshly loaded data.
    pub fn set_data(&mut self, data: Rc<Snapshot>, window: &mut Window, cx: &mut Context<Self>) {
        self.picker
            .update(cx, |picker, cx| picker.set_data(&data, window, cx));
        self.data = data;
        cx.notify();
    }

    /// The month shown.
    #[cfg(test)]
    pub fn month(&self) -> Month {
        self.month
    }

    /// Shows `month`, updating the month and year dropdowns to match.
    #[cfg(test)]
    pub fn set_month(&mut self, month: Month, window: &mut Window, cx: &mut Context<Self>) {
        self.month = month;
        self.picker
            .update(cx, |picker, cx| picker.show(month, window, cx));
        cx.notify();
    }

    /// The balances shown for the selected month.
    pub fn summary(&self) -> MonthSummary {
        self.data.month_summary(self.month)
    }

    /// The Budgets panel of the selected month; `None` hides it.
    pub fn budgets_panel(&self) -> Option<BudgetsPanel> {
        self.data.budgets_panel(self.month, today())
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

/// Daily balances of the charted accounts on one shared dollar axis, with a
/// legend; a note when nothing is charted.
fn balance_chart(summary: &MonthSummary, series: &[ChartSeries<'_>], cx: &gpui_kit::App) -> Div {
    if series.is_empty() {
        return div().child(empty_note(
            "No accounts charted. Tick accounts in the table to plot them.",
            cx,
        ));
    }
    let dark = cx.theme().is_dark();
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
            .stroke(series_color(s.slot, dark))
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
                .child(swatch(s.slot, dark))
                .child(s.account.name.clone())
        }));
    v_flex()
        .gap_2()
        .p_2()
        .child(legend)
        .child(div().h(px(340.)).child(chart))
}

/// Name | Start | End cells, the end coloured by how the balance moved.
fn movement_cells(name: String, movement: Movement, cx: &App) -> [Div; 3] {
    [
        text_cell(name, None, Align::Left),
        text_cell(movement.start.to_string(), Some(MONEY_WIDTH), Align::Right),
        change_cell(movement.end, movement.tone(), Some(MONEY_WIDTH), cx),
    ]
}

/// Height of a budget bar.
const BAR_HEIGHT: f32 = 14.;
/// Width of a budget bar's name and of its "spent / budget" text.
const BAR_NAME_WIDTH: f32 = 150.;
const BAR_AMOUNTS_WIDTH: f32 = 170.;

/// One Budgets panel row: name, a bar filled to the spent fraction (Good
/// within the budget, Bad over it, in the user's colours) and "spent / budget".
fn budget_bar(bar: &BudgetBar, cx: &App) -> Div {
    let colors = cell_colors(&active_palette(cx), bar.progress.role());
    let theme = cx.theme();
    let track = div()
        .flex_1()
        .min_w(px(80.))
        .h(px(BAR_HEIGHT))
        .rounded_sm()
        .bg(theme.secondary)
        .child(
            div()
                .h_full()
                .rounded_sm()
                .w(relative(bar_fill(&bar.progress)))
                .bg(to_hsla(colors.background)),
        );
    h_flex()
        .gap_2()
        .px_2()
        .py_1()
        .items_center()
        .text_sm()
        .child(
            div()
                .w(px(BAR_NAME_WIDTH))
                .flex_shrink_0()
                .overflow_hidden()
                .text_ellipsis()
                .child(bar.name.clone()),
        )
        .child(track)
        .child(
            div()
                .w(px(BAR_AMOUNTS_WIDTH))
                .flex_shrink_0()
                .text_right()
                .child(bar.progress.amounts()),
        )
}

/// How much of the track a bar fills, as gpui's `f32` (0 to 1).
#[expect(
    clippy::cast_possible_truncation,
    reason = "a fraction between 0 and 1 needs no f64 precision"
)]
fn bar_fill(progress: &txn_core::budgets::BudgetProgress) -> f32 {
    progress.fill() as f32
}

/// The Budgets panel: a bar per budgeted category and the total line.
fn budgets_panel_view(panel_data: &BudgetsPanel, cx: &App) -> Div {
    let total = panel_data.total;
    let colors = cell_colors(&active_palette(cx), total.role());
    panel(format!("{BUDGETS_TITLE} · {}", panel_data.month), cx)
        .child(
            v_flex()
                .py_1()
                .children(panel_data.bars.iter().map(|bar| budget_bar(bar, cx))),
        )
        .child(
            div()
                .mx_2()
                .mb_2()
                .px_2()
                .py_1()
                .text_sm()
                .font_weight(FontWeight::BOLD)
                .rounded_sm()
                .bg(to_hsla(colors.background))
                .text_color(to_hsla(colors.text))
                .child(panel_data.total_line()),
        )
}

impl Render for SummaryPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let summary = self.summary();
        let series = self.chart.series(&summary);
        let budgets = self.budgets_panel();
        let mut table = v_flex()
            .child(
                sheet_row(cx)
                    .child(header_cell("Chart", Some(CHART_WIDTH), Align::Left, cx))
                    .child(header_cell("Account", None, Align::Left, cx))
                    .child(header_cell("Start", Some(MONEY_WIDTH), Align::Right, cx))
                    .child(header_cell("End", Some(MONEY_WIDTH), Align::Right, cx)),
            )
            .child(
                sheet_row(cx)
                    .font_weight(FontWeight::BOLD)
                    .child(div().w(px(CHART_WIDTH)).flex_shrink_0())
                    .children(movement_cells("Total".to_owned(), summary.total, cx)),
            );
        if summary.lines.is_empty() {
            table = table.child(empty_note("No tracked accounts", cx));
        }
        let dark = cx.theme().is_dark();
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
                .children(slot.map(|slot| swatch(slot, dark)));
            table = table.child(sheet_row(cx).child(toggle).children(movement_cells(
                line.account.name.clone(),
                line.movement,
                cx,
            )));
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
            .child(self.picker.clone())
            .child(
                h_flex()
                    .items_start()
                    .gap_3()
                    .child(
                        v_flex()
                            .w(px(560.))
                            .flex_shrink_0()
                            .gap_3()
                            .child(panel(format!("Accounts · {}", summary.month), cx).child(table))
                            .children(budgets.as_ref().map(|panel| budgets_panel_view(panel, cx))),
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
    use crate::dates::today;
    use crate::fixtures::{account, budget, category, date, txn};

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
    fn picking_a_month_in_the_picker_shows_it(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        let picker = page.read_with(cx, |page, _| page.picker.clone());
        picker.update_in(cx, |picker, window, cx| {
            picker.choose(month(2020, 4), window, cx);
        });
        cx.run_until_parked();
        assert_eq!(page.read_with(cx, |page, _| page.month()), month(2020, 4));
    }

    #[gpui_kit::test]
    fn sync_keeps_the_picked_month_and_chart(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        let picker = page.read_with(cx, |page, _| page.picker.clone());
        picker.update_in(cx, |picker, window, cx| {
            picker.choose(month(2020, 4), window, cx);
        });
        page.update_in(cx, |page, _, cx| page.toggle_chart(AccountId(1), cx));
        cx.run_until_parked();
        let before = charted(&page, cx);
        let fresh = page.read_with(cx, |page, _| (*page.data).clone());
        page.update_in(cx, |page, window, cx| {
            page.set_data(Rc::new(fresh), window, cx);
        });
        cx.run_until_parked();
        let state = (
            page.read_with(cx, |page, _| page.month()),
            picker.read_with(cx, |picker, _| picker.month()),
            charted(&page, cx),
        );
        assert_eq!(state, (month(2020, 4), month(2020, 4), before));
    }

    mod budgets_panel {
        use super::*;

        fn with_budget(cx: &mut TestAppContext) -> (Entity<SummaryPage>, &mut VisualTestContext) {
            let (page, cx) = mount(cx);
            let mut data = Snapshot::clone(&page.read_with(cx, |page, _| Rc::clone(&page.data)));
            // The fixture's transactions are all "Other"; April 2020 has $25.00.
            data.budgets = vec![budget(
                1,
                &category(1, txn_core::OTHER_CATEGORY),
                date(2020, 1, 1),
                10_000,
            )];
            page.update_in(cx, |page, window, cx| {
                page.set_data(Rc::new(data), window, cx);
            });
            (page, cx)
        }

        #[gpui_kit::test]
        fn is_hidden_without_budgets(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            assert_eq!(page.read_with(cx, |page, _| page.budgets_panel()), None);
        }

        #[gpui_kit::test]
        fn shows_a_bar_per_budgeted_category_for_the_month(cx: &mut TestAppContext) {
            let (page, cx) = with_budget(cx);
            page.update_in(cx, |page, window, cx| {
                page.set_month(month(2020, 4), window, cx);
            });
            let panel = page
                .read_with(cx, |page, _| page.budgets_panel())
                .expect("a budget applies in April 2020");
            assert_eq!(
                (
                    panel.bars.len(),
                    panel.bars[0].progress.amounts(),
                    panel.total_line()
                ),
                (
                    1,
                    "$25.00 / $100.00".to_owned(),
                    "Spent $25.00 of $100.00 · $75.00 left".to_owned()
                )
            );
        }

        #[gpui_kit::test]
        fn is_hidden_before_the_first_entry(cx: &mut TestAppContext) {
            let (page, cx) = with_budget(cx);
            page.update_in(cx, |page, window, cx| {
                page.set_month(month(2019, 12), window, cx);
            });
            assert_eq!(page.read_with(cx, |page, _| page.budgets_panel()), None);
        }

        #[gpui_kit::test]
        fn bar_fill_is_the_spent_fraction(cx: &mut TestAppContext) {
            let (page, cx) = with_budget(cx);
            page.update_in(cx, |page, window, cx| {
                page.set_month(month(2020, 4), window, cx);
            });
            let fill = page.read_with(cx, |page, _| {
                bar_fill(&page.budgets_panel().unwrap().bars[0].progress)
            });
            assert!((fill - 0.25).abs() < 1e-6);
        }
    }
}
