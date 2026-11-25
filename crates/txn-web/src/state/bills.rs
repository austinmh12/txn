//! State of the Bills page's New/Edit form.

use txn_core::{Bill, BillForm, BillId, CategoryId, messages};

use super::api::ApiRequest;
use super::error::UiError;
use super::format::parse_id;

/// A change to one field of the bill form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BillAction {
    /// New memo text.
    Memo(String),
    /// New amount text.
    Amount(String),
    /// The amount field lost focus: round to two decimals.
    RoundAmount,
    /// New category `<select>` value (empty for "Other").
    Category(String),
    /// New From account text (may be blank).
    From(String),
    /// New To account text (may be blank).
    To(String),
}

/// The bill form and whether it creates or edits a bill.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BillEditor {
    /// Field values.
    pub form: BillForm,
    /// The bill being edited, or `None` for a new one.
    pub editing: Option<BillId>,
}

impl BillEditor {
    /// A form pre-filled to edit `bill`.
    pub fn edit(bill: &Bill) -> Self {
        Self {
            form: BillForm::from_bill(bill),
            editing: Some(bill.id),
        }
    }

    /// Panel heading.
    pub const fn title(&self) -> &'static str {
        if self.editing.is_some() {
            "Edit Bill"
        } else {
            "New Bill"
        }
    }

    /// Applies a field change.
    pub fn apply(&mut self, action: BillAction) {
        let form = &mut self.form;
        match action {
            BillAction::Memo(memo) => form.memo = memo,
            BillAction::Amount(amount) => form.amount = amount,
            BillAction::RoundAmount => form.round_amount(),
            BillAction::Category(value) => form.category_id = parse_id(&value).map(CategoryId),
            BillAction::From(name) => form.from_account = name,
            BillAction::To(name) => form.to_account = name,
        }
    }

    /// The POST (new) or PUT (edit) request saving the form.
    ///
    /// # Errors
    ///
    /// [`UiError::Form`] if the form is invalid, [`UiError::Api`] if the
    /// request cannot be encoded.
    pub fn save_request(&self, fallback_category: CategoryId) -> Result<ApiRequest, UiError> {
        let draft = self.form.to_draft(fallback_category)?;
        let request = match self.editing {
            Some(id) => ApiRequest::update_bill(id, &draft),
            None => ApiRequest::create_bill(&draft),
        }?;
        Ok(request)
    }

    /// Status message after `bill` was saved from this form.
    pub fn saved_message(&self, bill: &Bill) -> String {
        if self.editing.is_some() {
            messages::bill_updated(bill)
        } else {
            messages::bill_created(bill)
        }
    }
}

#[cfg(test)]
#[path = "tests/bills.rs"]
mod tests;
