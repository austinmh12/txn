//! State of the Categories page: the add box and an in-place rename.

use chrono::NaiveDate;
use txn_core::{Category, CategoryId, Snapshot, messages};

use super::api::ApiRequest;
use super::budgets::BudgetDialog;
use super::error::UiError;
use super::rename::Rename;

/// The add-category text and the category being renamed, if any.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CategoryEditor {
    /// Text of the "new category" input.
    pub new_name: String,
    /// Category being renamed, if any.
    pub renaming: Option<Rename<CategoryId>>,
    /// Open Budget dialog, if any.
    pub budgeting: Option<BudgetDialog>,
}

impl CategoryEditor {
    /// Whether the Add button should be enabled.
    pub fn can_create(&self) -> bool {
        !self.new_name.trim().is_empty()
    }

    /// Request creating a category named [`Self::new_name`] (trimmed).
    ///
    /// # Errors
    ///
    /// [`UiError::Api`] if the request cannot be encoded.
    pub fn create_request(&self) -> Result<ApiRequest, UiError> {
        Ok(ApiRequest::create_category(self.new_name.trim())?)
    }

    /// Starts renaming `category`. The protected "Other" category is ignored.
    pub fn start_rename(&mut self, category: &Category) {
        if !category.is_protected {
            self.renaming = Some(Rename::new(category.id, &category.name));
        }
    }

    /// Updates the pending name of the category being renamed.
    pub fn set_rename_text(&mut self, text: String) {
        if let Some(rename) = &mut self.renaming {
            rename.text = text;
        }
    }

    /// Request applying the pending rename; `None` when not renaming.
    pub fn rename_request(&self) -> Option<Result<ApiRequest, UiError>> {
        self.renaming.as_ref().map(|rename| {
            ApiRequest::rename_category(rename.id, rename.trimmed_text()).map_err(UiError::from)
        })
    }

    /// Opens the Budget dialog of `category` ("Start" has none).
    pub fn start_budget(&mut self, category: &Category, data: &Snapshot, today: NaiveDate) {
        self.budgeting = BudgetDialog::open(category, data, today);
    }

    /// Closes the Budget dialog.
    pub fn close_budget(&mut self) {
        self.budgeting = None;
    }

    /// Abandons the rename.
    pub fn cancel_rename(&mut self) {
        self.renaming = None;
    }
}

/// Confirmation question before deleting `category`, saying how many
/// transactions and repeats in `data` will move to "Other".
pub fn delete_prompt(data: &Snapshot, category: &Category) -> String {
    messages::confirm_delete_category(category, data.category_usage(category.id))
}

#[cfg(test)]
#[path = "tests/categories.rs"]
mod tests;
