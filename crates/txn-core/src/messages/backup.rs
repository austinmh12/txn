//! Messages for backing up, restoring, exporting and resetting data.

use super::{categories, list_and, plural};

use chrono::NaiveDate;

use crate::api::DataReset;
use crate::backup::BackupCounts;
use crate::dates::format_date;
use crate::model::{OTHER_CATEGORY, START_CATEGORY};
use crate::schedule::ScheduleError;
use crate::snapshot::Snapshot;
use crate::summary::Month;

/// Status after deleting all data (Settings → Delete all data): `"Deleted
/// all data: 12 transactions, 3 accounts and 2 categories"`.
#[must_use]
pub fn data_reset(reset: &DataReset) -> String {
    let count = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
    format!(
        "Deleted all data: {}, {} and {}",
        plural(count(reset.transactions), "transaction"),
        plural(count(reset.accounts), "account"),
        categories(count(reset.categories)),
    )
}

// ---- backup and restore ---------------------------------------------------

/// Settings button that saves a backup file.
pub const BACK_UP_BUTTON: &str = "Back up…";

/// Settings button that restores a backup file.
pub const RESTORE_BUTTON: &str = "Restore…";

/// Title and confirm button of the restore dialog.
pub const RESTORE: &str = "Restore";

/// Action in the Delete all data dialog that backs up before deleting.
pub const BACK_UP_FIRST: &str = "Back up first";

/// Label of the password field in the restore and Delete all data dialogs.
pub const PASSWORD_LABEL: &str = "Password";

/// Error in the restore or Delete all data dialog when the password is
/// wrong (the server answered [`BAD_LOGIN`]; the user stays signed in).
pub const WRONG_PASSWORD: &str = "Wrong password";

/// Error when a backup file isn't one (another JSON file, or no `format`).
pub const NOT_A_BACKUP: &str = "This file isn't a backup made by this app";

/// `"1,234 transactions, 3 repeats, 12 accounts and 20 categories"`, with
/// `", 20 categories and 6 budgets"` at the end when there are budgets.
pub(super) fn backup_contents(counts: &BackupCounts) -> String {
    list_and(&[
        plural(counts.transactions, "transaction"),
        plural(counts.repeats, "repeat"),
        plural(counts.accounts, "account"),
        categories(counts.categories),
        if counts.budgets > 0 {
            plural(counts.budgets, "budget")
        } else {
            String::new()
        },
        if counts.groups > 0 {
            plural(counts.groups, "group")
        } else {
            String::new()
        },
    ])
}

/// Status after backing up: `Backed up 1,234 transactions, 3 repeats, 12
/// accounts and 20 categories to "txn-backup-2026-12-14.json"`.
#[must_use]
pub fn backed_up(counts: &BackupCounts, file_name: &str) -> String {
    format!("Backed up {} to \"{file_name}\"", backup_contents(counts))
}

/// The restore confirmation: what the backup made on `created_on` holds
/// and what the user has now (`current`, e.g.
/// [`BackupCounts::of_snapshot`](crate::backup::BackupCounts::of_snapshot)),
/// all of which is deleted.
#[must_use]
pub fn confirm_restore(
    created_on: NaiveDate,
    backup: &BackupCounts,
    current: &BackupCounts,
) -> String {
    format!(
        "Replace all your data with the backup from {}? It has {}. Everything you have now \
         ({}) will be deleted, and your settings replaced.",
        format_date(created_on),
        backup_contents(backup),
        backup_contents(current),
    )
}

/// Status after restoring: `Restored the backup from 12/14/2026: 1,234
/// transactions, 3 repeats, 12 accounts and 20 categories`.
#[must_use]
pub fn restored(created_on: NaiveDate, counts: &BackupCounts) -> String {
    format!(
        "Restored the backup from {}: {}",
        format_date(created_on),
        backup_contents(counts)
    )
}

/// The Delete all data confirmation, with what will go, asking for the
/// password. The built-in categories are kept, so they aren't counted.
#[must_use]
pub fn confirm_delete_all_data(data: &Snapshot) -> String {
    let user_categories = data.categories.iter().filter(|c| !c.is_protected).count();
    let what = list_and(&[
        plural(data.transactions.len(), "transaction"),
        plural(data.repeats.len(), "repeat"),
        plural(data.accounts.len(), "account"),
        categories(user_categories),
        if data.budgets.is_empty() && data.group_budgets.is_empty() {
            String::new()
        } else {
            plural(data.budgets.len() + data.group_budgets.len(), "budget")
        },
        if data.category_groups.is_empty() {
            String::new()
        } else {
            plural(data.category_groups.len(), "group")
        },
    ]);
    format!(
        "Permanently delete all data? This removes {what}, and cannot be undone. \
         The built-in \"{OTHER_CATEGORY}\" and \"{START_CATEGORY}\" categories are kept. \
         Enter your password to confirm."
    )
}

