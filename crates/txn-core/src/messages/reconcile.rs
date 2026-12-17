//! Messages and labels for reconciling an account against a statement.

use super::plural;

use chrono::NaiveDate;

use crate::dates::format_date;
use crate::model::{Reconciliation, TransactionId};
use crate::money::Money;

// ---- reconcile ------------------------------------------------------------

/// Title of the Reconcile dialog.
pub const RECONCILE_TITLE: &str = "Reconcile";

/// Label of the Accounts page button that opens the Reconcile dialog.
pub const RECONCILE_BUTTON: &str = "Reconcile…";

/// Label of the Reconcile dialog's account input.
pub const RECONCILE_ACCOUNT_LABEL: &str = "Account";

/// Label of the Reconcile dialog's statement date input.
pub const STATEMENT_DATE_LABEL: &str = "Statement date";

/// Label of the Reconcile dialog's statement balance input.
pub const STATEMENT_BALANCE_LABEL: &str = "Statement balance";

/// Hint under the statement balance input.
pub const RECONCILE_SIGN_HINT: &str =
    "Enter the balance as the app shows it; a credit card you owe is negative";

/// Button that ticks every listed transaction.
pub const TICK_ALL: &str = "Tick all";

/// Button that unticks every listed transaction.
pub const UNTICK_ALL: &str = "Untick all";

/// Button that saves the reconciliation.
pub const RECONCILE_FINISH: &str = "Finish";

/// Hint next to the disabled Finish button while the difference isn't zero.
pub const RECONCILE_FINISH_HINT: &str = "Tick transactions until the difference is $0.00";

/// Shown in place of the last-reconciled line for a never reconciled account.
pub const NEVER_RECONCILED: &str = "Not reconciled yet";

/// Error when Reconcile is started without an account.
pub const RECONCILE_NO_ACCOUNT: &str = "Choose an account to reconcile";

/// Error when the statement date can't be read.
pub const RECONCILE_BAD_DATE: &str = "Enter the statement date as M/D/YYYY";

/// Error when the statement balance can't be read.
pub const RECONCILE_BAD_BALANCE: &str = "Enter the statement balance, e.g. 1234.56 or -250.00";

/// Error when the Reconcile dialog's account name matches no account:
/// `No account called "Chequing"`.
#[must_use]
pub fn no_such_account(name: &str) -> String {
    format!("No account called \"{}\"", name.trim())
}

/// The Reconcile dialog's live footer: `Statement $1,234.56 · Cleared
/// $1,200.00 · Difference $34.56`.
#[must_use]
pub fn reconcile_footer(statement: Money, cleared: Money, difference: Money) -> String {
    format!("Statement {statement} · Cleared {cleared} · Difference {difference}")
}

/// Shown when the account has no uncleared transactions up to the
/// statement date: `No uncleared transactions on or before 11/30/2026`.
#[must_use]
pub fn nothing_to_reconcile(statement_date: NaiveDate) -> String {
    format!(
        "No uncleared transactions on or before {}",
        format_date(statement_date)
    )
}

/// Status after finishing: `Reconciled Checking to 11/30/2026: 23
/// transactions cleared`.
#[must_use]
pub fn reconciled(account: &str, statement_date: NaiveDate, count: usize) -> String {
    format!(
        "Reconciled {account} to {}: {} cleared",
        format_date(statement_date),
        plural(count, "transaction")
    )
}

/// The account's last reconciliation: `Last reconciled 10/31/2026 at
/// $1,234.56`.
#[must_use]
pub fn last_reconciled(reconciliation: &Reconciliation) -> String {
    format!(
        "Last reconciled {} at {}",
        format_date(reconciliation.statement_date),
        reconciliation.balance
    )
}

/// Label of a transaction edit dialog's checkbox: `Cleared on Checking`.
#[must_use]
pub fn cleared_on(account: &str) -> String {
    format!("Cleared on {}", account.trim())
}

/// Why the server refused a reconciliation whose cleared balance doesn't
/// match: `The cleared balance $1,200.00 doesn't match the statement balance
/// $1,234.56 (difference $34.56)`.
#[must_use]
pub fn reconcile_mismatch(statement: Money, cleared: Money) -> String {
    format!(
        "The cleared balance {cleared} doesn't match the statement balance {statement} \
         (difference {})",
        statement - cleared
    )
}

/// Why the server refused to clear a transaction that isn't on the
/// account being reconciled (or isn't the user's): `Transaction 12 isn't on
/// this account`.
#[must_use]
pub fn not_on_account(id: TransactionId) -> String {
    format!("Transaction {id} isn't on this account")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::date;

    use crate::model::{AccountId, ReconciliationId};

    #[test]
    fn footer_lists_statement_cleared_and_difference() {
        assert_eq!(
            reconcile_footer(
                Money::from_cents(123_456),
                Money::from_cents(120_000),
                Money::from_cents(3_456)
            ),
            "Statement $1,234.56 · Cleared $1,200.00 · Difference $34.56"
        );
    }

    #[test]
    fn reconciled_names_account_date_and_count() {
        assert_eq!(
            reconciled("Checking", date(2026, 11, 30), 23),
            "Reconciled Checking to 11/30/2026: 23 transactions cleared"
        );
    }

    #[test]
    fn reconciled_uses_the_singular_for_one() {
        assert_eq!(
            reconciled("Checking", date(2026, 11, 30), 1),
            "Reconciled Checking to 11/30/2026: 1 transaction cleared"
        );
    }

    #[test]
    fn last_reconciled_gives_date_and_balance() {
        let last = Reconciliation {
            id: ReconciliationId(1),
            account: AccountId(1),
            statement_date: date(2026, 10, 31),
            balance: Money::from_cents(123_456),
        };
        assert_eq!(
            last_reconciled(&last),
            "Last reconciled 10/31/2026 at $1,234.56"
        );
    }

    #[test]
    fn cleared_on_names_the_account() {
        assert_eq!(cleared_on("Checking"), "Cleared on Checking");
    }

    #[test]
    fn mismatch_gives_the_difference() {
        assert_eq!(
            reconcile_mismatch(Money::from_cents(-50_000), Money::from_cents(-45_000)),
            "The cleared balance -$450.00 doesn't match the statement balance -$500.00 \
             (difference -$50.00)"
        );
    }

    #[test]
    fn nothing_to_reconcile_names_the_date() {
        assert_eq!(
            nothing_to_reconcile(date(2026, 11, 30)),
            "No uncleared transactions on or before 11/30/2026"
        );
    }

    #[test]
    fn not_on_account_names_the_transaction() {
        assert_eq!(
            not_on_account(TransactionId(12)),
            "Transaction 12 isn't on this account"
        );
    }

    #[test]
    fn no_such_account_quotes_the_trimmed_name() {
        assert_eq!(
            no_such_account(" Chequing "),
            "No account called \"Chequing\""
        );
    }
}
