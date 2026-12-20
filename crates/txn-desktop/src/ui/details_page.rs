//! Details part of the Summary page: income and debit per category (or per tracked account,
//! with the Category | Account toggle) for the chosen month, its year to
//! date and all time, each section beside a three-ring pie (month, year to
//! date, all time), and month by month across its year. "Show all
//! categories/accounts" also lists rows with nothing in the month.
//! Hovering a pie slice shows its `Slice::tooltip` beside the cursor.
//! The Summary page owns the month picker and tells this view the month;
//! this view keeps the Category | Account toggle and the row scope.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonGroup};
use gpui_kit::component::chart::PieChart;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Bounds, Context, Div, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, MouseMoveEvent, ParentElement as _, Pixels, Point,
    Render, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window, canvas,
    div, point, prelude::FluentBuilder as _, px,
};
use txn_core::budgets::{BudgetBook, BudgetProgress, LineBudget};
use txn_core::colors::ColorRole;
use txn_core::details::{
    Compare, DEFAULT_PIE_SLICES, Details, DetailsView, Flow, Line, Pie, RING_KEY, RowScope,
    Section, SectionLine, Slice, Totals, toggle_group,
};
use txn_core::empty;
use txn_core::messages::{
    BUDGET_COLUMN, LEFT_COLUMN, SECTION_LINE_SEPARATOR, YTD_BUDGET_COLUMN, YTD_LEFT_COLUMN,
};
use txn_core::{CategoryGroupId, MONTH_NAMES, Money, Month, Snapshot, SummarySection};

use crate::dates::today;
use crate::grid::Align;
use crate::ui::fold::{FoldToggled, SectionMarks, fold_panel};
use crate::ui::palette::{active_palette, role_text, to_hsla};
use crate::ui::style::{
    empty_state, header_cell, pie_color, shade_colors, sheet_row, swatch_of, text_cell,
};
use crate::ui::{PageEvent, row_id};

const CATEGORY_WIDTH: f32 = 170.;
const MONEY_WIDTH: f32 = 115.;
/// Width of a Budget or Left column ("✗ -$12,345.00" fits).
const BUDGET_WIDTH: f32 = 120.;
/// Width of a vs prev or vs last year column ("▲ $123,456.00" fits).
const COMPARE_WIDTH: f32 = 125.;
const YEAR_CATEGORY_WIDTH: f32 = 150.;
const YEAR_MONEY_WIDTH: f32 = 92.;
/// Width and height of a section's pie.
const PIE_SIZE: f32 = 200.;
/// Width of the pie with its legend underneath.
const PIE_BLOCK_WIDTH: f32 = 320.;

/// The Details view inside the Summary page.
pub struct DetailsPage {
    data: Rc<Snapshot>,
    month: Month,
    /// Category or Account rows; kept through month changes and syncs.
    view: DetailsView,
    /// Rows with money this month, or every category/account; kept like `view`.
    scope: RowScope,
    /// Category groups whose categories are listed under them (clicking a
    /// group's name toggles it); kept like `view`.
    open_groups: Vec<CategoryGroupId>,
    /// The pie slice under the mouse, if any (one across all pies).
    hovered: Option<PieHover>,
    /// How many lines each pie shows before "Everything else" (the user's
    /// `pie_slices` setting).
    pie_slices: usize,
    /// The folded Summary sections (the user's `folded` setting); this view
    /// folds `Month` and `Year`.
    folded: Vec<SummarySection>,
    /// Where the section panels are, for the Summary page's jump bar.
    marks: SectionMarks,
}

impl EventEmitter<FoldToggled> for DetailsPage {}

impl EventEmitter<PageEvent> for DetailsPage {}

impl DetailsPage {
    /// Creates the view showing the current month.
    pub fn new(_: &mut Context<Self>) -> Self {
        Self {
            data: Rc::default(),
            month: Month::containing(today()),
            view: DetailsView::default(),
            scope: RowScope::default(),
            open_groups: Vec::new(),
            hovered: None,
            pie_slices: DEFAULT_PIE_SLICES as usize,
            folded: Vec::new(),
            marks: SectionMarks::default(),
        }
    }

    /// Shows the sections of `folded` folded (the user's setting).
    pub fn set_folded(&mut self, folded: &[SummarySection], cx: &mut Context<Self>) {
        if self.folded != folded {
            self.folded = folded.to_vec();
            self.hovered = None;
            cx.notify();
        }
    }

