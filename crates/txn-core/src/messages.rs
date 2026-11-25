//! User-facing status lines and confirmation prompts, worded identically in
//! every interface.

use crate::dates::format_date;
use crate::model::{Account, Bill, Category, OTHER_CATEGORY, Transaction};
use crate::snapshot::CategoryUsage;

/// `"1 transaction"`, `"3 transactions"`.
#[must_use]
pub fn plural(count: usize, noun: &str) -> String {
    let suffix = if count == 1 { "" } else { "s" };
    format!("{count} {noun}{suffix}")
}

/// Short description: `"Spotify" ($21.99)`, or `"Checking → Grid" ($5.00)`
/// when the memo is blank.
#[must_use]
pub fn describe_transaction(txn: &Transaction) -> String {
    let memo = txn.memo.trim();
    if memo.is_empty() {
        format!("\"{} → {}\" ({})", txn.from.name, txn.to.name, txn.amount)
    } else {
        format!("\"{memo}\" ({})", txn.amount)
    }
}

/// Status after an import: `"Imported 42 transactions"`, plus
/// `", skipped 3 duplicates"` when rows matched existing transactions.
#[must_use]
pub fn import_finished(imported: usize, duplicates: usize) -> String {
    let imported = format!("Imported {}", plural(imported, "transaction"));
    if duplicates == 0 {
        imported
    } else {
        format!("{imported}, skipped {}", plural(duplicates, "duplicate"))
    }
}

/// Status after creating a transaction.
#[must_use]
pub fn transaction_created(txn: &Transaction) -> String {
    format!("Saved transaction {}", describe_transaction(txn))
}

/// Status after editing a transaction.
#[must_use]
pub fn transaction_updated(txn: &Transaction) -> String {
    format!("Updated transaction {}", describe_transaction(txn))
}

/// Status after deleting a transaction.
#[must_use]
pub fn transaction_deleted(txn: &Transaction) -> String {
    format!("Deleted transaction {}", describe_transaction(txn))
}

/// Confirmation before deleting a transaction.
#[must_use]
pub fn confirm_delete_transaction(txn: &Transaction) -> String {
    format!(
        "Delete transaction {} on {}?",
        describe_transaction(txn),
        format_date(txn.date)
    )
}

/// Status after creating a bill.
#[must_use]
pub fn bill_created(bill: &Bill) -> String {
    format!("Saved bill \"{}\"", bill.memo)
}

/// Status after editing a bill.
#[must_use]
pub fn bill_updated(bill: &Bill) -> String {
    format!("Updated bill \"{}\"", bill.memo)
}

/// Status after deleting a bill.
#[must_use]
pub fn bill_deleted(bill: &Bill) -> String {
    format!("Deleted bill \"{}\"", bill.memo)
}

/// Confirmation before deleting a bill.
#[must_use]
pub fn confirm_delete_bill(bill: &Bill) -> String {
    format!("Delete bill \"{}\"?", bill.memo)
}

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
    let parts: Vec<String> = [(usage.transactions, "transaction"), (usage.bills, "bill")]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, noun)| plural(count, noun))
        .collect();
    if parts.is_empty() {
        format!("{question} Nothing uses it.")
    } else {
        format!(
            "{question} {} will move to \"{OTHER_CATEGORY}\".",
            parts.join(" and ")
        )
    }
}

/// Status after renaming an account.
#[must_use]
pub fn account_renamed(old_name: &str, account: &Account) -> String {
    format!("Renamed account \"{old_name}\" to \"{}\"", account.name)
}

/// Status after marking an account tracked or untracked.
#[must_use]
pub fn account_tracking_changed(account: &Account) -> String {
    if account.tracked {
        format!("\"{}\" is now counted in totals", account.name)
    } else {
        format!("\"{}\" is no longer counted in totals", account.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{account, category, date, transaction};

    #[test]
    fn import_finished_counts_transactions() {
        assert_eq!(import_finished(1, 0), "Imported 1 transaction");
    }

    #[test]
    fn import_finished_mentions_skipped_duplicates() {
        assert_eq!(
            import_finished(42, 3),
            "Imported 42 transactions, skipped 3 duplicates"
        );
    }

    fn txn(memo: &str) -> Transaction {
        transaction(
            1,
            date(2026, 11, 27),
            memo,
            2199,
            &account(1, "Checking"),
            &account(2, "Spotify"),
        )
    }

    #[test]
    fn plural_singular() {
        assert_eq!(plural(1, "transaction"), "1 transaction");
    }

    #[test]
    fn plural_many() {
        assert_eq!(plural(3, "bill"), "3 bills");
    }

    #[test]
    fn plural_zero() {
        assert_eq!(plural(0, "bill"), "0 bills");
    }

    #[test]
    fn describe_uses_memo_and_amount() {
        assert_eq!(
            describe_transaction(&txn("Spotify")),
            "\"Spotify\" ($21.99)"
        );
    }

    #[test]
    fn describe_falls_back_to_accounts_for_blank_memo() {
        assert_eq!(
            describe_transaction(&txn(" ")),
            "\"Checking → Spotify\" ($21.99)"
        );
    }

    #[test]
    fn transaction_created_message() {
        assert_eq!(
            transaction_created(&txn("Spotify")),
            "Saved transaction \"Spotify\" ($21.99)"
        );
    }

    #[test]
    fn confirm_delete_transaction_includes_date() {
        assert_eq!(
            confirm_delete_transaction(&txn("Spotify")),
            "Delete transaction \"Spotify\" ($21.99) on 11/27/2026?"
        );
    }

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
            transactions: 1,
            bills: 2,
        };
        assert_eq!(
            confirm_delete_category(&category(2, "Gas"), usage),
            "Delete category \"Gas\"? 1 transaction and 2 bills will move to \"Other\"."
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
    fn account_untracked_message() {
        let mut wegmans = account(4, "Wegmans");
        wegmans.tracked = false;
        assert_eq!(
            account_tracking_changed(&wegmans),
            "\"Wegmans\" is no longer counted in totals"
        );
    }

    #[test]
    fn account_tracked_message() {
        assert_eq!(
            account_tracking_changed(&account(4, "Wegmans")),
            "\"Wegmans\" is now counted in totals"
        );
    }

    #[test]
    fn other_category_constant_is_used_in_messages() {
        assert!(
            category_deleted(&category(2, "Gas"), 1).ends_with(&format!("\"{OTHER_CATEGORY}\""))
        );
    }
}
