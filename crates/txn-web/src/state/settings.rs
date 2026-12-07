//! Wording of the Settings page's "Delete all data" action.

use txn_core::model::{OTHER_CATEGORY, START_CATEGORY};

/// Confirmation question before deleting all data.
pub fn reset_prompt() -> String {
    format!(
        "Permanently delete all transactions, bills, categories and accounts? \
         The built-in \"{OTHER_CATEGORY}\" and \"{START_CATEGORY}\" categories are kept. \
         This cannot be undone."
    )
}

#[cfg(test)]
#[path = "tests/settings.rs"]
mod tests;
