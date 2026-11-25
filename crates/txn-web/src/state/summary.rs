//! State of the Summary page: which month is shown and which accounts are
//! charted.

use chrono::NaiveDate;
use txn_core::chart::{ChartFull, ChartSelection};
use txn_core::{AccountId, Month, Snapshot};

/// Something the user did on the Summary page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SummaryAction {
    /// The ◀ button.
    Previous,
    /// The ▶ button.
    Next,
    /// The "This month" button; carries today's date.
    ThisMonth(NaiveDate),
    /// A value from the `<input type="month">` (`YYYY-MM`; browsers without
    /// a month picker let the user type `M/YYYY` too).
    Pick(String),
    /// An account's chart checkbox.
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
}

impl SummaryState {
    /// Shows the month containing `today`, charting the largest accounts.
    pub fn new(today: NaiveDate) -> Self {
        Self {
            month: Month::containing(today),
            chart: ChartSelection::default(),
        }
    }

    /// Applies an action. An unreadable picked value (e.g. a cleared input)
    /// keeps the current month.
    ///
    /// # Errors
    ///
    /// [`ChartFull`] when charting another account would exceed the limit.
    pub fn apply(&mut self, action: SummaryAction, data: &Snapshot) -> Result<(), ChartFull> {
        self.month = match action {
            SummaryAction::Previous => self.month.previous(),
            SummaryAction::Next => self.month.next(),
            SummaryAction::ThisMonth(today) => Month::containing(today),
            SummaryAction::Pick(value) => Month::parse(&value).unwrap_or(self.month),
            SummaryAction::ToggleChart(id) => {
                return self.chart.toggle(id, &data.month_summary(self.month));
            }
            SummaryAction::ResetChart => {
                self.chart.reset();
                return Ok(());
            }
        };
        Ok(())
    }
}

#[cfg(test)]
#[path = "tests/summary.rs"]
mod tests;
