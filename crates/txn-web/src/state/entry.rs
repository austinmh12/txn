//! State of the transaction form (Entry page, and editing on the
//! Transactions page).

use chrono::NaiveDate;
use txn_core::{Bill, CategoryId, EntryForm, Transaction, TransactionId, messages, parse_date};

use super::api::ApiRequest;
use super::error::UiError;
use super::format::parse_id;

/// A change to one field of the transaction form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryAction {
    /// New `<input type="date">` value.
    Date(String),
    /// New description; may auto-fill from a matching bill.
    Memo(String),
    /// New amount text.
    Amount(String),
    /// The amount field lost focus: round to two decimals.
    RoundAmount,
    /// New category `<select>` value (empty for "Other").
    Category(String),
    /// New From account text.
    From(String),
    /// New To account text.
    To(String),
}

/// The transaction form and whether it creates or edits a transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryState {
    /// Field values.
    pub form: EntryForm,
    /// The transaction being edited, or `None` for a new one.
    pub editing: Option<TransactionId>,
}

impl EntryState {
    /// An empty form for a new transaction dated `date`.
    pub fn new(date: NaiveDate) -> Self {
        Self {
            form: EntryForm::new(date),
            editing: None,
        }
    }

    /// A form pre-filled to edit `txn`.
    pub fn editing(txn: &Transaction) -> Self {
        Self {
            form: EntryForm::from_transaction(txn),
            editing: Some(txn.id),
        }
    }

    /// Panel heading.
    pub const fn title(&self) -> &'static str {
        if self.editing.is_some() {
            "Edit Transaction"
        } else {
            "New Transaction"
        }
    }

    /// Applies a field change. `bills` are matched against a new memo.
    pub fn apply(&mut self, action: EntryAction, bills: &[Bill]) {
        let form = &mut self.form;
        match action {
            EntryAction::Date(value) => {
                if let Some(date) = parse_date(&value) {
                    form.date = date;
                }
            }
            EntryAction::Memo(memo) => {
                form.set_memo(memo, bills);
            }
            EntryAction::Amount(amount) => form.amount = amount,
            EntryAction::RoundAmount => form.round_amount(),
            EntryAction::Category(value) => form.category_id = parse_id(&value).map(CategoryId),
            EntryAction::From(name) => form.from_account = name,
            EntryAction::To(name) => form.to_account = name,
        }
    }

    /// The POST (new) or PUT (edit) request saving the form. A form without a
    /// category is saved under `fallback_category` ("Other").
    ///
    /// # Errors
    ///
    /// [`UiError::Form`] if the form is invalid, [`UiError::Api`] if the
    /// request cannot be encoded.
    pub fn save_request(&self, fallback_category: CategoryId) -> Result<ApiRequest, UiError> {
        let draft = self.form.to_draft(fallback_category)?;
        let request = match self.editing {
            Some(id) => ApiRequest::update_transaction(id, &draft),
            None => ApiRequest::create_transaction(&draft),
        }?;
        Ok(request)
    }

    /// Status message after `txn` was saved from this form.
    pub fn saved_message(&self, txn: &Transaction) -> String {
        if self.editing.is_some() {
            messages::transaction_updated(txn)
        } else {
            messages::transaction_created(txn)
        }
    }

    /// Resets after a successful save: fields cleared, date kept, edit mode left.
    pub fn saved(&mut self) {
        self.form.clear();
        self.editing = None;
    }
}

#[cfg(test)]
#[path = "tests/entry.rs"]
mod tests;
