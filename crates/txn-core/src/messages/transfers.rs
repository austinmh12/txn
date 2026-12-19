//! Messages for transfers found while importing: the same amount leaving one
//! account and arriving in another a few days apart (Import page).

use chrono::NaiveDate;

use super::plural;
use crate::dates::format_date;
use crate::money::Money;

/// Heading of the Import page's list of possible transfers.
pub const TRANSFERS_TITLE: &str = "Possible transfers";

/// Hint under [`TRANSFERS_TITLE`].
pub const TRANSFERS_HINT: &str = "The same amount leaves one account and arrives in another \
a few days apart. Keep one transfer instead of two transactions?";

/// Button that keeps one transfer instead of the two transactions.
pub const KEEP_ONE_TRANSFER: &str = "Keep one transfer";

/// Button that keeps both transactions (the offer goes away).
pub const KEEP_BOTH: &str = "Keep both";

/// Button that keeps one transfer for every offer still open.
pub const KEEP_ALL_TRANSFERS: &str = "Keep one transfer for all";

/// Label beside an offer the user accepted.
pub const TRANSFER_KEPT: &str = "Keeping one transfer";

/// Status after loading an import: `"Found 2 possible transfers: keep one
/// transfer instead of two transactions?"`. `None` when `count` is zero.
#[must_use]
pub fn transfers_found(count: usize) -> Option<String> {
    (count > 0).then(|| {
        format!(
            "Found {}: keep one transfer instead of two transactions?",
            plural(count, "possible transfer")
        )
    })
}

/// One half of an offer: `"row 4 (11/3/2026 · CARD PAYMENT)"` for an import
/// row (`line` is its line in the file) or `"saved 11/1/2026 · PAYMENT"` for
/// a transaction already saved.
#[must_use]
pub fn transfer_half(line: Option<usize>, date: NaiveDate, memo: &str) -> String {
    let memo = if memo.trim().is_empty() {
        "no description"
    } else {
        memo
    };
    match line {
        Some(line) => format!("row {line} ({} · {memo})", format_date(date)),
        None => format!("saved {} · {memo}", format_date(date)),
    }
}

/// An offer: `"$500.00 from Checking to Card: row 4 (11/3/2026 · CARD
/// PAYMENT) and row 9 (11/5/2026 · PAYMENT THANK YOU)"`; `from_half` and
/// `to_half` come from [`transfer_half`].
#[must_use]
pub fn transfer_offer(
    amount: Money,
    from_account: &str,
    to_account: &str,
    from_half: &str,
    to_half: &str,
) -> String {
    format!("{amount} from {from_account} to {to_account}: {from_half} and {to_half}")
}

/// Status after accepting an offer: `"Keeping one transfer from Checking to
/// Card"`.
#[must_use]
pub fn transfer_kept(from_account: &str, to_account: &str) -> String {
    format!("Keeping one transfer from {from_account} to {to_account}")
}

/// Status after Keep one transfer for all: `"Keeping 3 transfers"`.
#[must_use]
pub fn transfers_kept(count: usize) -> String {
    format!("Keeping {}", plural(count, "transfer"))
}

/// Status after declining an offer.
pub const BOTH_KEPT: &str = "Keeping both transactions";

#[cfg(test)]
mod tests {
    use super::*;

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn found_is_none_for_zero() {
        assert_eq!(transfers_found(0), None);
    }

    #[test]
    fn found_counts_offers() {
        assert_eq!(
            transfers_found(2).as_deref(),
            Some("Found 2 possible transfers: keep one transfer instead of two transactions?")
        );
    }

    #[test]
    fn half_of_a_row_names_its_line() {
        assert_eq!(
            transfer_half(Some(4), date(2026, 11, 3), "CARD PAYMENT"),
            "row 4 (11/3/2026 · CARD PAYMENT)"
        );
    }

    #[test]
    fn half_of_a_saved_transaction() {
        assert_eq!(
            transfer_half(None, date(2026, 11, 1), " "),
            "saved 11/1/2026 · no description"
        );
    }

    #[test]
    fn offer_names_amount_accounts_and_halves() {
        assert_eq!(
            transfer_offer(
                Money::from_cents(50_000),
                "Checking",
                "Card",
                "row 4",
                "row 9"
            ),
            "$500.00 from Checking to Card: row 4 and row 9"
        );
    }

    #[test]
    fn kept_names_both_accounts() {
        assert_eq!(
            transfer_kept("Checking", "Card"),
            "Keeping one transfer from Checking to Card"
        );
    }
}
