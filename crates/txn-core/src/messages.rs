//! User-facing status lines and confirmation prompts, worded identically in
//! every interface.

use crate::api::DataReset;
use crate::dates::format_date;
use crate::model::{Account, Bill, Category, OTHER_CATEGORY, Transaction, TransactionDraft};
use crate::snapshot::CategoryUsage;

/// `"1 transaction"`, `"3 transactions"`.
#[must_use]
pub fn plural(count: usize, noun: &str) -> String {
    let suffix = if count == 1 { "" } else { "s" };
    format!("{count} {noun}{suffix}")
}

/// Status line after the user saves the number of pie slices, e.g.
/// "Pie charts show the top 5 categories or accounts" (n = 1: "Pie charts show the top
/// category or account").
#[must_use]
pub fn pie_slices_set(n: u32) -> String {
    if n == 1 {
        "Pie charts show the top category or account".to_owned()
    } else {
        format!("Pie charts show the top {n} categories or accounts")
    }
}

/// `text` with its first letter in upper case, for showing an error
/// message on its own.
#[must_use]
pub fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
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

/// Status after saving a repeating transaction as `drafts` (in date
/// order): `Saved 4 transactions "Spotify" ($21.99) from 12/10/2026 to
/// 12/31/2026`.
#[must_use]
pub fn transactions_created(drafts: &[TransactionDraft]) -> String {
    let (Some(first), Some(last)) = (drafts.first(), drafts.last()) else {
        return "Saved no transactions".to_owned();
    };
    let memo = first.memo.trim();
    let what = if memo.is_empty() {
        format!("\"{} → {}\"", first.from_account, first.to_account)
    } else {
        format!("\"{memo}\"")
    };
    format!(
        "Saved {} {what} ({}) from {} to {}",
        plural(drafts.len(), "transaction"),
        first.amount,
        format_date(first.date),
        format_date(last.date)
    )
}

/// Status after editing a transaction.
#[must_use]
pub fn transaction_updated(txn: &Transaction) -> String {
    format!("Updated transaction {}", describe_transaction(txn))
}

/// Status after editing a transaction and copying the edit to `matching`
/// others: `Updated transaction "Nat Grid" ($200.82) and 3 matching
/// transactions`.
#[must_use]
pub fn transactions_updated(txn: &Transaction, matching: u64) -> String {
    let updated = transaction_updated(txn);
    if matching == 0 {
        return updated;
    }
    let count = usize::try_from(matching).unwrap_or(usize::MAX);
    format!("{updated} and {}", plural(count, "matching transaction"))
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

/// Status after deleting all data (Settings → Delete all data): `"Deleted
/// all data: 12 transactions, 1 bill, 3 accounts and 2 categories"`.
#[must_use]
pub fn data_reset(reset: &DataReset) -> String {
    let count = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
    // `plural` would give "categorys".
    let categories = match reset.categories {
        1 => "1 category".to_owned(),
        n => format!("{n} categories"),
    };
    format!(
        "Deleted all data: {}, {}, {} and {categories}",
        plural(count(reset.transactions), "transaction"),
        plural(count(reset.bills), "bill"),
        plural(count(reset.accounts), "account"),
    )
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

/// Error when trying to rename or delete a built-in category.
pub const PROTECTED_CATEGORY: &str =
    "the \"Other\" and \"Start\" categories cannot be changed or deleted";

/// Error when Change password is submitted without the current password.
pub const MISSING_CURRENT_PASSWORD: &str = "Enter your current password";

/// Shown on the sign-in page while connecting.
pub const SIGNING_IN: &str = "Signing in…";

/// Status after signing out (Settings → Sign out).
pub const SIGNED_OUT: &str = "Signed out";

/// Error when the web API is used without signing in (or after the server
/// restarted and forgot the session).
pub const NOT_SIGNED_IN: &str = "Not signed in. Sign in again.";

/// Status after signing in: `"Signed in as alice"`.
#[must_use]
pub fn signed_in(username: &str) -> String {
    format!("Signed in as {username}")
}

/// Error for a wrong username or password (sign-in, or the current password
/// when changing it).
pub const BAD_LOGIN: &str = "Wrong username or password";

/// Status after changing the password in Settings.
pub const PASSWORD_CHANGED: &str = "Password changed";

/// Status after the Settings page's changes are saved on the server.
pub const SETTINGS_SAVED: &str = "Settings saved";

/// Error when nothing answers at the server address, e.g.
/// `"Could not reach the server at https://budget.example.com"`.
#[must_use]
pub fn server_unreachable(server: &str) -> String {
    format!("Could not reach the server at {server}")
}

/// Shown (by the server at startup, and to the admin) when the database is
/// missing migrations this build needs.
#[must_use]
pub const fn schema_out_of_date() -> &'static str {
    "The database schema is out of date. Ask the admin to run `txn-admin migrate` \
     with the database owner's credentials, then start the server again."
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{account, category, date, transaction};

    #[test]
    fn pie_slices_set_names_the_count() {
        assert_eq!(
            pie_slices_set(5),
            "Pie charts show the top 5 categories or accounts"
        );
    }

    #[test]
    fn pie_slices_set_uses_the_singular_for_one() {
        assert_eq!(
            pie_slices_set(1),
            "Pie charts show the top category or account"
        );
    }

    #[test]
    fn transactions_exported_counts_and_names_the_file() {
        assert_eq!(
            transactions_exported(1, "t.csv"),
            "Exported 1 transaction to \"t.csv\""
        );
    }

    #[test]
    fn signed_in_names_the_user() {
        assert_eq!(signed_in("alice"), "Signed in as alice");
    }

    #[test]
    fn server_unreachable_names_the_server() {
        assert_eq!(
            server_unreachable("https://budget.example.com"),
            "Could not reach the server at https://budget.example.com"
        );
    }

    #[test]
    fn schema_out_of_date_names_the_admin_command() {
        assert!(schema_out_of_date().contains("txn-admin migrate"));
    }

    #[test]
    fn transactions_updated_counts_matches() {
        assert_eq!(
            transactions_updated(&txn("Spotify"), 3),
            "Updated transaction \"Spotify\" ($21.99) and 3 matching transactions"
        );
    }

    #[test]
    fn transactions_updated_without_matches_is_a_plain_update() {
        assert_eq!(
            transactions_updated(&txn("Spotify"), 0),
            transaction_updated(&txn("Spotify"))
        );
    }

    #[test]
    fn transactions_created_names_count_and_range() {
        let draft = |day| TransactionDraft {
            date: date(2026, 12, day),
            memo: "Spotify".into(),
            amount: crate::Money::from_cents(2199),
            category: String::new(),
            from_account: "Checking".into(),
            to_account: "Spotify".into(),
        };
        assert_eq!(
            transactions_created(&[draft(10), draft(17), draft(24)]),
            "Saved 3 transactions \"Spotify\" ($21.99) from 12/10/2026 to 12/24/2026"
        );
    }

    #[test]
    fn capitalise_upper_cases_the_first_letter() {
        assert_eq!(capitalise("the end"), "The end");
    }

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

    #[test]
    fn data_reset_counts_everything_removed() {
        let reset = DataReset {
            transactions: 12,
            bills: 1,
            accounts: 3,
            categories: 2,
        };
        assert_eq!(
            data_reset(&reset),
            "Deleted all data: 12 transactions, 1 bill, 3 accounts and 2 categories"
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
            "Deleted all data: 0 transactions, 0 bills, 0 accounts and 1 category"
        );
    }
}
