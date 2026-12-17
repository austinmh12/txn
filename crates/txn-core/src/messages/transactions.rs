//! Messages for creating, editing and deleting transactions.

use super::plural;

use crate::dates::format_date;
use crate::model::Transaction;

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

// ---- bulk edit ------------------------------------------------------------

/// Checkbox under "Also apply to N other transactions": apply only to
/// matches dated on or after the edited transaction (amount included).
pub const ONLY_THIS_AND_LATER: &str = "Only this and later ones";

/// The "Also apply" option: `Also apply to 4 other transactions with this
/// description`, `… with this description and amount` when the description
/// only matches with the same amount, and `…, amount included` when a
/// changed amount is copied too.
#[must_use]
pub fn also_apply(count: usize, same_amount: bool, amount_included: bool) -> String {
    let what = if same_amount {
        "this description and amount"
    } else {
        "this description"
    };
    let amount = if amount_included {
        ", amount included"
    } else {
        ""
    };
    format!(
        "Also apply to {} with {what}{amount}",
        plural(count, "other transaction")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{account, date, transaction};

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
    fn mentions_an_included_amount() {
        assert_eq!(
            also_apply(4, false, true),
            "Also apply to 4 other transactions with this description, amount included"
        );
    }

    #[test]
    fn same_amount_wording() {
        assert_eq!(
            also_apply(1, true, false),
            "Also apply to 1 other transaction with this description and amount"
        );
    }
}
