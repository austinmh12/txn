//! Messages for low-balance limits and warnings (Accounts, Lookahead and
//! Summary pages).

use chrono::NaiveDate;

use crate::dates::format_date;
use crate::money::Money;

/// Heading of the warning list on Summary and Lookahead.
pub const LOW_BALANCE_TITLE: &str = "Low balance";

/// Button (Accounts page) that opens the low-balance dialog.
pub const LOW_BALANCE_BUTTON: &str = "Low balance…";

/// Label of the dialog's amount box.
pub const LOW_BALANCE_LIMIT_LABEL: &str = "Warn below";

/// Hint under the dialog's amount box.
pub const LOW_BALANCE_LIMIT_HINT: &str = "Lookahead and Summary warn on the first day this \
account's balance would drop below this amount. Leave blank for no warning.";

/// Note in the dialog of an untracked account.
pub const LOW_BALANCE_UNTRACKED: &str =
    "This account isn't tracked, so it isn't projected and never warns.";

/// The typed limit isn't an amount.
pub const LOW_BALANCE_BAD_AMOUNT: &str =
    "Enter an amount such as 100.00, or leave it blank for no warning";

/// Title of the low-balance dialog: `"Low balance: Checking"`.
#[must_use]
pub fn low_balance_title(account: &str) -> String {
    format!("{LOW_BALANCE_TITLE}: {account}")
}

/// Status after saving a limit: `"Warns when "Checking" drops below
/// $100.00"`, or `"No low-balance warning for "Checking""` after clearing.
#[must_use]
pub fn low_balance_saved(account: &str, limit: Option<Money>) -> String {
    match limit {
        Some(limit) => format!("Warns when \"{account}\" drops below {limit}"),
        None => format!("No low-balance warning for \"{account}\""),
    }
}

/// A warning line: `"Checking is $45.00 today, below its $100.00 limit"`,
/// `"Checking drops to $45.00 tomorrow (12/19/2026), below its $100.00
/// limit"` or `"Checking drops to $45.00 on 12/21/2026 (in 3 days), below
/// its $100.00 limit"`.
#[must_use]
pub fn low_balance_warning(
    account: &str,
    date: NaiveDate,
    balance: Money,
    limit: Money,
    today: NaiveDate,
) -> String {
    let days = (date - today).num_days();
    let when = match days {
        ..=0 => return format!("{account} is {balance} today, below its {limit} limit"),
        1 => format!("tomorrow ({})", format_date(date)),
        _ => format!("on {} (in {days} days)", format_date(date)),
    };
    format!("{account} drops to {balance} {when}, below its {limit} limit")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::date;

    fn dollars(d: i64) -> Money {
        Money::from_cents(d * 100)
    }

    #[test]
    fn warning_today() {
        assert_eq!(
            low_balance_warning(
                "Checking",
                date(2026, 12, 18),
                dollars(45),
                dollars(100),
                date(2026, 12, 18)
            ),
            "Checking is $45.00 today, below its $100.00 limit"
        );
    }

    #[test]
    fn warning_tomorrow() {
        assert_eq!(
            low_balance_warning(
                "Checking",
                date(2026, 12, 19),
                dollars(45),
                dollars(100),
                date(2026, 12, 18)
            ),
            "Checking drops to $45.00 tomorrow (12/19/2026), below its $100.00 limit"
        );
    }

    #[test]
    fn warning_later() {
        assert_eq!(
            low_balance_warning(
                "Checking",
                date(2026, 12, 21),
                dollars(-45),
                dollars(0),
                date(2026, 12, 18)
            ),
            "Checking drops to -$45.00 on 12/21/2026 (in 3 days), below its $0.00 limit"
        );
    }

    #[test]
    fn saved_with_a_limit() {
        assert_eq!(
            low_balance_saved("Checking", Some(dollars(100))),
            "Warns when \"Checking\" drops below $100.00"
        );
    }

    #[test]
    fn saved_without_a_limit() {
        assert_eq!(
            low_balance_saved("Checking", None),
            "No low-balance warning for \"Checking\""
        );
    }

    #[test]
    fn title_names_the_account() {
        assert_eq!(low_balance_title("Checking"), "Low balance: Checking");
    }
}
