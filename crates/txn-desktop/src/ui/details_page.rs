//! Details page: income and debit per category (or per tracked account,
//! with the Category | Account toggle) for the chosen month, its year to
//! date and all time, each section beside a three-ring pie (month, year to
//! date, all time), and month by month across its year. "Show all
//! categories/accounts" also lists rows with nothing in the month.
//! Hovering a pie slice shows its `Slice::tooltip` beside the cursor.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonGroup};
use gpui_kit::component::chart::PieChart;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    App, AppContext as _, Bounds, Context, Div, Entity, FontWeight, Hsla, InteractiveElement as _,
    IntoElement, MouseMoveEvent, ParentElement as _, Pixels, Point, Render, Stateful,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, canvas, div, point,
    prelude::FluentBuilder as _, px, rgb,
};
use txn_core::budgets::{BudgetProgress, LineBudget};
use txn_core::details::{
    DEFAULT_PIE_SLICES, Details, DetailsView, Flow, Line, Pie, RING_KEY, RowScope, Section, Slice,
};
use txn_core::messages::{BUDGET_COLUMN, LEFT_COLUMN};
use txn_core::{Budget, MONTH_NAMES, Money, Month, Snapshot};

use crate::dates::today;
use crate::grid::Align;
use crate::ui::month_picker::{MonthChanged, MonthPicker};
use crate::ui::palette::{active_palette, cell_colors};
use crate::ui::row_id;
use crate::ui::style::{
    SHEET_TEXT, header_cell, paint_cell, panel, pie_color, sheet_row, swatch_of, text_cell, tint,
};

const CATEGORY_WIDTH: f32 = 170.;
const MONEY_WIDTH: f32 = 115.;
/// Width of a Budget or Left column.
const BUDGET_WIDTH: f32 = 100.;
const YEAR_CATEGORY_WIDTH: f32 = 150.;
const YEAR_MONEY_WIDTH: f32 = 92.;
/// Width and height of a section's pie.
const PIE_SIZE: f32 = 200.;
/// Width of the pie with its legend underneath.
const PIE_BLOCK_WIDTH: f32 = 320.;

/// The Details page view.
pub struct DetailsPage {
    data: Rc<Snapshot>,
    month: Month,
    /// Category or Account rows; kept through month changes and syncs.
    view: DetailsView,
    /// Rows with money this month, or every category/account; kept like `view`.
    scope: RowScope,
    picker: Entity<MonthPicker>,
    /// The pie slice under the mouse, if any (one across all pies).
    hovered: Option<PieHover>,
    /// How many lines each pie shows before "Everything else" (the user's
    /// `pie_slices` setting).
    pie_slices: usize,
    _subscriptions: Vec<Subscription>,
}

impl DetailsPage {
    /// Creates the page showing the current month.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let picker = cx.new(|cx| MonthPicker::new(window, cx));
        let subscriptions = vec![cx.subscribe(&picker, |this, _, event: &MonthChanged, cx| {
            this.month = event.0;
            this.hovered = None;
            cx.notify();
        })];
        Self {
            data: Rc::default(),
            month: picker.read(cx).month(),
            view: DetailsView::default(),
            scope: RowScope::default(),
            picker,
            hovered: None,
            pie_slices: DEFAULT_PIE_SLICES as usize,
            _subscriptions: subscriptions,
        }
    }

    /// Shows the top `slices` lines in each pie (the user's setting) and
    /// redraws the pies.
    pub fn set_pie_slices(&mut self, slices: u32, cx: &mut Context<Self>) {
        let slices = slices as usize;
        if self.pie_slices != slices {
            self.pie_slices = slices;
            self.hovered = None;
            cx.notify();
        }
    }

    /// Shows freshly loaded data.
    pub fn set_data(&mut self, data: Rc<Snapshot>, window: &mut Window, cx: &mut Context<Self>) {
        self.picker
            .update(cx, |picker, cx| picker.set_data(&data, window, cx));
        self.data = data;
        self.hovered = None;
        cx.notify();
    }

    /// Shows `month`, updating the picker to match.
    #[cfg(test)]
    pub fn set_month(&mut self, month: Month, window: &mut Window, cx: &mut Context<Self>) {
        self.month = month;
        self.hovered = None;
        self.picker
            .update(cx, |picker, cx| picker.show(month, window, cx));
        cx.notify();
    }

    /// Shows rows of `view` (the Category | Account toggle).
    pub fn choose_view(&mut self, view: DetailsView, cx: &mut Context<Self>) {
        self.view = view;
        self.hovered = None;
        cx.notify();
    }

    /// Lists only active rows or every category/account (the "Show all" checkbox).
    pub fn choose_scope(&mut self, scope: RowScope, cx: &mut Context<Self>) {
        self.scope = scope;
        cx.notify();
    }

    /// The totals shown for the selected month and view.
    pub fn details(&self) -> Details {
        self.data.details(self.month, today(), self.view)
    }

    /// `section`'s pie at the user's number of shown lines, if it has money.
    fn pie(&self, section: &Section) -> Option<Pie> {
        shown_pie(section, self.pie_slices)
    }

    /// The rows of `section` listed in both tables under the chosen scope.
    pub fn rows(&self, details: &Details, section: &Section) -> Vec<Line> {
        details.rows(
            section,
            self.scope,
            &self.data.categories,
            &self.data.accounts,
        )
    }

    /// Records what the mouse is over in `flow`'s pie (`None`: a ring gap,
    /// outside the circle or out of the square). A `None` from one pie never
    /// clears another pie's hover. Redraws only when something changed.
    fn update_hover(&mut self, flow: Flow, hover: Option<PieHover>, cx: &mut Context<Self>) {
        if hover.is_none() && self.hovered.as_ref().is_some_and(|h| h.flow != flow) {
            return;
        }
        if self.hovered != hover {
            self.hovered = hover;
            cx.notify();
        }
    }

    /// The hover of `flow`'s pie, if the mouse is over one of its slices.
    fn hover_in(&self, flow: Flow) -> Option<&PieHover> {
        self.hovered.as_ref().filter(|h| h.flow == flow)
    }

    /// The Category | Account toggle.
    fn view_toggle(&self, cx: &mut Context<Self>) -> ButtonGroup {
        ButtonGroup::new("details-view")
            .small()
            .children(DetailsView::ALL.into_iter().map(|view| {
                Button::new(row_id("details-view", view.label()))
                    .label(view.label())
                    .selected(view == self.view)
            }))
            .on_click(cx.listener(|this, clicked: &Vec<usize>, _, cx| {
                if let Some(view) = clicked.first().and_then(|ix| DetailsView::ALL.get(*ix)) {
                    this.choose_view(*view, cx);
                }
            }))
    }

    /// The "Show all categories/accounts" checkbox (checked = every row).
    fn scope_toggle(&self, cx: &mut Context<Self>) -> Checkbox {
        let page = cx.entity().downgrade();
        Checkbox::new("details-scope")
            .label(RowScope::toggle_label(self.view))
            .checked(self.scope == RowScope::All)
            .on_click(move |checked: &bool, _, cx| {
                let scope = if *checked {
                    RowScope::All
                } else {
                    RowScope::Active
                };
                // Ignoring the error is fine: it only fails once the page is gone.
                let _ = page.update(cx, |page, cx| page.choose_scope(scope, cx));
            })
    }
}

