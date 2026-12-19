//! Summary page: a month and year picker above each tracked account's
//! balance at the start and end of that month, beside a chart of the
//! ticked accounts' daily balances. Below the balances, a Budgets panel
//! shows each budgeted category's spending for the month as a bar. Below
//! that, the same month's Details (`DetailsPage`): income, debit and
//! transfers per category or account with comparisons, pies and the
//! Jan-Dec grid. The whole page scrolls.
//!
//! Below the balances and chart, a Net worth panel charts the tracked
//! accounts' total month by month ([`NetWorth`]).
//!
//! Each of the six sections (Balances, Chart, Net worth, Budgets, Month,
//! Year) has a
//! heading that folds it; which are folded is the user's `folded` setting
//! (the page only asks the app to toggle one, `FoldToggled`, and is told the
//! result by `set_settings`). A jump bar under the month picker scrolls to a
//! section, unfolding it first. While any "Getting started" step is open
//! and the user hasn't hidden it, a checklist tops the page. Under the jump
//! bar, a Low balance panel lists the first day each tracked account would
//! drop below its limit within the Lookahead page's window
//! ([`Snapshot::low_balance_warnings`]); it is hidden when there are none.

use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::chart::AreaChart;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, ClickEvent, Context, Div, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, ScrollHandle, SharedString,
    Styled as _, Subscription, Window, div, px, relative, transparent_black,
};
use txn_core::budgets::{BudgetBar, BudgetsPanel};
use txn_core::chart::{Axis, ChartSelection, ChartSeries, compact_dollars};
use txn_core::checklist::{Checklist, Step};
use txn_core::empty;
use txn_core::lookahead::DEFAULT_DAYS;
use txn_core::messages::{
    BUDGETS_TITLE, CHECKLIST_TITLE, HIDE_CHECKLIST, JUMP_TO, NET_WORTH_TITLE, NOT_CHARTED_TICK,
    go_to_page,
};
use txn_core::net_worth::{NET_WORTH_LABELS, NetWorth};
use txn_core::{
    AccountId, Money, Month, MonthSummary, Movement, Snapshot, StartPage, SummarySection,
    UserSettings,
};

