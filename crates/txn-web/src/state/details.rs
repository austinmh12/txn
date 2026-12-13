//! State of the Details page (month, Category | Account view and row scope)
//! and the inline style of its shaded year cells.

use chrono::NaiveDate;
use txn_core::details::{Details, DetailsView, Line, RowScope, Section};
use txn_core::{Money, Month, Snapshot};

use super::month::MonthAction;

/// Something the user did on the Details page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetailsAction {
    /// The month picker.
    Month(MonthAction),
    /// A button of the Category | Account toggle.
    View(DetailsView),
    /// The "Show all ..." checkbox (`true` = every row).
    ShowAll(bool),
}

/// Details page state. It is kept apart from the snapshot, so a sync keeps
/// the chosen month and view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetailsState {
    /// The month shown.
    pub month: Month,
    /// Whether rows are categories or tracked accounts.
    pub view: DetailsView,
    /// Whether the tables list only active rows or all of them.
    pub scope: RowScope,
}

impl DetailsState {
    /// Shows the month containing `today` in the category view.
    pub fn new(today: NaiveDate) -> Self {
        Self {
            month: Month::containing(today),
            view: DetailsView::default(),
            scope: RowScope::default(),
        }
    }

    /// Applies an action.
    pub fn apply(&mut self, action: DetailsAction) {
        match action {
            DetailsAction::Month(action) => self.month = action.apply(self.month),
            DetailsAction::View(view) => self.view = view,
            DetailsAction::ShowAll(all) => {
                self.scope = if all { RowScope::All } else { RowScope::Active };
            }
        }
    }

    /// The page's figures from `data` for the chosen month and view.
    pub fn details(self, data: &Snapshot, today: NaiveDate) -> Details {
        data.details(self.month, today, self.view)
    }

    /// The toggle's buttons in order, as `(label, view, pressed)`.
    pub fn view_buttons(self) -> [(&'static str, DetailsView, bool); 2] {
        DetailsView::ALL.map(|view| (view.label(), view, view == self.view))
    }
}

impl DetailsState {
    /// The checkbox's label for the chosen view.
    pub fn scope_label(self) -> &'static str {
        RowScope::toggle_label(self.view)
    }

    /// Whether the checkbox is ticked (every row listed).
    pub fn show_all(self) -> bool {
        self.scope == RowScope::All
    }

    /// The rows of `section` to list under the chosen scope.
    pub fn rows(self, details: &Details, section: &Section, data: &Snapshot) -> Vec<Line> {
        details.rows(section, self.scope, &data.categories, &data.accounts)
    }
}

/// Background of a year-grid cell: the section's colour, deeper for larger
/// amounts relative to the section's largest month; none for zero.
pub fn shade_style(section: &Section, amount: Money) -> Option<String> {
    if !amount.is_positive() {
        return None;
    }
    let [_, r, g, b] = section.flow.color().to_be_bytes();
    let alpha = 0.12 + 0.68 * section.intensity(amount);
    Some(format!("background: rgba({r}, {g}, {b}, {alpha:.2})"))
}

#[cfg(test)]
#[path = "tests/details.rs"]
mod tests;