/// Error for a backup from a newer app: `This backup was made by a newer
/// version of the app (backup version 2). Update the app to restore it.`
#[must_use]
pub fn backup_too_new(version: u32) -> String {
    format!(
        "This backup was made by a newer version of the app (backup version {version}). \
         Update the app to restore it."
    )
}

/// Error for a file that isn't valid backup JSON; `detail` is serde's
/// message with its line and column.
#[must_use]
pub fn backup_unreadable(detail: &str) -> String {
    format!("Could not read the backup: {detail}")
}

/// Error for a blank name: `Account 3 in the backup has no name`.
#[must_use]
pub fn backup_blank_name(item: &str, index: usize) -> String {
    format!("{item} {index} in the backup has no name")
}

/// Error for a name listed twice (ignoring case): `The backup lists the
/// account "Checking" more than once`.
#[must_use]
pub fn backup_duplicate_name(kind: &str, name: &str) -> String {
    format!("The backup lists the {kind} \"{name}\" more than once")
}

/// Error for a reference to a name that isn't listed: `Transaction 12
/// refers to account "Chekcing", which isn't in the backup`.
#[must_use]
pub fn backup_missing_name(item: &str, index: usize, kind: &str, name: &str) -> String {
    format!("{item} {index} refers to {kind} \"{name}\", which isn't in the backup")
}

/// Error for a transaction whose repeat isn't listed: `Transaction 12
/// refers to repeat 7, which isn't in the backup`.
#[must_use]
pub fn backup_missing_repeat(index: usize, id: u64) -> String {
    format!("Transaction {index} refers to repeat {id}, which isn't in the backup")
}

/// Error for two repeats with the same id: `The backup lists repeat 3 more
/// than once`.
#[must_use]
pub fn backup_duplicate_repeat(id: u64) -> String {
    format!("The backup lists repeat {id} more than once")
}

/// Error for an amount of zero or less: `Transaction 12 in the backup has
/// an amount of zero or less`.
#[must_use]
pub fn backup_bad_amount(item: &str, index: usize) -> String {
    format!("{item} {index} in the backup has an amount of zero or less")
}

/// Error for the same From and To account: `Transaction 12 in the backup
/// moves money from an account to itself`.
#[must_use]
pub fn backup_same_account(item: &str, index: usize) -> String {
    format!("{item} {index} in the backup moves money from an account to itself")
}

/// Error for a repeat whose schedule can't be used: `Repeat 2 in the
/// backup: the end date … is before …`.
#[must_use]
pub fn backup_bad_schedule(index: usize, error: &ScheduleError) -> String {
    format!("Repeat {index} in the backup: {error}")
}

/// Error for a budget of the "Start" category: `Budget 2 in the backup is
/// for "Start", which can't have a budget`.
#[must_use]
pub fn backup_start_budget(index: usize) -> String {
    format!("Budget {index} in the backup is for \"{START_CATEGORY}\", which can't have a budget")
}

/// Error for a budget whose month doesn't start on the 1st: `Budget 2 in
/// the backup doesn't start on the 1st of a month`.
#[must_use]
pub fn backup_budget_month(index: usize) -> String {
    format!("Budget {index} in the backup doesn't start on the 1st of a month")
}

/// Error for a budget below zero: `Budget 2 in the backup has a negative
/// amount`.
#[must_use]
pub fn backup_negative_budget(index: usize) -> String {
    format!("Budget {index} in the backup has a negative amount")
}

/// Error for two budgets of a category from the same month: `The backup
/// lists the budget for "Groceries" from June 2026 more than once`.
#[must_use]
pub fn backup_duplicate_budget(category: &str, month: Month) -> String {
    format!("The backup lists the budget for \"{category}\" from {month} more than once")
}

/// Error for a category listed in two groups of a backup.
#[must_use]
pub fn backup_grouped_twice(category: &str) -> String {
    format!("The backup puts the category \"{category}\" in more than one group")
}

/// Error for a group budget not on the 1st of a month or below zero.
#[must_use]
pub fn backup_bad_group_budget(index: usize) -> String {
    format!("Group budget {index} in the backup must start on the 1st and not be negative")
}

/// Error for two budgets of a group from the same month.
#[must_use]
pub fn backup_duplicate_group_budget(group: &str, month: Month) -> String {
    format!("The backup lists the budget for group \"{group}\" from {month} more than once")
}