use crate::dates::today;
use crate::grid::Align;
use crate::ui::details_page::DetailsPage;
use crate::ui::fold::{FoldToggled, SectionMarks, fold_panel};
use crate::ui::month_picker::{MonthChanged, MonthPicker};
use crate::ui::palette::{active_palette, cell_colors, to_hsla};
use crate::ui::style::{
    change_cell, empty_state, header_cell, low_balance_panel, panel, series_color, sheet_row,
    swatch, text_cell,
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
    /// The user's folded sections and whether they hid the checklist.
    settings: UserSettings,
    /// Whether data has arrived (so the checklist doesn't flash for a
    /// user whose data is still loading).
    loaded: bool,
    /// Where the sections are, for the jump bar.
    marks: SectionMarks,
    /// The Lookahead page's days: how far ahead low-balance warnings look.
    lookahead_days: u32,
    picker: Entity<MonthPicker>,
    /// The Details section below the balances; follows `month`.
    details: Entity<DetailsPage>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PageEvent> for SummaryPage {}

/// The user clicked a section heading or jumped to a folded one: the app
/// should toggle it in the settings and save them.
impl EventEmitter<FoldToggled> for SummaryPage {}

/// The user pressed "Hide this" on the checklist: the app should save
/// `checklist_hidden`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HideChecklist;

impl EventEmitter<HideChecklist> for SummaryPage {}

/// The user pressed a checklist button: the app should show this page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GoToPage(pub StartPage);

impl EventEmitter<GoToPage> for SummaryPage {}

/// Element id of the page's scroll area (and its scroll handle's state).
const SCROLL_ID: &str = "summary-scroll";

impl SummaryPage {
    /// Creates the page showing the current month.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let picker = cx.new(|cx| MonthPicker::new(window, cx));
        let details = cx.new(DetailsPage::new);
        let month = picker.read(cx).month();
        details.update(cx, |details, cx| details.set_month(month, cx));
        let marks = SectionMarks::default();
        details.update(cx, |details, _| details.set_marks(marks.clone()));
        let subscriptions = vec![
            cx.subscribe(&picker, |this, _, event: &MonthChanged, cx| {
                this.month = event.0;
                this.details
                    .update(cx, |details, cx| details.set_month(event.0, cx));
                cx.notify();
            }),
            cx.subscribe(&details, |_, _, event: &FoldToggled, cx| cx.emit(*event)),
            cx.subscribe(&details, |_, _, event: &PageEvent, cx| {
                cx.emit(event.clone());
            }),
        ];
        Self {
            data: Rc::default(),
            month,
            chart: ChartSelection::default(),
            settings: UserSettings::default(),
            loaded: false,
            marks,
            lookahead_days: DEFAULT_DAYS,
            picker,
            details,
            _subscriptions: subscriptions,
        }
    }

    /// Shows freshly loaded data.
    pub fn set_data(&mut self, data: Rc<Snapshot>, window: &mut Window, cx: &mut Context<Self>) {
        self.picker
            .update(cx, |picker, cx| picker.set_data(&data, window, cx));
        self.details
            .update(cx, |details, cx| details.set_data(Rc::clone(&data), cx));
        self.data = data;
        self.loaded = true;
        cx.notify();
    }

    /// Applies the user's settings that matter here: the folded sections and
    /// whether the checklist is hidden. Called at start, after every
    /// settings change of this app and when another device's arrive.
    pub fn set_settings(&mut self, settings: &UserSettings, cx: &mut Context<Self>) {
        self.settings.folded.clone_from(&settings.folded);
        self.settings.checklist_hidden = settings.checklist_hidden;
        self.details
            .update(cx, |details, cx| details.set_folded(&settings.folded, cx));
        cx.notify();
    }

    /// Looks `days` ahead for low-balance warnings (the Lookahead page's
    /// value).
    pub fn set_lookahead_days(&mut self, days: u32, cx: &mut Context<Self>) {
        self.lookahead_days = days;
        cx.notify();
    }

    /// The low-balance warning lines; empty hides the panel.
    pub fn low_balance_lines(&self) -> Vec<String> {
        let today = today();
        self.data
            .low_balance_warnings(today, self.lookahead_days)
            .iter()
            .map(|w| w.text(today))
            .collect()
    }

    /// Whether `section` is folded.
    pub fn is_folded(&self, section: SummarySection) -> bool {
        self.settings.is_folded(section)
    }

    /// Asks the app to fold `section`, or unfold it if folded.
    pub fn toggle_fold(section: SummarySection, cx: &mut Context<Self>) {
        cx.emit(FoldToggled(section));
    }

    /// The jump bar: scrolls to `section`, asking the app to unfold it first
    /// when it is folded. Nothing happens for a Budgets panel that isn't
    /// shown.
    pub fn jump_to(&mut self, section: SummarySection, cx: &mut Context<Self>) {
        if section == SummarySection::Budgets && !self.has_budgets_panel() {
            return;
        }
        if self.is_folded(section) {
            cx.emit(FoldToggled(section));
        }
        self.marks.request(section);
        cx.notify();
    }

    /// Whether the "Getting started" checklist is shown.
    pub fn checklist_visible(&self) -> bool {
        self.loaded && Checklist::visible(&self.data, &self.settings)
    }

    /// The checklist's "Hide this" button.
    pub fn hide_checklist(cx: &mut Context<Self>) {
        cx.emit(HideChecklist);
    }

    /// A checklist button: asks the app to show `page`.
    pub fn go_to(page: StartPage, cx: &mut Context<Self>) {
        cx.emit(GoToPage(page));
    }

    /// Shows the top `slices` lines in each Details pie (the user's setting).
    pub fn set_pie_slices(&mut self, slices: u32, cx: &mut Context<Self>) {
        self.details
            .update(cx, |details, cx| details.set_pie_slices(slices, cx));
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
        self.details
            .update(cx, |details, cx| details.set_month(month, cx));
        cx.notify();
    }

    /// The balances shown for the selected month.
    pub fn summary(&self) -> MonthSummary {
        self.data.month_summary(self.month)
    }

    /// The tracked accounts' total month by month up to today (the Net
    /// worth section).
    pub fn net_worth(&self) -> NetWorth {
        self.data.net_worth(today())
    }

    /// Whether the Budgets panel is shown: with bars, or as the "no budgets
    /// yet" state.
    pub fn has_budgets_panel(&self) -> bool {
        empty::budgets(&self.data).is_some() || self.budgets_panel().is_some()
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
fn balance_chart(
    data: &Snapshot,
    summary: &MonthSummary,
    series: &[ChartSeries<'_>],
    cx: &mut Context<SummaryPage>,
) -> Div {
    if series.is_empty() {
        return div().child(empty_state(
            empty::chart(data, NOT_CHARTED_TICK),
            "empty-chart",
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

/// One month of the Net worth chart: its axis label, core's hover text and
/// the total in dollars.
struct NetWorthMonth {
    label: SharedString,
    hover: SharedString,
    total: f64,
}

/// The tracked accounts' total month by month as one line, with core's
/// hover text as the tooltip title and line (now and the change since the
/// first month) above; the empty state when there is nothing to chart.
fn net_worth_chart(data: &Snapshot, worth: &NetWorth, cx: &mut Context<SummaryPage>) -> Div {
    if worth.is_empty() {
        return div().child(empty_state(empty::net_worth(data), "empty-net-worth", cx));
    }
    let dark = cx.theme().is_dark();
    let axis = worth.axis();
    let months: Vec<NetWorthMonth> = worth
        .points
        .iter()
        .enumerate()
        .map(|(i, point)| NetWorthMonth {
            label: worth.label(i).unwrap_or_default().into(),
            hover: worth.hover(i).unwrap_or_default().into(),
            total: dollars(point.total),
        })
        .collect();
    let labels = worth.x_labels(NET_WORTH_LABELS).len();
    let chart = AreaChart::new(months)
        .id("net-worth")
        .x(|month: &NetWorthMonth| month.label.clone())
        .x_tick_count(labels)
        .y_domain(dollars(axis.min), dollars(axis.max))
        .y_tick_count(axis.ticks().len())
        .y_tick_format(|value| compact_dollars(from_dollars(value)))
        .tooltip_title(|month: &NetWorthMonth| month.hover.clone())
        .tooltip_value(|_, _, value| from_dollars(value).to_string().into())
        .y(|month: &NetWorthMonth| month.total)
        .stroke(series_color(0, dark))
        .fill(transparent_black())
        .linear()
        .name(NET_WORTH_TITLE);
    v_flex()
        .gap_2()
        .p_2()
        .children(worth.line().map(|line| {
            div()
                .px_2()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(line)
        }))
        .child(div().h(px(260.)).child(chart))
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
fn budgets_panel_view(panel_data: &BudgetsPanel, folded: bool, shell: Div, cx: &App) -> Div {
    let total = panel_data.total;
    let colors = cell_colors(&active_palette(cx), total.role());
    shell.when(!folded, |panel| {
        panel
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
    })
}

/// The "Getting started" panel: progress, each step with its help and a
/// button per page that helps, and "Hide this".
fn checklist_view(checklist: &Checklist, cx: &mut Context<SummaryPage>) -> Div {
    let muted = cx.theme().muted_foreground;
    let step_view = |step: Step, cx: &mut Context<SummaryPage>| {
        let mark = if step.done { "✓" } else { "☐" };
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .font_weight(FontWeight::BOLD)
                    .child(mark)
                    .child(step.title),
            )
            .child(div().pl_6().text_sm().text_color(muted).child(step.help))
            .when(!step.done, |view| {
                view.child(
                    h_flex()
                        .pl_6()
                        .gap_2()
                        .children(step.pages().iter().map(|&page| {
                            Button::new(row_id("checklist-go", format!("{:?}-{page:?}", step.kind)))
                                .label(go_to_page(page))
                                .xsmall()
                                .on_click(
                                    cx.listener(move |_, _, _, cx| SummaryPage::go_to(page, cx)),
                                )
                        })),
                )
            })
    };
    let steps: Vec<Div> = checklist
        .steps()
        .into_iter()
        .map(|step| step_view(step, cx))
        .collect();
    panel(format!("{CHECKLIST_TITLE} · {}", checklist.progress()), cx).child(
        v_flex()
            .id("checklist")
            .gap_2()
            .p_2()
            .children(steps)
            .child(
                h_flex().child(
                    Button::new("hide-checklist")
                        .label(HIDE_CHECKLIST)
                        .xsmall()
                        .on_click(cx.listener(|_, _, _, cx| SummaryPage::hide_checklist(cx))),
                ),
            ),
    )
}

/// The click handler of `section`'s heading.
fn toggler(
    section: SummarySection,
    cx: &mut Context<SummaryPage>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |_, _, _, cx| SummaryPage::toggle_fold(section, cx))
}

/// The jump bar: "Jump to" and a button per section.
fn jump_bar(cx: &mut Context<SummaryPage>) -> Div {
    h_flex()
        .gap_2()
        .items_center()
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(JUMP_TO),
        )
        .children(SummarySection::ALL.map(|section| {
            Button::new(row_id("jump", section.key()))
                .label(section.label())
                .xsmall()
                .outline()
                .on_click(cx.listener(move |this, _, _, cx| this.jump_to(section, cx)))
        }))
}

impl SummaryPage {
    /// The Net worth section: its fold panel with the chart unless folded.
    fn net_worth_panel(&self, cx: &mut Context<Self>) -> Div {
        let worth = self.net_worth();
        let folded = self.is_folded(SummarySection::NetWorth);
        fold_panel(
            SummarySection::NetWorth,
            worth.title(),
            folded,
            &self.marks,
            toggler(SummarySection::NetWorth, cx),
            cx,
        )
        .when(!folded, |panel| {
            panel.child(net_worth_chart(&self.data, &worth, cx))
        })
    }

    /// The balances table: a chart tick box, name, start and end per tracked account.
    fn accounts_table(
        data: &Snapshot,
        summary: &MonthSummary,
        series: &[ChartSeries<'_>],
        cx: &mut Context<Self>,
    ) -> Div {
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
            table = table.child(empty_state(
                empty::tracked_accounts(data),
                "empty-balances",
                cx,
            ));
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
        table
    }
}

impl Render for SummaryPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scroll = window
            .use_keyed_state(SCROLL_ID, cx, |_, _| ScrollHandle::default())
            .read(cx)
            .clone();
        self.marks.track(scroll);
        let summary = self.summary();
        let series = self.chart.series(&summary);
        let budgets = self.budgets_panel();
        let table = Self::accounts_table(&self.data, &summary, &series, cx);
        let reset = (!self.chart.is_automatic()).then(|| {
            Button::new("largest-accounts")
                .label("Largest accounts")
                .xsmall()
                .on_click(cx.listener(|this, _, _, cx| this.reset_chart(cx)))
        });
        let folded = |section| self.is_folded(section);
        let balances = fold_panel(
            SummarySection::Balances,
            format!("Balances · {}", summary.month),
            folded(SummarySection::Balances),
            &self.marks,
            toggler(SummarySection::Balances, cx),
            cx,
        )
        .when(!folded(SummarySection::Balances), |panel| {
            panel.child(table)
        });
        let budgets_folded = folded(SummarySection::Budgets);
        let budgets_shell = |title: String, cx: &mut Context<Self>| {
            fold_panel(
                SummarySection::Budgets,
                title,
                budgets_folded,
                &self.marks,
                toggler(SummarySection::Budgets, cx),
                cx,
            )
        };
        let budgets_view = if let Some(state) = empty::budgets(&self.data) {
            let title = format!("{BUDGETS_TITLE} · {}", summary.month);
            let shell = budgets_shell(title, cx);
            Some(shell.when(!budgets_folded, |panel| {
                panel.child(empty_state(state, "empty-budgets", cx))
            }))
        } else {
            budgets.as_ref().map(|data| {
                let shell = budgets_shell(format!("{BUDGETS_TITLE} · {}", data.month), cx);
                budgets_panel_view(data, budgets_folded, shell, cx)
            })
        };
        let chart_folded = folded(SummarySection::Chart);
        let chart = fold_panel(
            SummarySection::Chart,
            format!("Chart · {}", summary.month),
            chart_folded,
            &self.marks,
            toggler(SummarySection::Chart, cx),
            cx,
        )
        .flex_1()
        .min_w(px(360.))
        .when(!chart_folded, |panel| {
            panel.child(balance_chart(&self.data, &summary, &series, cx).children(reset))
        });
        let net_worth = self.net_worth_panel(cx);
        let checklist = self
            .checklist_visible()
            .then(|| checklist_view(&Checklist::build(&self.data), cx));
        div()
            .id("summary-page")
            .size_full()
            .overflow_y_scrollbar()
            .id(SCROLL_ID)
            .child(
                v_flex()
                    .gap_3()
                    .p_3()
                    .children(checklist)
                    .child(self.picker.clone())
                    .child(jump_bar(cx))
                    .children(low_balance_panel(&self.low_balance_lines(), cx))
                    .child(
                        h_flex()
                            .items_start()
                            .gap_3()
                            .child(
                                v_flex()
                                    .w(px(560.))
                                    .flex_shrink_0()
                                    .gap_3()
                                    .child(balances)
                                    .children(budgets_view),
                            )
                            .child(chart),
                    )
                    .child(net_worth)
                    .child(self.details.clone()),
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
    use txn_core::details::DetailsView;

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

    mod low_balance {
        use super::*;

        fn with_rent(page: &Entity<SummaryPage>, cx: &mut VisualTestContext, in_days: u64) {
            let checking = account(1, "Checking", true);
            let landlord = account(2, "Landlord", false);
            let when = today()
                .checked_add_days(chrono::Days::new(in_days))
                .unwrap();
            let data = Rc::new(Snapshot {
                transactions: vec![txn(1, when, 5_000, &checking, &landlord)],
                accounts: vec![checking, landlord],
                low_balance_limits: vec![txn_core::LowBalanceLimit {
                    account: AccountId(1),
                    limit: Money::ZERO,
                }],
                ..Snapshot::default()
            });
            page.update_in(cx, |page, window, cx| page.set_data(data, window, cx));
        }

        fn lines(page: &Entity<SummaryPage>, cx: &mut VisualTestContext) -> Vec<String> {
            page.read_with(cx, |page, _| page.low_balance_lines())
        }

        #[gpui_kit::test]
        fn warns_inside_the_lookahead_window(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            with_rent(&page, cx, 3);
            assert_eq!(lines(&page, cx).len(), 1);
        }

        #[gpui_kit::test]
        fn nothing_beyond_the_window(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            with_rent(&page, cx, 20);
            assert_eq!(lines(&page, cx), Vec::<String>::new());
        }

        #[gpui_kit::test]
        fn follows_the_lookahead_days(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            with_rent(&page, cx, 20);
            page.update_in(cx, |page, _, cx| page.set_lookahead_days(30, cx));
            assert_eq!(lines(&page, cx).len(), 1);
        }

        #[gpui_kit::test]
        fn nothing_without_limits(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            assert_eq!(lines(&page, cx), Vec::<String>::new());
        }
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
    fn net_worth_charts_the_tracked_total_up_to_today(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        let worth = page.read_with(cx, |page, _| page.net_worth());
        assert_eq!(
            (worth.points.len(), worth.points.last().map(|p| p.total)),
            (24, Some(Money::from_cents(7_500)))
        );
    }

    #[gpui_kit::test]
    fn the_page_draws_the_net_worth_panel(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        cx.run_until_parked();
        let title = page.read_with(cx, |page, _| page.net_worth().title());
        assert!(title.starts_with("Net worth · "), "{title}");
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

    fn details_month(page: &Entity<SummaryPage>, cx: &mut VisualTestContext) -> Month {
        let details = page.read_with(cx, |page, _| page.details.clone());
        details.read_with(cx, |details, _| details.details().month)
    }

    #[gpui_kit::test]
    fn the_details_section_follows_the_one_month_picker(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        let picker = page.read_with(cx, |page, _| page.picker.clone());
        picker.update_in(cx, |picker, window, cx| {
            picker.choose(month(2020, 4), window, cx);
        });
        cx.run_until_parked();
        assert_eq!(details_month(&page, cx), month(2020, 4));
    }

    #[gpui_kit::test]
    fn set_month_moves_the_details_section_too(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        show(&page, cx, month(2020, 3));
        assert_eq!(details_month(&page, cx), month(2020, 3));
    }

    #[gpui_kit::test]
    fn sync_keeps_the_details_view_and_month(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        show(&page, cx, month(2020, 4));
        let details = page.read_with(cx, |page, _| page.details.clone());
        details.update_in(cx, |details, _, cx| {
            details.choose_view(DetailsView::Account, cx);
        });
        let fresh = page.read_with(cx, |page, _| (*page.data).clone());
        page.update_in(cx, |page, window, cx| {
            page.set_data(Rc::new(fresh), window, cx);
        });
        let state = details.read_with(cx, |details, _| {
            let shown = details.details();
            (shown.month, shown.view)
        });
        assert_eq!(state, (month(2020, 4), DetailsView::Account));
    }

    #[gpui_kit::test]
    fn the_page_draws_the_details_section_with_compare_columns(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        show(&page, cx, month(2020, 4));
        cx.run_until_parked();
        assert!(cx.debug_bounds("details-scope-toggle").is_some());
        drop(page);
    }

    mod budgets_panel {
        use super::*;

        pub(super) fn with_budget(
            cx: &mut TestAppContext,
        ) -> (Entity<SummaryPage>, &mut VisualTestContext) {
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

    mod folding_and_checklist {
        use super::*;

        fn settings(folded: &[SummarySection], hidden: bool) -> UserSettings {
            UserSettings {
                folded: folded.to_vec(),
                checklist_hidden: hidden,
                ..UserSettings::default()
            }
        }

        fn apply(page: &Entity<SummaryPage>, cx: &mut VisualTestContext, s: &UserSettings) {
            page.update(cx, |page, cx| page.set_settings(s, cx));
        }

        fn toggles(
            page: &Entity<SummaryPage>,
            cx: &mut VisualTestContext,
        ) -> Rc<RefCell<Vec<SummarySection>>> {
            let seen = Rc::new(RefCell::new(Vec::new()));
            let sink = seen.clone();
            cx.update(|_, cx| {
                cx.subscribe(page, move |_, event: &FoldToggled, _| {
                    sink.borrow_mut().push(event.0);
                })
                .detach();
            });
            seen
        }

        #[gpui_kit::test]
        fn nothing_is_folded_at_first(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            let folded =
                page.read_with(cx, |page, _| SummarySection::ALL.map(|s| page.is_folded(s)));
            assert_eq!(folded, [false; SummarySection::ALL.len()]);
        }

        #[gpui_kit::test]
        fn settings_fold_the_listed_sections_including_the_details_ones(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            apply(
                &page,
                cx,
                &settings(&[SummarySection::Chart, SummarySection::Year], false),
            );
            let (chart, month_folded, year, details_year) = page.read_with(cx, |page, cx| {
                (
                    page.is_folded(SummarySection::Chart),
                    page.is_folded(SummarySection::Month),
                    page.is_folded(SummarySection::Year),
                    page.details.read(cx).is_folded(SummarySection::Year),
                )
            });
            assert_eq!(
                (chart, month_folded, year, details_year),
                (true, false, true, true)
            );
        }

        #[gpui_kit::test]
        fn settings_from_another_device_unfold_again(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            apply(&page, cx, &settings(&[SummarySection::Budgets], false));
            apply(&page, cx, &settings(&[], false));
            assert!(!page.read_with(cx, |page, _| page.is_folded(SummarySection::Budgets)));
        }

        #[gpui_kit::test]
        fn clicking_a_heading_asks_the_app_to_toggle_it(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            let seen = toggles(&page, cx);
            page.update(cx, |_, cx| {
                SummaryPage::toggle_fold(SummarySection::Chart, cx);
            });
            assert_eq!(*seen.borrow(), [SummarySection::Chart]);
        }

        #[gpui_kit::test]
        fn the_details_headings_reach_the_app_too(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            let seen = toggles(&page, cx);
            let details = page.read_with(cx, |page, _| page.details.clone());
            details.update(cx, |_, cx| cx.emit(FoldToggled(SummarySection::Month)));
            assert_eq!(*seen.borrow(), [SummarySection::Month]);
        }

        #[gpui_kit::test]
        fn jumping_to_an_open_section_only_scrolls(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            let seen = toggles(&page, cx);
            page.update(cx, |page, cx| page.jump_to(SummarySection::Year, cx));
            let pending = page.read_with(cx, |page, _| page.marks.pending());
            assert_eq!(
                (seen.borrow().len(), pending),
                (0, Some(SummarySection::Year))
            );
        }

        #[gpui_kit::test]
        fn jumping_to_a_folded_section_unfolds_it(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            apply(&page, cx, &settings(&[SummarySection::Month], false));
            let seen = toggles(&page, cx);
            page.update(cx, |page, cx| page.jump_to(SummarySection::Month, cx));
            let pending = page.read_with(cx, |page, _| page.marks.pending());
            assert_eq!(
                (seen.borrow().clone(), pending),
                (vec![SummarySection::Month], Some(SummarySection::Month))
            );
        }

        #[gpui_kit::test]
        fn jumping_to_budgets_without_budgets_scrolls_to_the_empty_panel(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            page.update(cx, |page, cx| page.jump_to(SummarySection::Budgets, cx));
            assert_eq!(
                page.read_with(cx, |page, _| page.marks.pending()),
                Some(SummarySection::Budgets)
            );
        }

        #[gpui_kit::test]
        fn jumping_to_budgets_in_a_month_none_applies_to_does_nothing(cx: &mut TestAppContext) {
            let (page, cx) = budgets_panel::with_budget(cx);
            page.update_in(cx, |page, window, cx| {
                page.set_month(month(2019, 12), window, cx);
            });
            page.update(cx, |page, cx| page.jump_to(SummarySection::Budgets, cx));
            assert_eq!(page.read_with(cx, |page, _| page.marks.pending()), None);
        }

        #[gpui_kit::test]
        fn the_budgets_panel_counts_as_present_with_no_budgets_at_all(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            assert!(page.read_with(cx, |page, _| page.has_budgets_panel()));
        }

        #[gpui_kit::test]
        fn an_empty_state_button_asks_the_app_to_show_the_page(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            let seen = Rc::new(RefCell::new(Vec::new()));
            let s = seen.clone();
            cx.update(|_, cx| {
                cx.subscribe(&page, move |_, e: &PageEvent, _| {
                    s.borrow_mut().push(e.clone());
                })
                .detach();
            });
            page.update(cx, |_, cx| {
                cx.emit(PageEvent::GoToPage(StartPage::Categories));
            });
            assert_eq!(*seen.borrow(), [PageEvent::GoToPage(StartPage::Categories)]);
        }

        #[gpui_kit::test]
        fn the_page_draws_folded_and_with_the_jump_bar(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            apply(
                &page,
                cx,
                &SummarySection::ALL
                    .iter()
                    .fold(UserSettings::default(), |mut s, x| {
                        s.set_folded(*x, true);
                        s
                    }),
            );
            cx.run_until_parked();
            assert!(page.read_with(cx, |page, _| {
                SummarySection::ALL.iter().all(|s| page.is_folded(*s))
            }));
        }

        #[gpui_kit::test]
        fn the_checklist_shows_while_a_step_is_open(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            assert!(page.read_with(cx, |page, _| page.checklist_visible()));
        }

        #[gpui_kit::test]
        fn the_checklist_waits_for_data(cx: &mut TestAppContext) {
            cx.update(gpui_kit::init);
            let (page, cx) = cx.add_window_view(SummaryPage::new);
            assert!(!page.read_with(cx, |page, _| page.checklist_visible()));
        }

        #[gpui_kit::test]
        fn hiding_the_checklist_in_settings_removes_it(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            apply(&page, cx, &settings(&[], true));
            assert!(!page.read_with(cx, |page, _| page.checklist_visible()));
        }

        #[gpui_kit::test]
        fn hide_this_and_the_buttons_ask_the_app(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            let hidden = Rc::new(RefCell::new(0));
            let went = Rc::new(RefCell::new(Vec::new()));
            let (h, w) = (hidden.clone(), went.clone());
            cx.update(|_, cx| {
                cx.subscribe(&page, move |_, _: &HideChecklist, _| *h.borrow_mut() += 1)
                    .detach();
                cx.subscribe(&page, move |_, e: &GoToPage, _| w.borrow_mut().push(e.0))
                    .detach();
            });
            page.update(cx, |_, cx| {
                SummaryPage::hide_checklist(cx);
                SummaryPage::go_to(StartPage::Import, cx);
            });
            assert_eq!(
                (*hidden.borrow(), went.borrow().clone()),
                (1, vec![StartPage::Import])
            );
        }
    }
}
