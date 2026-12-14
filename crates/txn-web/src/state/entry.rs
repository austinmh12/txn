//! State of the transaction form (Entry page, and editing on the
//! Transactions page).

use chrono::NaiveDate;
use txn_core::schedule::Interval;
use txn_core::{
    BalanceCheck, Bill, EntryForm, EntrySave, Transaction, TransactionId, messages, parse_date,
};

use super::api::ApiRequest;
use super::error::UiError;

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
    /// New category text; blank saves as "Other" and an unknown name
    /// creates the category on save.
    Category(String),
    /// New From account text.
    From(String),
    /// New To account text.
    To(String),
    /// New Repeat `<select>` value: blank (never), "Day", "Week", "Month" or "Year".
    Repeat(String),
    /// New repeat period text.
    Every(String),
    /// New repeat end `<input type="date">` value; blank for the end of the year.
    Until(String),
    /// The "Cleared on <From>" checkbox.
    FromCleared(bool),
    /// The "Cleared on <To>" checkbox.
    ToCleared(bool),
}

/// What saving a new entry sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntrySubmit {
    /// One transaction: answered with the saved `Transaction`.
    One(ApiRequest),
    /// A repeat: answered with `RepeatSaved`, whose status message is
    /// `messages::repeat_created`.
    Repeat(ApiRequest),
}

/// A change to the Entry page's balance check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckAction {
    /// New account text.
    Account(String),
    /// New amount text.
    Amount(String),
    /// The amount lost focus: round to two decimals.
    RoundAmount,
}

/// Applies a balance check change.
pub fn apply_check(check: &mut BalanceCheck, action: CheckAction) {
    match action {
        CheckAction::Account(name) => check.account = name,
        CheckAction::Amount(amount) => check.amount = amount,
        CheckAction::RoundAmount => check.round_amount(),
    }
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
            EntryAction::Category(name) => form.category = name,
            EntryAction::From(name) => form.from_account = name,
            EntryAction::To(name) => form.to_account = name,
            EntryAction::Repeat(value) => form.repeat = Interval::from_label(&value),
            EntryAction::Every(text) => form.repeat_every = text,
            EntryAction::Until(value) => form.repeat_until = value,
            EntryAction::FromCleared(cleared) => form.from_cleared = cleared,
            EntryAction::ToCleared(cleared) => form.to_cleared = cleared,
        }
    }

    /// The request saving a new entry: one transaction, or a repeat.
    ///
    /// # Errors
    ///
    /// [`UiError::Form`] if the form or its repeat options are invalid,
    /// [`UiError::Api`] if the request cannot be encoded.
    pub fn submit_request(&self) -> Result<EntrySubmit, UiError> {
        match self.form.to_save()? {
            EntrySave::One(draft) => Ok(EntrySubmit::One(ApiRequest::create_transaction(&draft)?)),
            EntrySave::Repeat(draft) => Ok(EntrySubmit::Repeat(ApiRequest::create_repeat(&draft)?)),
        }
    }

    /// The POST (new) or PUT (edit) request saving the form. The server
    /// saves a blank category as "Other" and creates unknown ones.
    ///
    /// # Errors
    ///
    /// [`UiError::Form`] if the form is invalid, [`UiError::Api`] if the
    /// request cannot be encoded.
    pub fn save_request(&self) -> Result<ApiRequest, UiError> {
        let draft = self.form.to_draft()?;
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

    /// The Clear button: back to the blank form the page opens with, dated
    /// `today`, repeat off and edit mode left.
    pub fn clear(&mut self, today: NaiveDate) {
        *self = Self::new(today);
    }
}

#[cfg(test)]
#[path = "tests/entry.rs"]
mod tests;
