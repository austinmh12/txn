//! State of the Details page (month and Category | Account view) and the
//! inline styles of its share bars and shaded year cells.

use chrono::NaiveDate;
use txn_core::details::{Details, DetailsView, Section};
use txn_core::{Money, Month, Snapshot};

use super::format::rgb_hex;
use super::month::MonthAction;

/// Something the user did on the Details page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetailsAction {
    /// The month picker.
    Month(MonthAction),
    /// A button of the Category | Account toggle.
    View(DetailsView),
}

/// Details page state. It is kept apart from the snapshot, so a sync keeps
/// the chosen month and view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetailsState {
    /// The month shown.
    pub month: Month,
    /// Whether rows are categories or tracked accounts.
    pub view: DetailsView,
}

impl DetailsState {
    /// Shows the month containing `today` in the category view.
    pub fn new(today: NaiveDate) -> Self {
        Self {
            month: Month::containing(today),
            view: DetailsView::default(),
        }
    }

    /// Applies an action.
    pub fn apply(&mut self, action: DetailsAction) {
        match action {
            DetailsAction::Month(action) => self.month = action.apply(self.month),
            DetailsAction::View(view) => self.view = view,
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

/// Style of a share bar `share` (0.0 to 1.0) of its cell wide, in the
/// section's colour.
pub fn bar_style(section: &Section, share: f64) -> String {
    format!(
        "width: {:.1}%; background: {}",
        share.clamp(0.0, 1.0) * 100.0,
        rgb_hex(section.flow.color())
    )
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
