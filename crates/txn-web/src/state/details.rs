//! State of the Details part of the Summary page (Category | Account view and
//! row scope; the month is the page's), the inline style of its shaded year
//! cells and its cell tooltips.

use chrono::NaiveDate;
use txn_core::budgets::LineBudget;
use txn_core::details::toggle_group;
use txn_core::details::{Details, DetailsView, Line, RowScope, Section};
use txn_core::{CategoryGroupId, Money, Month, Snapshot};

/// Something the user did in the Details part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailsAction {
    /// A button of the Category | Account toggle.
    View(DetailsView),
    /// The "Show all ..." checkbox (`true` = every row).
    ShowAll(bool),
    /// A group row's name: show or hide its categories.
    ToggleGroup(CategoryGroupId),
}

/// Details part state. It is kept apart from the snapshot, so a sync keeps
/// the chosen view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailsState {
    /// Whether rows are categories or tracked accounts.
    pub view: DetailsView,
    /// Whether the tables list only active rows or all of them.
    pub scope: RowScope,
    /// Category groups whose categories are listed under them.
    pub open_groups: Vec<CategoryGroupId>,
}

impl DetailsState {
    /// The category view with active rows.
    pub fn new() -> Self {
        Self {
            view: DetailsView::default(),
            scope: RowScope::default(),
            open_groups: Vec::new(),
        }
    }

    /// Applies an action.
    pub fn apply(&mut self, action: DetailsAction) {
        match action {
            DetailsAction::View(view) => self.view = view,
            DetailsAction::ShowAll(all) => {
                self.scope = if all { RowScope::All } else { RowScope::Active };
            }
            DetailsAction::ToggleGroup(group) => toggle_group(&mut self.open_groups, group),
        }
    }

    /// The figures from `data` for `month` and the chosen view.
    pub fn details(&self, data: &Snapshot, today: NaiveDate, month: Month) -> Details {
        data.details(month, today, self.view)
    }

    /// The toggle's buttons in order, as `(label, view, pressed)`.
    pub fn view_buttons(&self) -> [(&'static str, DetailsView, bool); 2] {
        DetailsView::ALL.map(|view| (view.label(), view, view == self.view))
    }
}

impl Default for DetailsState {
    fn default() -> Self {
        Self::new()
    }
}

impl DetailsState {
    /// The checkbox's label for the chosen view.
    pub fn scope_label(&self) -> &'static str {
        RowScope::toggle_label(self.view)
    }

    /// Whether the checkbox is ticked (every row listed).
    pub fn show_all(&self) -> bool {
        self.scope == RowScope::All
    }

    /// The rows of `section` to list under the chosen scope, with category
    /// groups (open ones followed by their categories).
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
}

/// Inline custom properties of a shaded year-grid cell: the section's shade
/// colour for the light and dark themes (`Flow::shade_color`, never red) as
/// `r, g, b`, and an opacity that is deeper for larger amounts relative to
/// the section's largest month; none for zero. `td.shaded` in `style.css`
/// turns them into the background for the current theme.
pub fn shade_style(section: &Section, amount: Money) -> Option<String> {
    if !amount.is_positive() {
        return None;
    }
    let rgb = |color: u32| {
        let [_, r, g, b] = color.to_be_bytes();
        format!("{r}, {g}, {b}")
    };
    let alpha = 0.12 + 0.68 * section.intensity(amount);
    Some(format!(
        "--shade-light: {}; --shade-dark: {}; --shade-alpha: {alpha:.2}",
        rgb(section.flow.shade_color()),
        rgb(section.flow.shade_color_dark()),
    ))
}

/// Which budget figures a tooltip explains.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetPeriod {
    /// The Budget and Left cells (the selected month).
    Month,
    /// The YTD Budget and YTD Left cells.
    YearToDate,
}

/// The tooltip text of a budget cell pair for the selected `month`; `None`
/// when the row has no budget for that period (the cells are blank).
pub fn budget_tip(
    budget: Option<&LineBudget>,
    period: BudgetPeriod,
    month: Month,
) -> Option<String> {
    let budget = budget?;
    match period {
        BudgetPeriod::Month => budget.explain_month(month),
        BudgetPeriod::YearToDate => budget.explain_year_to_date(month),
    }
}

/// Half the widest a tooltip may be (CSS px, `.cell-tip`'s `max-width` / 2).
pub const TIP_HALF_WIDTH: f64 = 160.0;

/// Room a tooltip above a cell needs; closer to the screen's top it opens below.
const TIP_HEIGHT: f64 = 70.0;

/// A cell's box in viewport pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    /// Left edge.
    pub left: f64,
    /// Top edge.
    pub top: f64,
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
}

impl Rect {
    /// A box from its edge and size.
    pub const fn new(left: f64, top: f64, width: f64, height: f64) -> Self {
        Self {
            left,
            top,
            width,
            height,
        }
    }
}

/// Where a tooltip goes, in viewport pixels (`position: fixed`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TipPlace {
    /// Horizontal centre of the tooltip, kept `TIP_HALF_WIDTH` inside the screen.
    pub left: f64,
    /// The cell's top edge (tooltip above it) or bottom edge (below it).
    pub top: f64,
    /// Whether the tooltip hangs below the cell instead of above it.
    pub below: bool,
}

/// Places a tooltip centred on `cell`, above it unless that would leave the
/// screen, and inside a viewport `viewport_width` wide.
pub fn tip_place(cell: Rect, viewport_width: f64) -> TipPlace {
    let centre = cell.left + cell.width / 2.0;
    let max = (viewport_width - TIP_HALF_WIDTH).max(TIP_HALF_WIDTH);
    let below = cell.top < TIP_HEIGHT;
    TipPlace {
        left: centre.clamp(TIP_HALF_WIDTH, max),
        top: if below {
            cell.top + cell.height
        } else {
            cell.top
        },
        below,
    }
}

#[cfg(test)]
#[path = "tests/details.rs"]
mod tests;
