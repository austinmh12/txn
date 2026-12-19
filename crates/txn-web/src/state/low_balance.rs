//! Low-balance limits: the Accounts page's Low balance… dialog and the
//! warnings shown on Lookahead and Summary (all wording from core).

use chrono::NaiveDate;
use txn_core::lookahead::{Lookahead, LowBalanceForm, LowBalanceFormError};
use txn_core::{Account, Snapshot, messages};

use super::api::{ApiError, ApiRequest};

/// Why Save could not produce a request.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LowBalanceDialogError {
    /// The limit text is not an amount.
    #[error(transparent)]
    Form(#[from] LowBalanceFormError),
    /// The request could not be built.
    #[error(transparent)]
    Api(#[from] ApiError),
}

/// A request to send and the status to show when it succeeds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LowBalanceCall {
    /// `PUT /api/accounts/{id}/low-balance`.
    pub request: ApiRequest,
    /// Status line after success.
    pub message: String,
}

/// The open Low balance… dialog of one account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LowBalanceDialog {
    /// The typed limit.
    pub form: LowBalanceForm,
    /// Name of the account, for the title and the status.
    pub name: String,
    /// Whether the account is tracked (untracked ones never warn).
    pub tracked: bool,
    /// Why the last Save was refused.
    pub error: Option<String>,
}

impl LowBalanceDialog {
    /// Opens the dialog for `account`, prefilled with its current limit.
    pub fn open(account: &Account, data: &Snapshot) -> Self {
        Self {
            form: LowBalanceForm::new(account.id, &data.low_balance_limits),
            name: account.name.clone(),
            tracked: account.tracked,
            error: None,
        }
    }

    /// The dialog's heading.
    pub fn title(&self) -> String {
        messages::low_balance_title(&self.name)
    }

    /// The note for an untracked account.
    pub fn note(&self) -> Option<&'static str> {
        (!self.tracked).then_some(messages::LOW_BALANCE_UNTRACKED)
    }

    /// Types in the limit box.
    pub fn set_limit(&mut self, text: String) {
        self.form.limit = text;
        self.error = None;
    }

    /// Save: the request for the typed limit (blank removes it).
    ///
    /// # Errors
    ///
    /// [`LowBalanceDialogError`] for a bad amount or an unencodable request.
    pub fn save(&self) -> Result<LowBalanceCall, LowBalanceDialogError> {
        let change = self.form.to_change()?;
        Ok(LowBalanceCall {
            request: ApiRequest::set_low_balance_limit(self.form.account, &change)?,
            message: messages::low_balance_saved(&self.name, change.limit),
        })
    }

    /// Records a refused Save so the dialog can show it.
    pub fn refuse(&mut self, error: &LowBalanceDialogError) {
        self.error = Some(error.to_string());
    }
}

/// Summary's warning lines for the Lookahead window of `days`.
pub fn warning_lines(data: &Snapshot, today: NaiveDate, days: u32) -> Vec<String> {
    data.low_balance_warnings(today, days)
        .iter()
        .map(|w| w.text(today))
        .collect()
}

/// Lookahead's warning lines for its own table.
pub fn table_warning_lines(table: &Lookahead, data: &Snapshot, today: NaiveDate) -> Vec<String> {
    table
        .warnings(&data.low_balance_limits)
        .iter()
        .map(|w| w.text(today))
        .collect()
}

/// `"low"` for a Lookahead cell below its account's limit.
pub fn cell_class(
    table: &Lookahead,
    row: usize,
    column: usize,
    data: &Snapshot,
) -> Option<&'static str> {
    table
        .is_low(row, column, &data.low_balance_limits)
        .then_some("low")
}

#[cfg(test)]
#[path = "tests/low_balance.rs"]
mod tests;
