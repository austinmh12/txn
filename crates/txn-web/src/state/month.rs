//! The month picker shared by the Summary and Details pages.

use chrono::NaiveDate;
use txn_core::Month;

/// Something the user did to a month picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MonthAction {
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

impl MonthAction {
    /// The month shown after this action, starting from `month`. An
    /// unreadable picked value (e.g. a cleared input) keeps `month`.
    pub fn apply(self, month: Month) -> Month {
        match self {
            Self::Previous => month.previous(),
            Self::Next => month.next(),
            Self::ThisMonth(today) => Month::containing(today),
            Self::Pick(value) => Month::parse(&value).unwrap_or(month),
        }
    }
}

#[cfg(test)]
#[path = "tests/month.rs"]
mod tests;