    /// Shares the Summary page's section marks (for jumps).
    pub fn set_marks(&mut self, marks: SectionMarks) {
        self.marks = marks;
    }

    /// Whether `section` is folded here.
    #[cfg(test)]
    pub fn is_folded(&self, section: SummarySection) -> bool {
        self.folded.contains(&section)
    }

    /// Asks the app to fold or unfold `section`.
    fn toggle(section: SummarySection, cx: &mut Context<Self>) {
        cx.emit(FoldToggled(section));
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
    pub fn set_data(&mut self, data: Rc<Snapshot>, cx: &mut Context<Self>) {
        self.data = data;
        self.hovered = None;
        cx.notify();
    }

    /// Shows `month` (the Summary page's picker changed).
    pub fn set_month(&mut self, month: Month, cx: &mut Context<Self>) {
        self.month = month;
        self.hovered = None;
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

    /// The rows of `section` listed in both tables under the chosen scope,
    /// with category groups (open ones followed by their categories).
    pub fn rows(&self, details: &Details, section: &Section) -> Vec<Line> {
        details.grouped_rows(
            section,
            self.scope,
            &self.data.categories,
            &self.data.accounts,
            &self.data.category_groups,
            &self.open_groups,
        )
    }

    /// Shows or hides the categories of `group` in both tables.
    pub fn toggle_group(&mut self, group: CategoryGroupId, cx: &mut Context<Self>) {
        toggle_group(&mut self.open_groups, group);
        cx.notify();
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

/// `cell` with its text coloured for `role` (the user's Good/Bad colours
/// when they read on this theme); Neutral keeps the normal text colour.
/// Never a fill.
fn role_text_cell(cell: Div, role: ColorRole, cx: &App) -> Div {
    let color = role_text(&active_palette(cx), role, cx.theme().is_dark());
    cell.when_some(color, |cell, color| cell.text_color(to_hsla(color)))
}

/// A section's summary line above its month table: the total, then the
/// change and the budget in the colours of the change and Left cells.
fn section_line_view(line: &SectionLine, cx: &App) -> Div {
    let mut view = h_flex().flex_wrap().text_sm().px_1();
    for (i, (text, role)) in line.pieces().into_iter().enumerate() {
        if i > 0 {
            view = view.child(SECTION_LINE_SEPARATOR);
        }
        view = view.child(role_text_cell(div().child(text.to_owned()), role, cx));
    }
    view
}

/// `cell` with an id, and `explanation` as its tooltip when there is one.
fn explained(cell: Div, id: SharedString, explanation: Option<String>) -> Stateful<Div> {
    cell.id(id).when_some(explanation, |cell, text| {
        let text = SharedString::from(text);
        cell.tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
    })
}

/// The Budget and Left cells of one period: blank without a budget, Left
/// as `✓`/`✗` text coloured Good within the budget and Bad over it. Both
/// have `explanation` as their tooltip; `key` makes their ids unique.
fn budget_cells(
    progress: Option<BudgetProgress>,
    explanation: Option<String>,
    key: &str,
    cx: &App,
) -> [Stateful<Div>; 2] {
    let (budget, left) = budget_texts(progress);
    let role = progress.map_or(ColorRole::Neutral, |p| p.role());
    let left = role_text_cell(text_cell(left, Some(BUDGET_WIDTH), Align::Right), role, cx);
    [
        explained(
            text_cell(budget, Some(BUDGET_WIDTH), Align::Right),
            row_id(key, "budget"),
            explanation.clone(),
        ),
        explained(left, row_id(key, "left"), explanation),
    ]
}

/// The Budget and Left texts of a period (both blank without a budget).
fn budget_texts(progress: Option<BudgetProgress>) -> (String, String) {
    progress.map_or_else(Default::default, |p| (p.budget.to_string(), p.left_text()))
}

/// The texts of a budget pair's headings: Budget/Left for the month pair,
/// YTD Budget/YTD Left for the year-to-date pair.
const fn budget_heading_texts(year_to_date: bool) -> [&'static str; 2] {
    if year_to_date {
        [YTD_BUDGET_COLUMN, YTD_LEFT_COLUMN]
    } else {
        [BUDGET_COLUMN, LEFT_COLUMN]
    }
}

/// The headings of a budget pair, after All Time.
fn budget_headers(year_to_date: bool, cx: &App) -> [Div; 2] {
    budget_heading_texts(year_to_date)
        .map(|text| header_cell(text, Some(BUDGET_WIDTH), Align::Right, cx))
}

/// The "vs prev" and "vs last year" cells of a row: the arrow and change
/// with its text coloured by `Compare::role` (plain unless significant),
/// and `Compare::explain` as the tooltip.
fn compare_cells(row: &MonthRow, cx: &App) -> [Stateful<Div>; 2] {
    Compare::ALL.map(|compare| {
        let cell = text_cell(compare.text(row.totals), Some(COMPARE_WIDTH), Align::Right);
        let cell = role_text_cell(cell, compare.role(row.flow, row.totals), cx);
        explained(
            cell,
            row_id(&row.key, compare.heading(row.month)),
            Some(compare.explain(row.month, row.totals)),
        )
    })
}

/// The comparison headings for `month`.
fn compare_headers(month: Month, cx: &App) -> [Div; 2] {
    Compare::ALL.map(|compare| {
        header_cell(
            compare.heading(month),
            Some(COMPARE_WIDTH),
            Align::Right,
            cx,
        )
    })
}

/// What one month-table row shows.
struct MonthRow<'a> {
    /// The section the row is in.
    flow: Flow,
    /// The selected month.
    month: Month,
    /// Unique element id prefix of the row.
    key: String,
    /// The row's figures.
    totals: &'a Totals,
    /// Whether the budget cells appear.
    show: bool,
    /// The row's budgets, if it has any.
    budget: Option<LineBudget>,
}

/// One month-table row: Month, vs prev, vs last year, YTD, All Time,
/// [Budget, Left, YTD Budget, YTD Left]. The budget cells appear when
/// `show`; they are blank without a `budget`.
fn month_row(cells: Div, row: &MonthRow, cx: &App) -> Div {
    let month = row.month;
    let pair = |year_to_date: bool| {
        let (progress, explanation) = match (year_to_date, row.budget) {
            (false, Some(b)) => (b.month, b.explain_month(month)),
            (true, Some(b)) => (b.year_to_date, b.explain_year_to_date(month)),
            (_, None) => (None, None),
        };
        let key = row_id(&row.key, if year_to_date { "ytd" } else { "month" });
        row.show
            .then(|| budget_cells(progress, explanation, &key, cx))
            .into_iter()
            .flatten()
    };
    cells
        .child(amount_cell(row.totals.month, Some(MONEY_WIDTH)))
        .children(compare_cells(row, cx))
        .child(amount_cell(row.totals.year_to_date, Some(MONEY_WIDTH)))
        .child(amount_cell(row.totals.all_time, Some(MONEY_WIDTH)))
        .children(pair(false))
        .children(pair(true))
}

/// Category | Month | vs prev | vs last year | YTD | All Time for one
/// section, with its total. A section with budgets also has Budget, Left,
/// YTD Budget and YTD Left after All Time.
fn month_table(
    details: &Details,
    section: &Section,
    rows: &[Line],
    budgets: BudgetBook<'_>,
    page: &Entity<DetailsPage>,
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
        .child(header_cell("Month", Some(MONEY_WIDTH), Align::Right, cx))
        .children(compare_headers(details.month, cx))
        .child(header_cell("YTD", Some(MONEY_WIDTH), Align::Right, cx))
        .child(header_cell("All Time", Some(MONEY_WIDTH), Align::Right, cx));
    if show {
        header = header
            .children(budget_headers(false, cx))
            .children(budget_headers(true, cx));
    }
    let mut table = v_flex()
        .w(px(CATEGORY_WIDTH
            + 3. * MONEY_WIDTH
            + 2. * COMPARE_WIDTH
            + extra))
        .flex_shrink_0()
        .child(header);
    for (i, line) in rows.iter().enumerate() {
        let row = MonthRow {
            flow: section.flow,
            month: details.month,
            key: format!("month-{}-{i}", section.flow.label()),
            totals: &line.totals,
            show,
            budget: details.line_budget(section, line, budgets),
        };
        let key = format!("month-name-{}-{i}", section.flow.label());
        let cells = sheet_row(cx).child(name_cell(line, CATEGORY_WIDTH, key, page));
        table = table.child(month_row(cells, &row, cx));
    }
    let row = MonthRow {
        flow: section.flow,
        month: details.month,
        key: format!("month-{}-total", section.flow.label()),
        totals: &section.total,
        show,
        budget: details.total_budget(section, budgets),
    };
    let cells = sheet_row(cx).font_weight(FontWeight::BOLD).child(text_cell(
        "Total",
        Some(CATEGORY_WIDTH),
        Align::Left,
    ));
    table.child(month_row(cells, &row, cx))
}

/// A Jan–Dec cell of a budgeted month: coloured text (the user's Good
/// within the month's budget, Bad over it), no fill, with the budget's
/// explanation as its tooltip.
fn budgeted_cell(
    amount: Money,
    progress: BudgetProgress,
    explanation: Option<String>,
    id: SharedString,
    cx: &App,
) -> Stateful<Div> {
    let cell = amount_cell(amount, Some(YEAR_MONEY_WIDTH));
    explained(role_text_cell(cell, progress.role(), cx), id, explanation)
}

/// A Jan–Dec cell shaded by size relative to the section's largest month,
/// in the section's own colour (never red).
fn shaded_cell(section: &Section, amount: Money, cx: &App) -> Div {
    let strength = to_f32(section.intensity(amount));
    let theme = cx.theme();
    let (background, text) =
        shade_colors(section.flow, strength, theme.is_dark(), theme.background);
    amount_cell(amount, Some(YEAR_MONEY_WIDTH)).when(amount.is_positive(), |cell| {
        cell.bg(background).text_color(text)
    })
}

/// A row's first cell: the name, or for a group a clickable `▸ Food` /
/// `▾ Food` that shows or hides its categories.
fn name_cell(line: &Line, width: f32, key: String, page: &Entity<DetailsPage>) -> AnyElement {
    let Some(group) = line.group() else {
        return text_cell(line.label(), Some(width), Align::Left).into_any_element();
    };
    let page = page.clone();
    text_cell(line.label(), Some(width), Align::Left)
        .font_weight(FontWeight::BOLD)
        .id(SharedString::from(key))
        .cursor_pointer()
        .tooltip(|window, cx| Tooltip::new(txn_core::messages::GROUP_TOGGLE_HINT).build(window, cx))
        .on_click(move |_, _, cx| {
            page.update(cx, |page, cx| page.toggle_group(group, cx));
        })
        .into_any_element()
}

/// The month number `index` (0 = January) of `year`.
fn month_at(year: i32, index: usize) -> Option<Month> {
    Month::new(year, u32::try_from(index + 1).ok()?)
}

/// Category | January … December | Total, for each section; month cells
/// shaded by size relative to the section's largest month. A month with a
/// budget has coloured text instead (Good within, Bad over) and no shading.
fn year_table(
    details: &Details,
    rows: &[Vec<Line>; 3],
    budgets: BudgetBook<'_>,
    page: &Entity<DetailsPage>,
    cx: &App,
) -> Div {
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
        let year = details.month.year();
        for line in rows {
            let line_budget = details.line_budget(section, line, budgets);
            table = table.child(
                sheet_row(cx)
                    .child(name_cell(
                        line,
                        YEAR_CATEGORY_WIDTH,
                        format!("year-name-{}-{}", section.flow.label(), line.name),
                        page,
                    ))
                    .children(line.totals.by_month.iter().enumerate().map(|(i, amount)| {
                        match line_budget.and_then(|b| b.by_month[i]) {
                            Some(progress) => {
                                let explanation = month_at(year, i)
                                    .and_then(|month| line_budget?.explain_month(month));
                                let id = row_id(
                                    "year",
                                    format!("{}-{}-{i}", section.flow.label(), line.name),
                                );
                                budgeted_cell(*amount, progress, explanation, id, cx)
                                    .into_any_element()
                            }
                            None => shaded_cell(section, *amount, cx).into_any_element(),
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
                        Some(progress) => {
                            let explanation = month_at(year, i)
                                .and_then(|month| total_budget?.explain_month(month));
                            let id = row_id("year", format!("{}-total-{i}", section.flow.label()));
                            budgeted_cell(*amount, progress, explanation, id, cx).into_any_element()
                        }
                        None => amount_cell(*amount, Some(YEAR_MONEY_WIDTH)).into_any_element(),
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
        let page = cx.entity();
        let data = Rc::clone(&self.data);
        let budgets = data.budget_book();
        let rows = details
            .sections()
            .map(|section| self.rows(&details, section));
        // No lines in any table and no money in any pie (a pie also counts
        // earlier months, so tables alone can be empty while it isn't).
        let nothing = rows.iter().all(Vec::is_empty)
            && details
                .sections()
                .into_iter()
                .all(|s| self.pie(s).is_none());
        let month_folded = self.folded.contains(&SummarySection::Month);
        let year_folded = self.folded.contains(&SummarySection::Year);
        // Each pie sits right of its table when there is room, else wraps below it.
        let month_sections = details
            .sections()
            .into_iter()
            .zip(&rows)
            .map(|(section, rows)| {
                let line = details.section_line(section, budgets);
                v_flex().gap_1().child(section_line_view(&line, cx)).child(
                    h_flex()
                        .flex_wrap()
                        .items_start()
                        .gap_4()
                        .child(month_table(&details, section, rows, budgets, &page, cx))
                        .when_some(self.pie(section), |row, pie| {
                            row.child(pie_block(section, pie, self.hover_in(section.flow), cx))
                        }),
                )
            });
        let month_sections: Vec<Div> = month_sections.collect();
        div().id("details-section").w_full().child(
            v_flex()
                .gap_3()
                .child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .flex_wrap()
                        .child(div().font_weight(FontWeight::BOLD).child("Details"))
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
                    fold_panel(
                        SummarySection::Month,
                        format!("Month to Date · {}", details.month),
                        month_folded,
                        &self.marks,
                        cx.listener(|_, _, _, cx| Self::toggle(SummarySection::Month, cx)),
                        cx,
                    )
                    .when(!month_folded, |panel| {
                        if nothing {
                            panel.child(empty_state(
                                empty::details(&self.data),
                                "empty-details-month",
                                cx,
                            ))
                        } else {
                            panel.child(v_flex().gap_4().children(month_sections))
                        }
                    }),
                )
                .child(
                    fold_panel(
                        SummarySection::Year,
                        format!("Year to Date · {}", details.month.year()),
                        year_folded,
                        &self.marks,
                        cx.listener(|_, _, _, cx| Self::toggle(SummarySection::Year, cx)),
                        cx,
                    )
                    .when(!year_folded, |panel| {
                        if nothing {
                            panel.child(empty_state(
                                empty::details(&self.data),
                                "empty-details-year",
                                cx,
                            ))
                        } else {
                            panel.child(
                                div().id("year-grid").w_full().overflow_x_scrollbar().child(
                                    year_table(&details, &rows, self.data.budget_book(), &page, cx),
                                ),
                            )
                        }
                    }),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Entity, TestAppContext, VisualTestContext};
    use txn_core::details::Flow;

    use super::*;
    use crate::fixtures::{account, category, date, txn};

    fn month(year: i32, number: u32) -> Month {
        Month::new(year, number).unwrap()
    }

    fn mount(cx: &mut TestAppContext) -> (Entity<DetailsPage>, &mut VisualTestContext) {
        cx.update(gpui_kit::init);
        let (page, cx) = cx.add_window_view(|_, cx| DetailsPage::new(cx));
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
        page.update_in(cx, |page, _, cx| page.set_data(data, cx));
        (page, cx)
    }

    #[gpui_kit::test]
    fn a_group_row_opens_to_show_its_categories(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        page.update_in(cx, |page, _, cx| {
            let mut data = (*page.data).clone();
            data.category_groups = vec![txn_core::CategoryGroup {
                id: CategoryGroupId(5),
                name: "Misc".into(),
                categories: vec![txn_core::CategoryId(1)],
            }];
            page.set_data(Rc::new(data), cx);
            page.set_month(month(2020, 4), cx);
        });
        let closed = rows(&page, cx, |details| &details.debit);
        page.update_in(cx, |page, _, cx| page.toggle_group(CategoryGroupId(5), cx));
        let open = rows(&page, cx, |details| &details.debit);
        assert_eq!(
            (closed, open),
            (
                vec!["Misc".to_owned()],
                vec!["Misc".to_owned(), txn_core::OTHER_CATEGORY.to_owned()]
            )
        );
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
        page.update_in(cx, |page, _, cx| {
            page.set_month(month(2020, 4), cx);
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
        page.update_in(cx, |page, _, cx| {
            page.set_month(month(2020, 4), cx);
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
            page.update_in(cx, |page, _, cx| {
                page.set_month(month(2020, 4), cx);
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
            page.update_in(cx, |page, _, cx| {
                page.set_data(Rc::new(fresh), cx);
                page.choose_view(DetailsView::Account, cx);
            });
            page.update_in(cx, |page, _, cx| page.set_month(month(2020, 3), cx));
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
            let (page, cx) = cx.add_window_view(|_, cx| DetailsPage::new(cx));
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
            page.update_in(cx, |page, _, cx| {
                page.set_data(data, cx);
                page.set_month(month(2020, 4), cx);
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
            let (page, cx) = cx.add_window_view(|_, cx| DetailsPage::new(cx));
            let shown = page.read_with(cx, |page, _| {
                let details = page.details();
                details.sections().map(|s| page.pie(s).is_some())
            });
            assert_eq!(shown, [false, false, false]);
        }

        #[gpui_kit::test]
        fn page_draws_with_pies(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            page.update_in(cx, |page, _, cx| {
                page.set_month(month(2020, 4), cx);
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
            page.update_in(cx, |page, _, cx| {
                page.set_data(Rc::new(fresh), cx);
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
        page.update_in(cx, |page, _, cx| {
            page.set_month(month(2020, 4), cx);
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
        page.update_in(cx, |page, _, cx| {
            page.set_month(month(2020, 4), cx);
            page.choose_view(DetailsView::Account, cx);
            page.choose_view(DetailsView::Category, cx);
        });
        assert_eq!(debit_rows(&page, cx), [txn_core::OTHER_CATEGORY]);
    }

    #[gpui_kit::test]
    fn changing_month_keeps_the_view(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        page.update_in(cx, |page, _, cx| page.choose_view(DetailsView::Account, cx));
        page.update_in(cx, |page, _, cx| page.set_month(month(2020, 3), cx));
        let view = page.read_with(cx, |page, _| page.details().view);
        assert_eq!(view, DetailsView::Account);
    }

    #[gpui_kit::test]
    fn sync_keeps_the_view(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        page.update_in(cx, |page, _, cx| page.choose_view(DetailsView::Account, cx));
        let fresh = page.read_with(cx, |page, _| (*page.data).clone());
        page.update_in(cx, |page, _, cx| {
            page.set_data(Rc::new(fresh), cx);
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
    fn sync_keeps_the_month(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        page.update_in(cx, |page, _, cx| page.set_month(month(2020, 3), cx));
        let fresh = page.read_with(cx, |page, _| (*page.data).clone());
        page.update_in(cx, |page, _, cx| page.set_data(Rc::new(fresh), cx));
        let shown = page.read_with(cx, |page, _| page.details().month);
        assert_eq!(shown, month(2020, 3));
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
                ("$500.00".to_owned(), "✓ $376.55".to_owned())
            );
        }

        #[test]
        fn the_month_pair_is_budget_and_left() {
            assert_eq!(budget_heading_texts(false), ["Budget", "Left"]);
        }

        #[test]
        fn the_year_to_date_pair_is_ytd_budget_and_ytd_left() {
            assert_eq!(budget_heading_texts(true), ["YTD Budget", "YTD Left"]);
        }

        #[test]
        fn left_is_crossed_and_negative_when_over() {
            let progress =
                BudgetProgress::new(Money::from_cents(10_000), Money::from_cents(12_000));
            assert_eq!(budget_texts(Some(progress)).1, "✗ -$20.00");
        }

        #[gpui_kit::test]
        fn tooltips_and_coloured_text_draw_with_budgets(cx: &mut TestAppContext) {
            let (page, cx) = mount(cx);
            let mut data = Snapshot::clone(&page.read_with(cx, |page, _| Rc::clone(&page.data)));
            data.budgets = vec![budget(
                1,
                &category(3, "Groceries"),
                date(2020, 1, 1),
                1_000,
            )];
            page.update_in(cx, |page, _, cx| {
                page.set_data(Rc::new(data), cx);
                page.set_month(month(2020, 4), cx);
                page.choose_scope(RowScope::All, cx);
            });
            cx.run_until_parked();
            assert!(cx.debug_bounds("details-scope-toggle").is_some());
        }

        #[test]
        fn a_change_cell_explains_itself() {
            let mut totals = Totals::default();
            totals.month = Money::from_cents(2_699);
            totals.previous_month = Money::from_cents(252_699);
            assert_eq!(
                Compare::PreviousMonth.explain(month(2026, 12), &totals),
                "Nov 2026 $2,526.99 → Dec 2026 $26.99 (−99%)"
            );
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
            page.update_in(cx, |page, _, cx| {
                page.set_data(Rc::new(data), cx);
            });
            assert_eq!((before, shown(cx)), (false, true));
        }
    }
}
