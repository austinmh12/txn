//! State of the Lookahead page: the typed "Days" text, the number of days
//! the table uses, and why the text was refused (if it was).

use chrono::NaiveDate;
use txn_core::Snapshot;
use txn_core::lookahead::{DEFAULT_DAYS, DaysError, Lookahead, parse_days};

/// Lookahead page state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookaheadState {
    /// What is in the "Days" input, exactly as typed.
    pub text: String,
    /// Days ahead the table shows: the last valid input.
    pub days: u32,
    /// Why the current input was refused, if it was.
    pub error: Option<DaysError>,
}

impl Default for LookaheadState {
    fn default() -> Self {
        Self {
            text: DEFAULT_DAYS.to_string(),
            days: DEFAULT_DAYS,
            error: None,
        }
    }
}

impl LookaheadState {
    /// Records new input text. Valid text is applied straight away; invalid
    /// text keeps the previous days and records the error.
    pub fn set_text(&mut self, text: String) {
        match parse_days(&text) {
            Ok(days) => {
                self.days = days;
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
        self.text = text;
    }

    /// The message for the refused input, shown beside it.
    pub fn error_text(&self) -> Option<String> {
        self.error.map(|error| error.to_string())
    }

    /// The table of tracked accounts' balances from `today` through
    /// `today` plus [`LookaheadState::days`].
    pub fn table(&self, data: &Snapshot, today: NaiveDate) -> Lookahead {
        Lookahead::build(&data.accounts, &data.transactions, today, self.days)
    }
}

#[cfg(test)]
#[path = "tests/lookahead.rs"]
mod tests;
