//! The Categories page's Budget dialog and the figures drawn from budgets
//! (Details cells, Summary bars).

use chrono::NaiveDate;
use txn_core::api::BudgetChange;
use txn_core::budgets::{self, BudgetForm, BudgetFormError, BudgetProgress, BudgetTarget};
use txn_core::{Category, CategoryGroup, Snapshot, messages};

use super::api::{ApiError, ApiRequest};
use super::month::MonthAction;

/// Why Save or Remove could not produce a request.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BudgetDialogError {
    /// The Amount text is not acceptable.
    #[error(transparent)]
    Form(#[from] BudgetFormError),
    /// The request could not be built.
    #[error(transparent)]
    Api(#[from] ApiError),
}

/// A request to send and the status to show when it succeeds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetCall {
    /// `PUT /api/categories/{id}/budget` (or the group's).
    pub request: ApiRequest,
    /// Status line after success.
    pub message: String,
}

/// One line of the dialog's history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryRow {
    /// `$600.00 from Jun 2026`.
    pub label: String,
    /// What its Remove button sends.
    pub removal: BudgetChange,
}

/// The open Budget dialog of one category or group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetDialog {
    /// Amount and From month.
    pub form: BudgetForm,
    /// Name of the category or group, for the title and the status.
    pub name: String,
    /// Why the last Save was refused.
    pub error: Option<String>,
}

impl BudgetDialog {
    /// Opens the dialog for `category`; `None` for one that can't have a
    /// budget ("Start").
    pub fn open(category: &Category, data: &Snapshot, today: NaiveDate) -> Option<Self> {
        budgets::can_budget(category).then(|| Self {
            form: BudgetForm::new(category.id, &data.budgets, today),
            name: category.name.clone(),
            error: None,
        })
    }

    /// Opens the dialog for `group`.
    pub fn open_group(group: &CategoryGroup, data: &Snapshot, today: NaiveDate) -> Self {
        Self {
            form: BudgetForm::for_group(group.id, &data.group_budgets, today),
            name: group.name.clone(),
            error: None,
        }
    }

    /// The dialog's heading.
    pub fn title(&self) -> String {
        match self.form.target {
            BudgetTarget::Category(_) => messages::budget_title(&self.name),
            BudgetTarget::Group(_) => messages::group_budget_title(&self.name),
        }
    }

    /// Types in the Amount field.
    pub fn set_amount(&mut self, text: String) {
        self.form.amount = text;
        self.error = None;
    }

    /// Uses the From month picker.
    pub fn pick_month(&mut self, action: MonthAction) {
        self.form.month = action.apply(self.form.month);
        self.error = None;
    }

    /// Save: the request for the form's amount and month.
    ///
    /// # Errors
    ///
    /// [`BudgetDialogError`] for a bad amount or an unencodable request.
    pub fn save(&self) -> Result<BudgetCall, BudgetDialogError> {
        self.call(self.form.to_change()?)
    }

    /// Records a refused Save so the dialog can show it.
    pub fn refuse(&mut self, error: &BudgetDialogError) {
        self.error = Some(error.to_string());
    }

    /// The category's entries, oldest first, each with its Remove.
    pub fn history(&self, data: &Snapshot) -> Vec<HistoryRow> {
        self.form
            .history(data.budget_book())
            .into_iter()
            .map(|line| HistoryRow {
                label: line.text,
                removal: line.removal,
            })
            .collect()
    }

    /// The request for `change` (a Save or a history Remove).
    ///
    /// # Errors
    ///
    /// [`BudgetDialogError::Api`] if the request cannot be encoded.
    pub fn call(&self, change: BudgetChange) -> Result<BudgetCall, BudgetDialogError> {
        Ok(match self.form.target {
            BudgetTarget::Category(id) => BudgetCall {
                request: ApiRequest::set_budget(id, &change)?,
                message: messages::budget_saved(&self.name, &change),
            },
            BudgetTarget::Group(id) => BudgetCall {
                request: ApiRequest::set_group_budget(id, &change)?,
                message: messages::group_budget_saved(&self.name, &change),
            },
        })
    }
}

/// CSS width of a bar filled to `progress`, e.g. `width: 37.5%`.
pub fn bar_style(progress: &BudgetProgress) -> String {
    format!("width: {:.1}%", progress.fill().clamp(0.0, 1.0) * 100.0)
}

#[cfg(test)]
#[path = "tests/budgets.rs"]
mod tests;
