//! State of the Accounts page's Reconcile dialog: step 1 (account, date,
//! balance) and step 2 (ticking transactions), over core's `reconcile`.

use chrono::NaiveDate;
use txn_core::{Reconcile, ReconcileForm, Snapshot, TransactionId, messages};

use super::api::{ApiError, ApiRequest};

/// A user action in the dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReconcileAction {
    /// New account text.
    Account(String),
    /// New statement date text.
    Date(String),
    /// New statement balance text.
    Balance(String),
    /// Continue to step 2.
    Continue,
    /// Back to step 1.
    Back,
    /// Tick or untick one transaction.
    Toggle(TransactionId),
    /// Tick every transaction.
    TickAll,
    /// Untick every transaction.
    UntickAll,
}

/// Which step the dialog shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Step 1: the statement's details.
    Setup,
    /// Step 2: ticking transactions.
    Ticking(Reconcile),
}

/// The dialog: the step 1 form (kept when going back) and the current step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconcileDialog {
    /// Step 1 text fields.
    pub form: ReconcileForm,
    /// Why Continue failed, shown under the fields.
    pub error: Option<String>,
    /// The current step.
    pub step: Step,
}

impl ReconcileDialog {
    /// A blank dialog dated `today`.
    pub fn open(today: NaiveDate) -> Self {
        Self {
            form: ReconcileForm::new(today),
            error: None,
            step: Step::Setup,
        }
    }

    /// Applies an action; `Continue` reads `snapshot`.
    pub fn apply(&mut self, action: ReconcileAction, snapshot: &Snapshot) {
        match (action, &mut self.step) {
            (ReconcileAction::Account(text), Step::Setup) => self.form.account = text,
            (ReconcileAction::Date(text), Step::Setup) => self.form.statement_date = text,
            (ReconcileAction::Balance(text), Step::Setup) => self.form.statement_balance = text,
            (ReconcileAction::Continue, Step::Setup) => match self.form.start(snapshot) {
                Ok(reconcile) => {
                    self.error = None;
                    self.step = Step::Ticking(reconcile);
                }
                Err(error) => self.error = Some(error.to_string()),
            },
            (ReconcileAction::Back, Step::Ticking(_)) => self.step = Step::Setup,
            (ReconcileAction::Toggle(id), Step::Ticking(reconcile)) => reconcile.toggle(id),
            (ReconcileAction::TickAll, Step::Ticking(reconcile)) => reconcile.tick_all(),
            (ReconcileAction::UntickAll, Step::Ticking(reconcile)) => reconcile.untick_all(),
            _ => {}
        }
    }

    /// Reloads step 2's list after a sync.
    pub fn refresh(&mut self, snapshot: &Snapshot) {
        if let Step::Ticking(reconcile) = &mut self.step {
            reconcile.refresh(snapshot);
        }
    }

    /// The last-reconciled line under the account input.
    pub fn last_reconciled(&self, snapshot: &Snapshot) -> Option<String> {
        self.form.last_reconciled(snapshot)
    }

    /// The Reconcile request, only on step 2 with a zero difference.
    ///
    /// # Errors
    ///
    /// [`ApiError`] if the body cannot be encoded.
    pub fn finish_request(&self) -> Option<Result<ApiRequest, ApiError>> {
        let Step::Ticking(reconcile) = &self.step else {
            return None;
        };
        reconcile
            .can_finish()
            .then(|| ApiRequest::reconcile(reconcile.account().id, &reconcile.to_request()))
    }

    /// The status line after the server cleared `cleared` transactions.
    pub fn finished(&self, cleared: usize) -> Option<String> {
        match &self.step {
            Step::Ticking(reconcile) => Some(reconcile.finished(cleared)),
            Step::Setup => None,
        }
    }

    /// Dialog heading.
    pub const fn title() -> &'static str {
        messages::RECONCILE_TITLE
    }
}

#[cfg(test)]
#[path = "tests/reconcile.rs"]
mod tests;