/// An amount cell; "-" for zero as in the sheet.
fn amount_cell(amount: Money, width: Option<f32>) -> Div {
    let text = if amount == Money::ZERO {
        "-".to_owned()
    } else {
        amount.to_string()
    };
    text_cell(text, width, Align::Right)
}

/// A section's colour at `alpha` opacity over white (opaque, so the dark
/// sheet text stays readable in dark mode too).
fn section_color(section: &Section, alpha: f32) -> Hsla {
    tint(section.flow.color(), alpha)
}

/// A pie fraction or radius as gpui's `f32`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "pie fractions and radii are small and need no f64 precision"
)]
fn to_f32(value: f64) -> f32 {
    value as f32
}

/// The section's pie of its top `limit` lines, or `None` when no ring has
/// any money (no pie is drawn).
fn shown_pie(section: &Section, limit: usize) -> Option<Pie> {
    Some(section.pie(limit)).filter(|pie| !pie.is_empty())
}

/// A pie slice under the mouse: which pie, where and what to show.
#[derive(Debug, Clone, PartialEq)]
struct PieHover {
    /// The section whose pie it is.
    flow: Flow,
    /// The mouse relative to the pie square's top-left corner.
    local: Point<Pixels>,
    /// The slice's name (its legend row is highlighted).
    name: String,
    /// `Slice::tooltip` of the slice in its ring.
    text: String,
}

/// `position` (window coordinates) in the pie coordinates of `Pie::slice_at`:
/// centre of `bounds` is (0, 0), half the square's side is 1, x right, y down.
/// `None` for an empty square.
fn pie_coordinates(bounds: Bounds<Pixels>, position: Point<Pixels>) -> Option<(f64, f64)> {
    let radius = f64::from(bounds.size.width.min(bounds.size.height)) / 2.;
    if radius <= 0. {
        return None;
    }
    let centre = bounds.center();
    Some((
        f64::from(position.x - centre.x) / radius,
        f64::from(position.y - centre.y) / radius,
    ))
}

/// What hovering `position` over `flow`'s pie drawn in `bounds` shows, or
/// `None` outside the circle, in a gap between rings or over an empty ring.
fn hover_at(
    flow: Flow,
    pie: &Pie,
    bounds: Bounds<Pixels>,
    position: Point<Pixels>,
) -> Option<PieHover> {
    let (x, y) = pie_coordinates(bounds, position)?;
    let (period, slice) = pie.slice_at(x, y)?;
    Some(PieHover {
        flow,
        local: point(position.x - bounds.origin.x, position.y - bounds.origin.y),
        name: slice.name.clone(),
        text: slice.tooltip(period),
    })
}

/// The debug selector of `flow`'s pie square (for tests).
const fn pie_selector(flow: Flow) -> &'static str {
    match flow {
        Flow::Income => "details-pie-income",
        Flow::Debit => "details-pie-debit",
        Flow::Transfer => "details-pie-transfer",
    }
}

/// Gap between the cursor and the tooltip.
const TOOLTIP_OFFSET: f32 = 12.;

/// The floating box beside the cursor. It opens towards the pie's centre
/// so it stays over the pie area.
fn pie_tooltip(hover: &PieHover, cx: &App) -> Div {
    let theme = cx.theme();
    let half = px(PIE_SIZE / 2.);
    let gap = px(TOOLTIP_OFFSET);
    let PieHover { local, .. } = hover;
    div()
        .absolute()
        .debug_selector(|| "details-pie-tooltip".into())
        .map(|tip| {
            if local.x > half {
                tip.right(px(PIE_SIZE) - local.x + gap)
            } else {
                tip.left(local.x + gap)
            }
        })
        .map(|tip| {
            if local.y > half {
                tip.bottom(px(PIE_SIZE) - local.y + gap)
            } else {
                tip.top(local.y + gap)
            }
        })
        .px_2()
        .py_1()
        .rounded(theme.radius)
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover)
        .text_color(theme.popover_foreground)
        .shadow_sm()
        .text_xs()
        .whitespace_nowrap()
        .child(hover.text.clone())
}

