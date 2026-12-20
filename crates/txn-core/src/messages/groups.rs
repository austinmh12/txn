//! Messages and labels for category groups (see [`groups`](crate::groups)).

use super::budget_saved_for;
use crate::api::BudgetChange;
use crate::model::CategoryGroup;

/// `"1 category"`, `"3 categories"`.
fn categories(count: usize) -> String {
    if count == 1 {
        "1 category".to_owned()
    } else {
        format!("{count} categories")
    }
}

/// Heading of the Categories page's Group column.
pub const GROUP_COLUMN: &str = "Group";

/// Categories page action on a category: opens the Group dialog.
pub const GROUP_BUTTON: &str = "Group…";

/// Label of the Group dialog's name field.
pub const GROUP_LABEL: &str = "Group";

/// Hint under the Group dialog's name field.
pub const GROUP_HINT: &str = "A new name makes a new group; blank = no group";

/// Categories page action on a group row: opens the rename prompt.
pub const RENAME_GROUP_BUTTON: &str = "Rename group…";

/// Categories page action on a group row: deletes the group (after a
/// confirmation).
pub const DELETE_GROUP_BUTTON: &str = "Delete group";

/// Marker before an open group's name in the Summary tables (members shown).
pub const OPEN_GROUP_MARK: &str = "▾";

/// Marker before a closed group's name in the Summary tables (members hidden).
pub const CLOSED_GROUP_MARK: &str = "▸";

/// What goes before a group member's name, so it reads as under its group.
/// Non-breaking spaces, so HTML keeps them.
pub const MEMBER_INDENT: &str = "\u{a0}\u{a0}\u{a0}";

/// Tooltip / help for a Summary group row: clicking (or Enter) shows or
/// hides its categories.
pub const GROUP_TOGGLE_HINT: &str = "Show or hide the group's categories";

/// Title of the Group dialog: `Group for "Groceries"`.
#[must_use]
pub fn group_title(category: &str) -> String {
    format!("Group for \"{category}\"")
}

/// A Summary group row's first cell: `▾ Food` when open, `▸ Food` closed.
#[must_use]
pub fn group_line_label(name: &str, open: bool) -> String {
    let mark = if open {
        OPEN_GROUP_MARK
    } else {
        CLOSED_GROUP_MARK
    };
    format!("{mark} {name}")
}

/// A group member's first cell (Summary and Categories page): the name
/// after [`MEMBER_INDENT`].
#[must_use]
pub fn member_label(name: &str) -> String {
    format!("{MEMBER_INDENT}{name}")
}

/// A Categories page group row: `Food (2 categories)`.
#[must_use]
pub fn group_row_label(group: &CategoryGroup) -> String {
    format!("{} ({})", group.name, categories(group.categories.len()))
}

/// The name of a group's bar in the Summary Budgets panel: `Food (group)`.
#[must_use]
pub fn group_bar_name(name: &str) -> String {
    format!("{name} (group)")
}

/// Title of a group's Budget dialog: `Budget for group "Food"`.
#[must_use]
pub fn group_budget_title(group: &str) -> String {
    format!("Budget for group \"{group}\"")
}

/// Status after a group budget change: like
/// [`budget_saved`](super::budget_saved) with `group "Food"`.
#[must_use]
pub fn group_budget_saved(group: &str, change: &BudgetChange) -> String {
    budget_saved_for(&format!("group \"{group}\""), change)
}

/// Status after the Group dialog saved: `"Groceries" is now in group
/// "Food"`, or `"Groceries" is in no group now`.
#[must_use]
pub fn category_grouped(category: &str, group: Option<&str>) -> String {
    match group {
        Some(group) => format!("\"{category}\" is now in group \"{group}\""),
        None => format!("\"{category}\" is in no group now"),
    }
}

/// Status after renaming a group.
#[must_use]
pub fn group_renamed(old_name: &str, new_name: &str) -> String {
    format!("Renamed group \"{old_name}\" to \"{new_name}\"")
}

/// Confirmation before deleting a group: its categories stay, ungrouped,
/// and its budget goes.
#[must_use]
pub fn confirm_delete_group(group: &CategoryGroup, has_budget: bool) -> String {
    let question = format!("Delete group \"{}\"?", group.name);
    let members = match group.categories.len() {
        0 => "It has no categories.".to_owned(),
        n => format!("Its {} will stay, in no group.", categories(n)),
    };
    if has_budget {
        format!("{question} {members} Its budget will be deleted.")
    } else {
        format!("{question} {members}")
    }
}

/// Status after deleting a group.
#[must_use]
pub fn group_deleted(name: &str) -> String {
    format!("Deleted group \"{name}\"")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{category, date, group};
    use crate::money::Money;

    #[test]
    fn group_line_label_marks_open_and_closed() {
        assert_eq!(
            (
                group_line_label("Food", true),
                group_line_label("Food", false)
            ),
            ("▾ Food".to_owned(), "▸ Food".to_owned())
        );
    }

    #[test]
    fn group_row_label_counts_members() {
        let food = group(1, "Food", &[&category(2, "Groceries")]);
        assert_eq!(group_row_label(&food), "Food (1 category)");
    }

    #[test]
    fn group_budget_saved_names_the_group() {
        let change = BudgetChange {
            from_month: date(2026, 6, 1),
            amount: Some(Money::from_cents(50_000)),
        };
        assert_eq!(
            group_budget_saved("Food", &change),
            "Budget for group \"Food\" set to $500.00 from June 2026"
        );
    }

    #[test]
    fn category_grouped_says_where_it_went() {
        assert_eq!(
            (
                category_grouped("Groceries", Some("Food")),
                category_grouped("Groceries", None)
            ),
            (
                "\"Groceries\" is now in group \"Food\"".to_owned(),
                "\"Groceries\" is in no group now".to_owned()
            )
        );
    }

    #[test]
    fn confirm_delete_group_says_the_categories_stay() {
        let food = group(
            1,
            "Food",
            &[&category(2, "Groceries"), &category(3, "Dining")],
        );
        assert_eq!(
            confirm_delete_group(&food, true),
            "Delete group \"Food\"? Its 2 categories will stay, in no group. Its budget will be deleted."
        );
    }

    #[test]
    fn confirm_delete_group_without_members() {
        let empty = group(1, "Food", &[]);
        assert_eq!(
            confirm_delete_group(&empty, false),
            "Delete group \"Food\"? It has no categories."
        );
    }
}
