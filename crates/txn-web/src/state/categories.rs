//! State of the Categories page: the add box, an in-place rename, the
//! Budget dialog and the category groups (Group… dialog, group rename).

use chrono::NaiveDate;
use txn_core::groups::GroupForm;
use txn_core::{Category, CategoryGroup, CategoryGroupId, CategoryId, Snapshot, messages};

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
    /// Open Group… dialog of a category, if any.
    pub grouping: Option<GroupDialog>,
    /// Group being renamed, if any.
    pub renaming_group: Option<Rename<CategoryGroupId>>,
}

/// The Group… dialog of one category: the group's name (blank = none).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupDialog {
    /// Name of the category, for the title and the status.
    pub category: String,
    /// The group name as typed.
    pub form: GroupForm,
}

impl GroupDialog {
    /// The dialog's heading.
    pub fn title(&self) -> String {
        messages::group_title(&self.category)
    }

    /// The Save request (`PUT /api/categories/{id}/group`).
    ///
    /// # Errors
    ///
    /// [`UiError::Api`] if the request cannot be encoded.
    pub fn request(&self) -> Result<ApiRequest, UiError> {
        Ok(ApiRequest::set_category_group(
            self.form.category,
            &self.form.to_change(),
        )?)
    }

    /// The status after Save, from the group the server answered.
    pub fn saved_message(&self, group: Option<&CategoryGroup>) -> String {
        messages::category_grouped(&self.category, group.map(|g| g.name.as_str()))
    }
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

    /// Opens the Group… dialog of `category` (the built-ins too).
    pub fn start_group(&mut self, category: &Category, data: &Snapshot) {
        self.grouping = Some(GroupDialog {
            category: category.name.clone(),
            form: GroupForm::new(category.id, &data.category_groups),
        });
    }

    /// Types in the Group… dialog.
    pub fn set_group_text(&mut self, text: String) {
        if let Some(dialog) = &mut self.grouping {
            dialog.form.name = text;
        }
    }

    /// Closes the Group… dialog.
    pub fn close_group(&mut self) {
        self.grouping = None;
    }

    /// Opens the Budget dialog of `group`.
    pub fn start_group_budget(&mut self, group: &CategoryGroup, data: &Snapshot, today: NaiveDate) {
        self.budgeting = Some(BudgetDialog::open_group(group, data, today));
    }

    /// Starts renaming `group`.
    pub fn start_group_rename(&mut self, group: &CategoryGroup) {
        self.renaming_group = Some(Rename::new(group.id, &group.name));
    }

    /// Updates the pending name of the group being renamed.
    pub fn set_group_rename_text(&mut self, text: String) {
        if let Some(rename) = &mut self.renaming_group {
            rename.text = text;
        }
    }

    /// Request applying the pending group rename; `None` when not renaming.
    pub fn group_rename_request(&self) -> Option<Result<ApiRequest, UiError>> {
        self.renaming_group.as_ref().map(|rename| {
            ApiRequest::rename_category_group(rename.id, rename.trimmed_text())
                .map_err(UiError::from)
        })
    }

    /// Abandons the group rename.
    pub fn cancel_group_rename(&mut self) {
        self.renaming_group = None;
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

/// Confirmation question before deleting `group`: its categories stay,
/// and its budget (if any) goes.
pub fn group_delete_prompt(data: &Snapshot, group: &CategoryGroup) -> String {
    let has_budget = data.group_budgets.iter().any(|b| b.group == group.id);
    messages::confirm_delete_group(group, has_budget)
}

#[cfg(test)]
#[path = "tests/categories.rs"]
mod tests;