/// Three concentric rings, one `PieChart` per ring stacked in the same
/// square (same centre). The library, like core, starts at 12 o'clock and
/// goes clockwise, keeping the slice order. The charts are not interactive
/// (stacked hitboxes would fight): the square tracks the mouse itself, with
/// a `canvas` recording its on-screen bounds each frame, and hit-tests with
/// `Pie::slice_at`.
fn pie_rings(
    section: &Section,
    pie: &Rc<Pie>,
    hover: Option<&PieHover>,
    cx: &mut Context<DetailsPage>,
) -> Stateful<Div> {
    let dark = cx.theme().is_dark();
    let radius = PIE_SIZE / 2.;
    let flow = section.flow;
    let bounds: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::default();
    let record = Rc::clone(&bounds);
    let pie_for_mouse = Rc::clone(pie);
    div()
        .id(row_id("details-pie", flow.label()))
        .debug_selector(move || pie_selector(flow).into())
        .relative()
        .size(px(PIE_SIZE))
        .flex_shrink_0()
        .children(pie.rings.iter().map(|ring| {
            let (inner, outer) = ring.period.radii();
            let id = format!("{}-{}", flow.label(), ring.period.label());
            let chart = PieChart::new(ring.slices.clone())
                .id(row_id("details-pie", id))
                .value(|slice: &Slice| to_f32(slice.fraction))
                .color(move |slice: &Slice| pie_color(slice.slot, slice.rest, dark))
                .inner_radius(radius * to_f32(inner))
                .outer_radius(radius * to_f32(outer))
                .interactive(false);
            div().absolute().inset_0().child(chart)
        }))
        .child(
            canvas(
                move |square, _, _| record.set(Some(square)),
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .on_mouse_move(cx.listener(move |page, event: &MouseMoveEvent, _, cx| {
            let hover = bounds
                .get()
                .and_then(|square| hover_at(flow, &pie_for_mouse, square, event.position));
            page.update_hover(flow, hover, cx);
        }))
        .on_hover(cx.listener(move |page, hovered: &bool, _, cx| {
            if !*hovered {
                page.update_hover(flow, None, cx);
            }
        }))
        .when_some(hover, |square, hover| square.child(pie_tooltip(hover, cx)))
}

/// A section's pie with its legend underneath: swatch, name and its share
/// of each ring. The hovered slice's legend row is highlighted.
fn pie_block(
    section: &Section,
    pie: Pie,
    hover: Option<&PieHover>,
    cx: &mut Context<DetailsPage>,
) -> Div {
    let dark = cx.theme().is_dark();
    let muted = cx.theme().muted_foreground;
    let highlight = cx.theme().list_hover;
    let pie = Rc::new(pie);
    let legend = pie.legend();
    v_flex()
        .w(px(PIE_BLOCK_WIDTH))
        .flex_shrink_0()
        .gap_2()
        .p_2()
        .child(
            h_flex()
                .justify_center()
                .child(pie_rings(section, &pie, hover, cx)),
        )
        .child(div().text_xs().text_color(muted).child(RING_KEY))
        .child(
            v_flex()
                .gap_1()
                .text_sm()
                .children(legend.into_iter().map(|entry| {
                    let hovered = hover.is_some_and(|h| h.name == entry.name);
                    h_flex()
                        .gap_2()
                        .px_1()
                        .rounded_sm()
                        .items_center()
                        .when(hovered, |row| row.bg(highlight))
                        .child(swatch_of(pie_color(entry.slot, entry.rest, dark)))
                        .child(div().flex_1().min_w_0().child(entry.name.clone()))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(muted)
                                .child(entry.shares_text()),
                        )
                })),
        )
}

/// The Budget and Left cells of one period: blank without a budget, Left
/// coloured Good within the budget and Bad over it (the user's colours).
fn budget_cells(progress: Option<BudgetProgress>, cx: &App) -> [Div; 2] {
    let (budget, left) = budget_texts(progress);
    let left = text_cell(left, Some(BUDGET_WIDTH), Align::Right);
    let left = match progress {
        Some(progress) => paint_cell(left, cell_colors(&active_palette(cx), progress.role())),
        None => left,
    };
    [text_cell(budget, Some(BUDGET_WIDTH), Align::Right), left]
}

/// The Budget and Left texts of a period (both blank without a budget).
fn budget_texts(progress: Option<BudgetProgress>) -> (String, String) {
    progress.map_or_else(Default::default, |p| {
        (p.budget.to_string(), p.left.to_string())
    })
}

/// The Budget and Left headings, shown after Month and after YTD.
fn budget_headers(cx: &App) -> [Div; 2] {
    [
        header_cell(BUDGET_COLUMN, Some(BUDGET_WIDTH), Align::Right, cx),
        header_cell(LEFT_COLUMN, Some(BUDGET_WIDTH), Align::Right, cx),
    ]
}

/// One month-table row: Month, [Budget, Left], YTD, [Budget, Left], All Time.
/// The budget cells appear when `show`; they are blank without a `budget`.
fn month_row(
    row: Div,
    totals: &txn_core::details::Totals,
    show: bool,
    budget: Option<&LineBudget>,
    cx: &App,
) -> Div {
    let cells = |progress: fn(&LineBudget) -> Option<BudgetProgress>| {
        show.then(|| budget_cells(budget.and_then(progress), cx))
            .into_iter()
            .flatten()
    };
    row.child(amount_cell(totals.month, Some(MONEY_WIDTH)))
        .children(cells(|l| l.month))
        .child(amount_cell(totals.year_to_date, Some(MONEY_WIDTH)))
        .children(cells(|l| l.year_to_date))
        .child(amount_cell(totals.all_time, Some(MONEY_WIDTH)))
}

/// Category | Month | YTD | All Time for one section, with its total. A
/// section with budgets also has Budget and Left after Month and after YTD
/// (never after All Time).
fn month_table(
    details: &Details,
    section: &Section,
    rows: &[Line],
    budgets: &[Budget],
    cx: &App,
) -> Div {
    let show = details.shows_budgets(section, budgets);
    let extra = if show { 4. * BUDGET_WIDTH } else { 0. };
    let mut header = sheet_row(cx)
        .child(header_cell(
            details.first_column_heading(section),
            Some(CATEGORY_WIDTH),
            Align::Left,
            cx,
        ))
        .child(header_cell("Month", Some(MONEY_WIDTH), Align::Right, cx));
    if show {
        header = header.children(budget_headers(cx));
    }
    header = header.child(header_cell("YTD", Some(MONEY_WIDTH), Align::Right, cx));
    if show {
        header = header.children(budget_headers(cx));
    }
    let mut table = v_flex()
        .w(px(CATEGORY_WIDTH + 3. * MONEY_WIDTH + extra))
        .flex_shrink_0()
        .child(header.child(header_cell("All Time", Some(MONEY_WIDTH), Align::Right, cx)));
    for line in rows {
        let budget = details.line_budget(section, line, budgets);
        let row = sheet_row(cx).child(text_cell(
            line.name.clone(),
            Some(CATEGORY_WIDTH),
            Align::Left,
        ));
        table = table.child(month_row(row, &line.totals, show, budget.as_ref(), cx));
    }
    let budget = details.total_budget(section, budgets);
    let row = sheet_row(cx).font_weight(FontWeight::BOLD).child(text_cell(
        "Total",
        Some(CATEGORY_WIDTH),
        Align::Left,
    ));
    table.child(month_row(row, &section.total, show, budget.as_ref(), cx))
}

/// A Jan–Dec cell of a budgeted month: the user's Good colour within the
/// month's budget, Bad over it.
fn budgeted_cell(amount: Money, progress: BudgetProgress, cx: &App) -> Div {
    let colors = cell_colors(&active_palette(cx), progress.role());
    paint_cell(amount_cell(amount, Some(YEAR_MONEY_WIDTH)), colors)
}

/// A Jan–Dec cell shaded by size relative to the section's largest month.
fn shaded_cell(section: &Section, amount: Money) -> Div {
    let shade = section.intensity(amount);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a fraction between 0 and 1"
    )]
    let alpha = 0.12 + 0.68 * shade as f32;
    amount_cell(amount, Some(YEAR_MONEY_WIDTH)).when(amount.is_positive(), |cell| {
        cell.bg(section_color(section, alpha))
            .text_color(rgb(SHEET_TEXT))
    })
}

