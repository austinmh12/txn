//! State of the Summary page: which month is shown.

use chrono::NaiveDate;
use txn_core::Month;

/// Something the user did to the month picker.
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
}

/// Summary page state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SummaryState {
    /// The month shown.
    pub month: Month,
}

impl SummaryState {
    /// Shows the month containing `today`.
    pub fn new(today: NaiveDate) -> Self {
        Self {
            month: Month::containing(today),
        }
    }

    /// Applies a picker action. An unreadable picked value (e.g. a cleared
    /// input) keeps the current month.
    pub fn apply(&mut self, action: SummaryAction) {
        self.month = match action {
            SummaryAction::Previous => self.month.previous(),
            SummaryAction::Next => self.month.next(),
            SummaryAction::ThisMonth(today) => Month::containing(today),
            SummaryAction::Pick(value) => Month::parse(&value).unwrap_or(self.month),
        };
    }
}

#[cfg(test)]
#[path = "tests/summary.rs"]
mod tests;
