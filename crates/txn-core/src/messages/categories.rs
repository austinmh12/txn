//! Messages for categories.

use super::plural;

use crate::model::{Category, OTHER_CATEGORY};
use crate::snapshot::CategoryUsage;

/// Status after adding a category.
#[must_use]
pub fn category_created(category: &Category) -> String {
    format!("Added category \"{}\"", category.name)
}

/// Status after renaming a category.
#[must_use]
pub fn category_renamed(old_name: &str, category: &Category) -> String {
    format!("Renamed category \"{old_name}\" to \"{}\"", category.name)
}

/// Status after deleting a category whose `moved` transactions went to "Other".
#[must_use]
pub fn category_deleted(category: &Category, moved: u64) -> String {
    let deleted = format!("Deleted category \"{}\"", category.name);
    if moved == 0 {
        return deleted;
    }
    let moved = usize::try_from(moved).unwrap_or(usize::MAX);
    format!(
        "{deleted}; {} moved to \"{OTHER_CATEGORY}\"",
        plural(moved, "transaction")
    )
}

/// Confirmation before deleting a category, saying what moves to "Other".
#[must_use]
pub fn confirm_delete_category(category: &Category, usage: CategoryUsage) -> String {
    let question = format!("Delete category \"{}\"?", category.name);
    let parts: Vec<String> = [
        (usage.transactions, "transaction"),
        (usage.repeats, "repeat"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, noun)| plural(count, noun))
    .collect();
    match parts.split_last() {
        None => format!("{question} Nothing uses it."),
        Some((last, [])) => format!("{question} {last} will move to \"{OTHER_CATEGORY}\"."),
        Some((last, rest)) => format!(
            "{question} {} and {last} will move to \"{OTHER_CATEGORY}\".",
            rest.join(", ")
        ),
    }
}

// ---- end reconcile --------------------------------------------------------

/// Error when trying to rename or delete a built-in category.
pub const PROTECTED_CATEGORY: &str =
    "the \"Other\" and \"Start\" categories cannot be changed or deleted";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::category;

    #[test]
    fn category_deleted_reports_moved_count() {
        assert_eq!(
            category_deleted(&category(2, "Gas"), 3),
            "Deleted category \"Gas\"; 3 transactions moved to \"Other\""
        );
    }

    #[test]
    fn category_deleted_without_moves() {
        assert_eq!(
            category_deleted(&category(2, "Gas"), 0),
            "Deleted category \"Gas\""
        );
    }

    #[test]
    fn confirm_delete_category_lists_what_moves() {
        let usage = CategoryUsage {
            transactions: 2,
            repeats: 0,
        };
        assert_eq!(
            confirm_delete_category(&category(2, "Gas"), usage),
            "Delete category \"Gas\"? 2 transactions will move to \"Other\"."
        );
    }

    #[test]
    fn confirm_delete_unused_category() {
        assert_eq!(
            confirm_delete_category(&category(2, "Gas"), CategoryUsage::default()),
            "Delete category \"Gas\"? Nothing uses it."
        );
    }

    #[test]
    fn other_category_constant_is_used_in_messages() {
        assert!(
            category_deleted(&category(2, "Gas"), 1).ends_with(&format!("\"{OTHER_CATEGORY}\""))
        );
    }
}