/// Category | January … December | Total, for each section; month cells
/// shaded by size relative to the section's largest month. A month with a
/// budget is coloured Good or Bad (within or over) instead.
fn year_table(details: &Details, rows: &[Vec<Line>; 3], budgets: &[Budget], cx: &App) -> Div {
    let mut table = v_flex()
        .w_full()
        .min_w(px(YEAR_CATEGORY_WIDTH + 13. * YEAR_MONEY_WIDTH));
    for (section, rows) in details.sections().into_iter().zip(rows) {
        table = table.child(
            sheet_row(cx)
                .child(header_cell(
                    details.first_column_heading(section),
                    Some(YEAR_CATEGORY_WIDTH),
                    Align::Left,
                    cx,
                ))
                .children(
                    MONTH_NAMES
                        .iter()
                        .map(|name| header_cell(*name, Some(YEAR_MONEY_WIDTH), Align::Right, cx)),
                )
                .child(header_cell("Total", None, Align::Right, cx)),
        );
        for line in rows {
            let line_budget = details.line_budget(section, line, budgets);
            table = table.child(
                sheet_row(cx)
                    .child(text_cell(
                        line.name.clone(),
                        Some(YEAR_CATEGORY_WIDTH),
                        Align::Left,
                    ))
                    .children(line.totals.by_month.iter().enumerate().map(|(i, amount)| {
                        match line_budget.and_then(|b| b.by_month[i]) {
                            Some(progress) => budgeted_cell(*amount, progress, cx),
                            None => shaded_cell(section, *amount),
                        }
                    }))
                    .child(amount_cell(line.totals.year(), None).font_weight(FontWeight::BOLD)),
            );
        }
        let total = &section.total;
        let total_budget = details.total_budget(section, budgets);
        table = table.child(
            sheet_row(cx)
                .font_weight(FontWeight::BOLD)
                .child(text_cell("Total", Some(YEAR_CATEGORY_WIDTH), Align::Left))
                .children(total.by_month.iter().enumerate().map(|(i, amount)| {
                    match total_budget.and_then(|b| b.by_month[i]) {
                        Some(progress) => budgeted_cell(*amount, progress, cx),
                        None => amount_cell(*amount, Some(YEAR_MONEY_WIDTH)),
                    }
                }))
                .child(amount_cell(total.year(), None)),
        );
    }
    table
}

