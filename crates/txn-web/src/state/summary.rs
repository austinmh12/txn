//! State of the Summary page (balances, chart, budgets and the Details part
//! below them): the one month shown, which accounts are charted and the
//! Details toggle and scope.

use chrono::NaiveDate;
use txn_core::chart::{ChartFull, ChartSelection};
use txn_core::{AccountId, Month, Snapshot};

use super::details::{DetailsAction, DetailsState};
use super::month::MonthAction;

/// Something the user did on the Summary page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SummaryAction {
    /// The month picker (for the whole page).
    Month(MonthAction),
    /// The Details part's toggle or Show all checkbox.
    Details(DetailsAction),
    /// An account's chart toggle.
    ToggleChart(AccountId),
    /// The "Largest accounts" button.
    ResetChart,
}

/// Summary page state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryState {
    /// The month shown.
    pub month: Month,
    /// Accounts plotted on the chart.
    pub chart: ChartSelection,
    /// The Details part's Category | Account view and row scope.
    pub details: DetailsState,
}

impl SummaryState {
    /// Shows the month containing `today`, charting the largest accounts.
    pub fn new(today: NaiveDate) -> Self {
        Self {
            month: Month::containing(today),
            chart: ChartSelection::default(),
            details: DetailsState::new(),
        }
    }

    /// Applies an action.
    ///
    /// # Errors
    ///
    /// [`ChartFull`] when charting another account would exceed the limit.
    pub fn apply(&mut self, action: SummaryAction, data: &Snapshot) -> Result<(), ChartFull> {
        match action {
            SummaryAction::Month(action) => {
                self.month = action.apply(self.month);
                Ok(())
            }
            SummaryAction::Details(action) => {
                self.details.apply(action);
                Ok(())
            }
            SummaryAction::ToggleChart(id) => {
                self.chart.toggle(id, &data.month_summary(self.month))
            }
            SummaryAction::ResetChart => {
                self.chart.reset();
                Ok(())
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/summary.rs"]
mod tests;