/// Status after exporting transactions: `Exported 42 transactions to
/// "transactions.csv"`.
#[must_use]
pub fn transactions_exported(count: usize, file_name: &str) -> String {
    format!(
        "Exported {} to \"{file_name}\"",
        plural(count, "transaction")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{account, category, date, repeat, transaction};

    #[test]
    fn transactions_exported_counts_and_names_the_file() {
        assert_eq!(
            transactions_exported(1, "t.csv"),
            "Exported 1 transaction to \"t.csv\""
        );
    }

    use crate::backup::BackupCounts;

    fn counts() -> BackupCounts {
        BackupCounts {
            transactions: 1_234,
            repeats: 3,
            accounts: 12,
            categories: 20,
            reconciliations: 4,
            budgets: 0,
            groups: 0,
        }
    }

    #[test]
    fn backed_up_lists_counts_and_file() {
        assert_eq!(
            backed_up(&counts(), "txn-backup-2026-12-14.json"),
            "Backed up 1,234 transactions, 3 repeats, 12 accounts and 20 categories to \
             \"txn-backup-2026-12-14.json\""
        );
    }

    #[test]
    fn backed_up_uses_singulars() {
        let one = BackupCounts {
            transactions: 1,
            repeats: 1,
            accounts: 1,
            categories: 1,
            reconciliations: 1,
            budgets: 0,
            groups: 0,
        };
        assert_eq!(
            backed_up(&one, "b.json"),
            "Backed up 1 transaction, 1 repeat, 1 account and 1 category to \"b.json\""
        );
    }

    #[test]
    fn confirm_restore_compares_backup_with_current_data() {
        let current = BackupCounts {
            transactions: 5,
            repeats: 0,
            accounts: 2,
            categories: 3,
            reconciliations: 0,
            budgets: 0,
            groups: 0,
        };
        assert_eq!(
            confirm_restore(date(2026, 12, 14), &counts(), &current),
            "Replace all your data with the backup from 12/14/2026? It has 1,234 \
             transactions, 3 repeats, 12 accounts and 20 categories. Everything you have \
             now (5 transactions, 0 repeats, 2 accounts and 3 categories) will be deleted, \
             and your settings replaced."
        );
    }

    #[test]
    fn restored_names_date_and_counts() {
        assert_eq!(
            restored(date(2026, 12, 14), &counts()),
            "Restored the backup from 12/14/2026: 1,234 transactions, 3 repeats, \
             12 accounts and 20 categories"
        );
    }

    #[test]
    fn confirm_delete_all_data_counts_what_goes_and_asks_for_the_password() {
        let checking = account(1, "Checking");
        let shop = account(2, "Shop");
        let data = Snapshot {
            categories: vec![
                category(1, OTHER_CATEGORY),
                category(2, START_CATEGORY),
                category(3, "Food"),
            ],
            accounts: vec![checking.clone(), shop.clone()],
            transactions: vec![
                transaction(1, date(2026, 1, 1), "a", 100, &checking, &shop),
                transaction(2, date(2026, 1, 2), "b", 100, &checking, &shop),
            ],
            repeats: vec![repeat(1, "Rent", 100, date(2026, 1, 1))],
            reconciliations: Vec::new(),
            budgets: Vec::new(),
            category_groups: Vec::new(),
            group_budgets: Vec::new(),
            import_profiles: Vec::new(),
            low_balance_limits: Vec::new(),
            dismissed_suggestions: Vec::new(),
            data_version: 0,
        };
        assert_eq!(
            confirm_delete_all_data(&data),
            "Permanently delete all data? This removes 2 transactions, 1 repeat, \
             2 accounts and 1 category, and cannot be undone. The built-in \"Other\" and \
             \"Start\" categories are kept. Enter your password to confirm."
        );
    }

    #[test]
    fn not_a_backup_names_the_app() {
        assert_eq!(NOT_A_BACKUP, "This file isn't a backup made by this app");
    }

    #[test]
    fn newer_backup_asks_to_update() {
        assert_eq!(
            backup_too_new(2),
            "This backup was made by a newer version of the app (backup version 2). \
             Update the app to restore it."
        );
    }

    #[test]
    fn unreadable_backup_includes_the_detail() {
        assert_eq!(
            backup_unreadable("expected `,` at line 3 column 5"),
            "Could not read the backup: expected `,` at line 3 column 5"
        );
    }

    #[test]
    fn missing_reference_names_row_and_name() {
        assert_eq!(
            backup_missing_name("Transaction", 12, "account", "Chekcing"),
            "Transaction 12 refers to account \"Chekcing\", which isn't in the backup"
        );
    }

    #[test]
    fn missing_repeat_names_row_and_id() {
        assert_eq!(
            backup_missing_repeat(12, 7),
            "Transaction 12 refers to repeat 7, which isn't in the backup"
        );
    }

    #[test]
    fn duplicate_name_names_kind_and_name() {
        assert_eq!(
            backup_duplicate_name("account", "Checking"),
            "The backup lists the account \"Checking\" more than once"
        );
    }

    #[test]
    fn data_reset_counts_everything_removed() {
        let reset = DataReset {
            transactions: 12,
            accounts: 3,
            categories: 2,
        };
        assert_eq!(
            data_reset(&reset),
            "Deleted all data: 12 transactions, 3 accounts and 2 categories"
        );
    }

    #[test]
    fn data_reset_uses_singular_category() {
        let reset = DataReset {
            categories: 1,
            ..DataReset::default()
        };
        assert_eq!(
            data_reset(&reset),
            "Deleted all data: 0 transactions, 0 accounts and 1 category"
        );
    }
}