impl Render for DetailsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let details = self.details();
        let rows = details
            .sections()
            .map(|section| self.rows(&details, section));
        // Each pie sits right of its table when there is room, else wraps below it.
        let month_sections = details
            .sections()
            .into_iter()
            .zip(&rows)
            .map(|(section, rows)| {
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap_4()
                    .child(month_table(&details, section, rows, &self.data.budgets, cx))
                    .when_some(self.pie(section), |row, pie| {
                        row.child(pie_block(section, pie, self.hover_in(section.flow), cx))
                    })
            });
        let month_sections: Vec<Div> = month_sections.collect();
        div()
            .id("details-page")
            .size_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .gap_3()
                    .p_3()
                    .child(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .flex_wrap()
                            .child(self.picker.clone())
                            .child(
                                div()
                                    .debug_selector(|| "details-view-toggle".into())
                                    .child(self.view_toggle(cx)),
                            )
                            .child(
                                div()
                                    .debug_selector(|| "details-scope-toggle".into())
                                    .child(self.scope_toggle(cx)),
                            ),
                    )
                    .child(
                        panel(format!("Month to Date · {}", details.month), cx)
                            .child(v_flex().gap_4().children(month_sections)),
                    )
                    .child(
                        panel(format!("Year to Date · {}", details.month.year()), cx).child(
                            div()
                                .id("year-grid")
                                .w_full()
                                .overflow_x_scrollbar()
                                .child(year_table(&details, &rows, &self.data.budgets, cx)),
                        ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{TestAppContext, VisualTestContext};
    use txn_core::details::Flow;

    use super::*;
    use crate::fixtures::{account, category, date, txn};

    fn month(year: i32, number: u32) -> Month {
        Month::new(year, number).unwrap()
    }

    fn mount(cx: &mut TestAppContext) -> (Entity<DetailsPage>, &mut VisualTestContext) {
        cx.update(gpui_kit::init);
        let (page, cx) = cx.add_window_view(DetailsPage::new);
        let checking = account(1, "Checking", true);
        let employer = account(2, "Employer", false);
        let shop = account(3, "Shop", false);
        let savings = account(4, "Savings", true);
        let data = Rc::new(Snapshot {
            transactions: vec![
                txn(1, date(2020, 3, 5), 10_000, &employer, &checking),
                txn(2, date(2020, 4, 9), 2_500, &checking, &shop),
                txn(3, date(2020, 4, 20), 3_000, &checking, &savings),
            ],
            accounts: vec![checking, employer, shop, savings],
            categories: vec![
                category(1, txn_core::OTHER_CATEGORY),
                category(2, txn_core::START_CATEGORY),
                category(3, "Groceries"),
            ],
            ..Snapshot::default()
        });
        page.update_in(cx, |page, window, cx| page.set_data(data, window, cx));
        (page, cx)
    }

    #[gpui_kit::test]
    fn starts_on_this_month(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        let shown = page.read_with(cx, |page, _| page.details().month);
        assert_eq!(shown, Month::containing(today()));
    }

    #[gpui_kit::test]
    fn splits_income_debit_and_transfers_for_the_month(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.set_month(month(2020, 4), window, cx);
        });
        let totals = page.read_with(cx, |page, _| {
            let details = page.details();
            (
                details.income.total.month.cents(),
                details.income.total.year_to_date.cents(),
                details.debit.total.month.cents(),
                details.transfers.total.month.cents(),
            )
        });
        assert_eq!(totals, (0, 10_000, 2_500, 3_000));
    }

    #[gpui_kit::test]
    fn picking_a_month_in_the_picker_shows_it(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        let picker = page.read_with(cx, |page, _| page.picker.clone());
        picker.update_in(cx, |picker, window, cx| {
            picker.choose(month(2020, 3), window, cx);
        });
        cx.run_until_parked();
        let income = page.read_with(cx, |page, _| page.details().income.total.month.cents());
        assert_eq!(income, 10_000);
    }

    #[gpui_kit::test]
    fn sections_are_income_debit_then_transfers(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        let flows = page.read_with(cx, |page, _| page.details().sections().map(|s| s.flow));
        assert_eq!(flows, [Flow::Income, Flow::Debit, Flow::Transfer]);
    }

    fn rows(
        page: &Entity<DetailsPage>,
        cx: &mut VisualTestContext,
        section: fn(&Details) -> &Section,
    ) -> Vec<String> {
        page.read_with(cx, |page, _| {
            let details = page.details();
            page.rows(&details, section(&details))
                .into_iter()
                .map(|line| line.name)
                .collect()
        })
    }

    fn debit_rows(page: &Entity<DetailsPage>, cx: &mut VisualTestContext) -> Vec<String> {
        rows(page, cx, |details| &details.debit)
    }

    fn scope(page: &Entity<DetailsPage>, cx: &mut VisualTestContext) -> RowScope {
        page.read_with(cx, |page, _| page.scope)
    }

    /// April 2020 with "Show all" ticked.
    fn show_all_in_april(page: &Entity<DetailsPage>, cx: &mut VisualTestContext) {
        page.update_in(cx, |page, window, cx| {
            page.set_month(month(2020, 4), window, cx);
            page.choose_scope(RowScope::All, cx);
        });
    }

    mod row_scope {
        use super::*;

        #[gpui_kit::test]
        fn starts_on_active_rows(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            assert_eq!(scope(&page, cx), RowScope::Active);
        }

        #[gpui_kit::test]
        fn active_rows_need_money_in_the_month(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            page.update_in(cx, |page, window, cx| {
                page.set_month(month(2020, 4), window, cx);
            });
            // Income has year-to-date money in April but none in the month.
            assert_eq!(
                rows(&page, cx, |details| &details.income),
                Vec::<String>::new()
            );
        }

        #[gpui_kit::test]
        fn show_all_lists_every_category_but_start(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            show_all_in_april(&page, cx);
            assert_eq!(
                debit_rows(&page, cx),
                ["Groceries", txn_core::OTHER_CATEGORY]
            );
        }

        #[gpui_kit::test]
        fn show_all_lists_every_tracked_account(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            show_all_in_april(&page, cx);
            page.update_in(cx, |page, _, cx| page.choose_view(DetailsView::Account, cx));
            assert_eq!(debit_rows(&page, cx), ["Checking", "Savings"]);
        }

        #[gpui_kit::test]
        fn show_all_keeps_section_totals(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            show_all_in_april(&page, cx);
            let total = page.read_with(cx, |page, _| page.details().debit.total.month.cents());
            assert_eq!(total, 2_500);
        }

        #[gpui_kit::test]
        fn clicking_the_checkbox_shows_all(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            cx.run_until_parked();
            let checkbox = cx.debug_bounds("details-scope-toggle").unwrap();
            cx.simulate_click(checkbox.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            assert_eq!(scope(&page, cx), RowScope::All);
        }

        #[gpui_kit::test]
        fn clicking_the_checkbox_again_shows_active_rows(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            page.update_in(cx, |page, _, cx| page.choose_scope(RowScope::All, cx));
            cx.run_until_parked();
            let checkbox = cx.debug_bounds("details-scope-toggle").unwrap();
            cx.simulate_click(checkbox.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            assert_eq!(scope(&page, cx), RowScope::Active);
        }

        #[gpui_kit::test]
        fn kept_through_sync_month_and_view_changes(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            page.update_in(cx, |page, _, cx| page.choose_scope(RowScope::All, cx));
            let fresh = page.read_with(cx, |page, _| (*page.data).clone());
            page.update_in(cx, |page, window, cx| {
                page.set_data(Rc::new(fresh), window, cx);
                page.choose_view(DetailsView::Account, cx);
            });
            let picker = page.read_with(cx, |page, _| page.picker.clone());
            picker.update_in(cx, |picker, window, cx| {
                picker.choose(month(2020, 3), window, cx);
            });
            cx.run_until_parked();
            assert_eq!(scope(&page, cx), RowScope::All);
        }
    }

    mod pie {
        use super::*;

        #[gpui_kit::test]
        fn every_section_with_money_gets_a_pie(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            let shown = page.read_with(cx, |page, _| {
                let details = page.details();
                details.sections().map(|s| page.pie(s).is_some())
            });
            assert_eq!(shown, [true, true, true]);
        }

        /// Debit in April 2020 from three categories, biggest first.
        fn mount_three_categories(
            cx: &mut TestAppContext,
        ) -> (Entity<DetailsPage>, &mut VisualTestContext) {
            cx.update(gpui_kit::init);
            let (page, cx) = cx.add_window_view(DetailsPage::new);
            let checking = account(1, "Checking", true);
            let shop = account(2, "Shop", false);
            let transactions = [("Rent", 30_000), ("Food", 20_000), ("Fun", 10_000)]
                .into_iter()
                .zip(1..)
                .map(|((name, cents), id)| {
                    let mut t = txn(id, date(2020, 4, 5), cents, &checking, &shop);
                    t.category = category(id + 10, name);
                    t
                })
                .collect();
            let data = Rc::new(Snapshot {
                transactions,
                accounts: vec![checking, shop],
                ..Snapshot::default()
            });
            page.update_in(cx, |page, window, cx| {
                page.set_data(data, window, cx);
                page.set_month(month(2020, 4), window, cx);
            });
            (page, cx)
        }

        fn debit_legend(page: &Entity<DetailsPage>, cx: &mut VisualTestContext) -> Vec<String> {
            page.read_with(cx, |page, _| {
                let details = page.details();
                page.pie(&details.debit)
                    .expect("debit has money")
                    .legend()
                    .into_iter()
                    .map(|entry| entry.name)
                    .collect()
            })
        }

        #[gpui_kit::test]
        fn the_limit_folds_the_rest_into_everything_else(cx: &mut TestAppContext) {
            let (page, cx) = mount_three_categories(cx);
            page.update_in(cx, |page, _, cx| page.set_pie_slices(2, cx));
            assert_eq!(
                debit_legend(&page, cx),
                ["Food", "Rent", txn_core::details::REST_NAME]
            );
        }

        #[gpui_kit::test]
        fn a_limit_above_the_line_count_has_no_rest_entry(cx: &mut TestAppContext) {
            let (page, cx) = mount_three_categories(cx);
            page.update_in(cx, |page, _, cx| page.set_pie_slices(5, cx));
            assert_eq!(debit_legend(&page, cx), ["Food", "Fun", "Rent"]);
        }

        #[gpui_kit::test]
        fn changing_the_limit_clears_the_hover(cx: &mut TestAppContext) {
            let (page, cx) = mount_three_categories(cx);
            page.update_in(cx, |page, _, cx| {
                page.hovered = Some(PieHover {
                    flow: Flow::Debit,
                    local: point(px(1.), px(1.)),
                    name: "Rent".into(),
                    text: String::new(),
                });
                page.set_pie_slices(2, cx);
            });
            assert_eq!(page.read_with(cx, |page, _| page.hovered.clone()), None);
        }

        #[gpui_kit::test]
        fn no_pie_without_money(cx: &mut TestAppContext) {
            cx.update(gpui_kit::init);
            let (page, cx) = cx.add_window_view(DetailsPage::new);
            let shown = page.read_with(cx, |page, _| {
                let details = page.details();
                details.sections().map(|s| page.pie(s).is_some())
            });
            assert_eq!(shown, [false, false, false]);
        }

        #[gpui_kit::test]
        fn page_draws_with_pies(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            page.update_in(cx, |page, window, cx| {
                page.set_month(month(2020, 4), window, cx);
                page.choose_scope(RowScope::All, cx);
            });
            cx.run_until_parked();
            assert!(cx.debug_bounds("details-scope-toggle").is_some());
        }
    }

    mod hover {
        use gpui_kit::{Modifiers, size};
        use txn_core::details::{Period, Ring};

        use super::*;

        fn slice(name: &str, start: f64, end: f64) -> Slice {
            Slice {
                name: name.to_owned(),
                slot: 0,
                rest: false,
                amount: Money::from_cents(1_000),
                fraction: end - start,
                start,
                end,
            }
        }

        fn ring(period: Period, slices: Vec<Slice>) -> Ring {
            Ring {
                period,
                total: Money::from_cents(1_000),
                slices,
            }
        }

        /// Month: "Gas" for the first quarter, then "Rent"; the other rings
        /// are one "Food" slice.
        fn pie() -> Pie {
            Pie {
                rings: [
                    ring(
                        Period::Month,
                        vec![slice("Gas", 0.0, 0.25), slice("Rent", 0.25, 1.0)],
                    ),
                    ring(Period::YearToDate, vec![slice("Food", 0.0, 1.0)]),
                    ring(Period::AllTime, vec![slice("Food", 0.0, 1.0)]),
                ],
            }
        }

        /// A 200 px square at (100, 50).
        fn square() -> Bounds<Pixels> {
            Bounds::new(point(px(100.), px(50.)), size(px(200.), px(200.)))
        }

        fn hover(x: f32, y: f32) -> Option<PieHover> {
            hover_at(Flow::Debit, &pie(), square(), point(px(x), px(y)))
        }

        #[test]
        fn centre_maps_to_the_origin() {
            assert_eq!(
                pie_coordinates(square(), point(px(200.), px(150.))),
                Some((0.0, 0.0))
            );
        }

        #[test]
        fn right_edge_mid_height_maps_to_x_one() {
            assert_eq!(
                pie_coordinates(square(), point(px(300.), px(150.))),
                Some((1.0, 0.0))
            );
        }

        #[test]
        fn top_edge_maps_to_y_minus_one() {
            assert_eq!(
                pie_coordinates(square(), point(px(200.), px(50.))),
                Some((0.0, -1.0))
            );
        }

        #[test]
        fn empty_square_has_no_coordinates() {
            let empty = Bounds::new(point(px(10.), px(10.)), size(px(0.), px(0.)));
            assert_eq!(pie_coordinates(empty, point(px(10.), px(10.))), None);
        }

        #[test]
        fn centre_is_the_all_time_ring() {
            let text = hover(200., 150.).map(|h| h.text);
            let expected = slice("Food", 0.0, 1.0).tooltip(Period::AllTime);
            assert_eq!(text, Some(expected));
        }

        #[test]
        fn just_inside_the_right_edge_is_the_month_ring_at_a_quarter_turn() {
            let text = hover(299., 150.).map(|h| h.text);
            let expected = slice("Rent", 0.25, 1.0).tooltip(Period::Month);
            assert_eq!(text, Some(expected));
        }

        #[test]
        fn upper_right_of_the_month_ring_is_the_first_slice() {
            // 45° clockwise from 12 o'clock at radius 0.85.
            let offset = 0.85 * 100. * std::f32::consts::FRAC_1_SQRT_2;
            let name = hover(200. + offset, 150. - offset).map(|h| h.name);
            assert_eq!(name.as_deref(), Some("Gas"));
        }

        #[test]
        fn corner_of_the_square_is_nothing() {
            assert_eq!(hover(101., 51.), None);
        }

        #[test]
        fn gap_between_rings_is_nothing() {
            // Radius 0.66: between Month (0.68) and Year to date (0.64).
            assert_eq!(hover(266., 150.), None);
        }

        #[test]
        fn hover_keeps_flow_and_position_in_the_square() {
            let h = hover(200., 150.).unwrap();
            assert_eq!((h.flow, h.local), (Flow::Debit, point(px(100.), px(100.))));
        }

        fn hovered(page: &Entity<DetailsPage>, cx: &mut VisualTestContext) -> Option<String> {
            page.read_with(cx, |page, _| page.hovered.as_ref().map(|h| h.text.clone()))
        }

        /// The income pie's centre: the All time ring (Employer → Checking,
        /// category Other).
        fn income_centre(cx: &mut VisualTestContext) -> Point<Pixels> {
            cx.run_until_parked();
            cx.debug_bounds(pie_selector(Flow::Income))
                .expect("income pie drawn")
                .center()
        }

        fn expected_income_tooltip(
            page: &Entity<DetailsPage>,
            cx: &mut VisualTestContext,
        ) -> String {
            page.read_with(cx, |page, _| {
                let pie = page.details().income.pie(page.pie_slices);
                let (period, slice) = pie.slice_at(0.0, 0.0).unwrap();
                slice.tooltip(period)
            })
        }

        #[gpui_kit::test]
        fn moving_over_a_slice_shows_its_tooltip(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            let centre = income_centre(cx);
            cx.simulate_mouse_move(centre, None, Modifiers::default());
            cx.run_until_parked();
            let expected = expected_income_tooltip(&page, cx);
            assert_eq!(hovered(&page, cx), Some(expected));
        }

        #[gpui_kit::test]
        fn tooltip_is_drawn(cx: &mut TestAppContext) {
            let (_page, cx) = mount(cx);
            let centre = income_centre(cx);
            cx.simulate_mouse_move(centre, None, Modifiers::default());
            cx.run_until_parked();
            assert!(cx.debug_bounds("details-pie-tooltip").is_some());
        }

        #[gpui_kit::test]
        fn moving_into_a_ring_gap_hides_it(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            let centre = income_centre(cx);
            cx.simulate_mouse_move(centre, None, Modifiers::default());
            cx.run_until_parked();
            let gap = point(centre.x + px(0.66 * PIE_SIZE / 2.), centre.y);
            cx.simulate_mouse_move(gap, None, Modifiers::default());
            cx.run_until_parked();
            assert_eq!(hovered(&page, cx), None);
        }

        #[gpui_kit::test]
        fn leaving_the_square_hides_it(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            let centre = income_centre(cx);
            cx.simulate_mouse_move(centre, None, Modifiers::default());
            cx.run_until_parked();
            cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
            cx.run_until_parked();
            assert_eq!(hovered(&page, cx), None);
        }

        #[gpui_kit::test]
        fn new_data_clears_it(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            let centre = income_centre(cx);
            cx.simulate_mouse_move(centre, None, Modifiers::default());
            cx.run_until_parked();
            let fresh = page.read_with(cx, |page, _| (*page.data).clone());
            page.update_in(cx, |page, window, cx| {
                page.set_data(Rc::new(fresh), window, cx);
            });
            assert_eq!(hovered(&page, cx), None);
        }
    }

    #[gpui_kit::test]
    fn starts_on_the_category_view(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        let view = page.read_with(cx, |page, _| page.details().view);
        assert_eq!(view, DetailsView::Category);
    }

    #[gpui_kit::test]
    fn account_toggle_switches_rows_to_accounts(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.set_month(month(2020, 4), window, cx);
            page.choose_view(DetailsView::Account, cx);
        });
        assert_eq!(debit_rows(&page, cx), ["Checking"]);
    }

    #[gpui_kit::test]
    fn clicking_account_in_the_toggle_shows_accounts(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        cx.run_until_parked();
        let toggle = cx.debug_bounds("details-view-toggle").unwrap();
        let account_button =
            gpui_kit::point(toggle.right() - toggle.size.width / 4., toggle.center().y);
        cx.simulate_click(account_button, gpui_kit::Modifiers::default());
        cx.run_until_parked();
        let view = page.read_with(cx, |page, _| page.details().view);
        assert_eq!(view, DetailsView::Account);
    }

    #[gpui_kit::test]
    fn category_toggle_switches_rows_back(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.set_month(month(2020, 4), window, cx);
            page.choose_view(DetailsView::Account, cx);
            page.choose_view(DetailsView::Category, cx);
        });
        assert_eq!(debit_rows(&page, cx), [txn_core::OTHER_CATEGORY]);
    }

    #[gpui_kit::test]
    fn changing_month_keeps_the_view(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        page.update_in(cx, |page, _, cx| page.choose_view(DetailsView::Account, cx));
        let picker = page.read_with(cx, |page, _| page.picker.clone());
        picker.update_in(cx, |picker, window, cx| {
            picker.choose(month(2020, 3), window, cx);
        });
        cx.run_until_parked();
        let view = page.read_with(cx, |page, _| page.details().view);
        assert_eq!(view, DetailsView::Account);
    }

    #[gpui_kit::test]
    fn sync_keeps_the_view(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        page.update_in(cx, |page, _, cx| page.choose_view(DetailsView::Account, cx));
        let fresh = page.read_with(cx, |page, _| (*page.data).clone());
        page.update_in(cx, |page, window, cx| {
            page.set_data(Rc::new(fresh), window, cx);
        });
        cx.run_until_parked();
        let view = page.read_with(cx, |page, _| page.details().view);
        assert_eq!(view, DetailsView::Account);
    }

    #[gpui_kit::test]
    fn account_view_names_the_first_column_and_transfers_out(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        page.update_in(cx, |page, _, cx| page.choose_view(DetailsView::Account, cx));
        let headings = page.read_with(cx, |page, _| {
            let details = page.details();
            details
                .sections()
                .map(|section| details.first_column_heading(section))
        });
        assert_eq!(
            headings,
            [
                "Income · Account",
                "Debit · Account",
                "Transfers out · Account"
            ]
        );
    }

    #[gpui_kit::test]
    fn sync_keeps_the_picked_month(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        let picker = page.read_with(cx, |page, _| page.picker.clone());
        picker.update_in(cx, |picker, window, cx| {
            picker.choose(month(2020, 3), window, cx);
        });
        cx.run_until_parked();
        let fresh = page.read_with(cx, |page, _| (*page.data).clone());
        page.update_in(cx, |page, window, cx| {
            page.set_data(Rc::new(fresh), window, cx);
        });
        cx.run_until_parked();
        let state = (
            page.read_with(cx, |page, _| page.details().month),
            picker.read_with(cx, |picker, _| picker.month()),
        );
        assert_eq!(state, (month(2020, 3), month(2020, 3)));
    }

    mod budgets {
        use super::*;
        use crate::fixtures::budget;

        #[test]
        fn no_budget_gives_blank_cells() {
            assert_eq!(budget_texts(None), (String::new(), String::new()));
        }

        #[test]
        fn budget_and_left_show_the_amounts() {
            let progress =
                BudgetProgress::new(Money::from_cents(50_000), Money::from_cents(12_345));
            assert_eq!(
                budget_texts(Some(progress)),
                ("$500.00".to_owned(), "$376.55".to_owned())
            );
        }

        #[test]
        fn left_is_negative_when_over() {
            let progress =
                BudgetProgress::new(Money::from_cents(10_000), Money::from_cents(12_000));
            assert_eq!(budget_texts(Some(progress)).1, "-$20.00");
        }

        #[gpui_kit::test]
        fn the_debit_table_gets_budget_columns_only_with_a_budget(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            let shown = |cx: &mut VisualTestContext| {
                page.read_with(cx, |page, _| {
                    let details = page.details();
                    details.shows_budgets(&details.debit, &page.data.budgets)
                })
            };
            let before = shown(cx);
            let mut data = Snapshot::clone(&page.read_with(cx, |page, _| Rc::clone(&page.data)));
            data.budgets = vec![budget(
                1,
                &category(3, "Groceries"),
                date(Month::containing(today()).year(), 1, 1),
                20_000,
            )];
            page.update_in(cx, |page, window, cx| {
                page.set_data(Rc::new(data), window, cx);
            });
            assert_eq!((before, shown(cx)), (false, true));
        }
    }
}
