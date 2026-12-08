//! Lookahead page: each tracked account's end-of-day balance for today and
//! the next few days, so upcoming (scheduled) transactions show their effect.
//!
//! The number of days is typed by the user; [`parse_days`] checks it and
//! [`Lookahead::build`] makes the table. Rows run oldest first, from today
//! through today plus that many days.

use chrono::{Days, NaiveDate};
use thiserror::Error;

use crate::balances::{BalanceRow, BalanceSheet};
use crate::model::{Account, Transaction};

/// Days shown when the page opens.
pub const DEFAULT_DAYS: u32 = 14;

/// Most days the page will look ahead.
pub const MAX_DAYS: u32 = 365;

/// Why the typed number of days was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("Days must be a whole number from 1 to {MAX_DAYS}")]
pub struct DaysError;

/// Parses the "Days" input: a whole number from 1 to [`MAX_DAYS`], ignoring
/// surrounding spaces.
///
/// # Errors
///
/// [`DaysError`] for blank, non-numeric, zero or too-large input.
pub fn parse_days(text: &str) -> Result<u32, DaysError> {
    text.trim()
        .parse::<u32>()
        .ok()
        .filter(|days| (1..=MAX_DAYS).contains(days))
        .ok_or(DaysError)
}

/// The Lookahead table: one column per tracked account, one row per day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lookahead {
    /// Tracked accounts, in the order given.
    pub accounts: Vec<Account>,
    /// End-of-day balances, oldest (today) first; `days + 1` rows.
    /// [`BalanceRow::balances`] follow [`Lookahead::accounts`].
    pub rows: Vec<BalanceRow>,
}

impl Lookahead {
    /// Builds the table from `today` through `today + days`, counting every
    /// transaction up to each day (including future-dated ones).
    #[must_use]
    pub fn build(
        accounts: &[Account],
        transactions: &[Transaction],
        today: NaiveDate,
        days: u32,
    ) -> Self {
        // Today's row already counts everything up to today; later rows only
        // need the transactions dated on their own day.
        let BalanceSheet {
            accounts,
            rows: mut first,
        } = BalanceSheet::on_date(accounts, transactions, today, false);
        let Some(mut current) = first.pop() else {
            return Self {
                accounts,
                rows: Vec::new(),
            };
        };
        let last = today
            .checked_add_days(Days::new(u64::from(days)))
            .unwrap_or(NaiveDate::MAX);

        let mut upcoming: Vec<&Transaction> = transactions
            .iter()
            .filter(|t| t.date > today && t.date <= last)
            .collect();
        upcoming.sort_by_key(|t| t.date);
        let mut pending = upcoming.into_iter().peekable();

        let mut rows = Vec::with_capacity(usize::try_from(days).unwrap_or(0) + 1);
        for date in today.iter_days().take_while(|d| *d <= last) {
            current.date = date;
            while let Some(txn) = pending.next_if(|t| t.date == date) {
                for (account, balance) in accounts.iter().zip(&mut current.balances) {
                    if account.id == txn.from.id {
                        *balance -= txn.amount;
                    }
                    if account.id == txn.to.id {
                        *balance += txn.amount;
                    }
                }
            }
            current.total = current.balances.iter().copied().sum();
            rows.push(current.clone());
        }
        Self { accounts, rows }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{account, date, transaction};

    fn accounts() -> Vec<Account> {
        let mut employer = account(3, "Employer");
        employer.tracked = false;
        vec![account(1, "Checking"), account(2, "Card"), employer]
    }

    fn transactions() -> Vec<Transaction> {
        let a = accounts();
        let (checking, card, employer) = (&a[0], &a[1], &a[2]);
        vec![
            transaction(
                1,
                date(2026, 12, 1),
                "Paycheck",
                100_000,
                employer,
                checking,
            ),
            transaction(2, date(2026, 12, 9), "Groceries", 5_000, card, employer),
            transaction(3, date(2026, 12, 11), "Pay card", 5_000, checking, card),
            transaction(4, date(2026, 12, 30), "Rent", 50_000, checking, employer),
        ]
    }

    fn table(days: u32) -> Lookahead {
        Lookahead::build(&accounts(), &transactions(), date(2026, 12, 8), days)
    }

    fn cents(row: &BalanceRow) -> Vec<i64> {
        row.balances.iter().map(|m| m.cents()).collect()
    }

    mod parse_days {
        use super::*;

        #[test]
        fn accepts_a_whole_number() {
            assert_eq!(parse_days("14"), Ok(14));
        }

        #[test]
        fn ignores_surrounding_spaces() {
            assert_eq!(parse_days(" 7 "), Ok(7));
        }

        #[test]
        fn accepts_the_maximum() {
            assert_eq!(parse_days("365"), Ok(MAX_DAYS));
        }

        #[test]
        fn refuses_more_than_the_maximum() {
            assert_eq!(parse_days("366"), Err(DaysError));
        }

        #[test]
        fn refuses_zero() {
            assert_eq!(parse_days("0"), Err(DaysError));
        }

        #[test]
        fn refuses_blank() {
            assert_eq!(parse_days("  "), Err(DaysError));
        }

        #[test]
        fn refuses_negative() {
            assert_eq!(parse_days("-3"), Err(DaysError));
        }

        #[test]
        fn refuses_decimals() {
            assert_eq!(parse_days("1.5"), Err(DaysError));
        }

        #[test]
        fn error_names_the_range() {
            assert_eq!(
                DaysError.to_string(),
                "Days must be a whole number from 1 to 365"
            );
        }
    }

    #[test]
    fn columns_are_tracked_accounts_only() {
        let names: Vec<_> = table(3).accounts.into_iter().map(|a| a.name).collect();
        assert_eq!(names, ["Checking", "Card"]);
    }

    #[test]
    fn rows_run_from_today_through_today_plus_days() {
        let dates: Vec<_> = table(3).rows.iter().map(|r| r.date).collect();
        assert_eq!(
            dates,
            [
                date(2026, 12, 8),
                date(2026, 12, 9),
                date(2026, 12, 10),
                date(2026, 12, 11)
            ]
        );
    }

    #[test]
    fn default_shows_fifteen_rows() {
        assert_eq!(table(DEFAULT_DAYS).rows.len(), 15);
    }

    #[test]
    fn first_row_includes_past_transactions() {
        assert_eq!(cents(&table(3).rows[0]), [100_000, 0]);
    }

    #[test]
    fn future_transactions_change_their_day() {
        assert_eq!(cents(&table(3).rows[1]), [100_000, -5_000]);
    }

    #[test]
    fn quiet_days_carry_the_balance_forward() {
        assert_eq!(cents(&table(3).rows[2]), [100_000, -5_000]);
    }

    #[test]
    fn balances_accumulate_across_days() {
        assert_eq!(cents(&table(3).rows[3]), [95_000, 0]);
    }

    #[test]
    fn ignores_transactions_after_the_last_day() {
        let last = table(14).rows.last().map(cents);
        assert_eq!(last, Some(vec![95_000, 0]));
    }

    #[test]
    fn total_sums_the_tracked_accounts() {
        assert_eq!(table(3).rows[1].total.cents(), 95_000);
    }

    #[test]
    fn rows_exist_without_transactions() {
        let built = Lookahead::build(&accounts(), &[], date(2026, 12, 8), 2);
        assert_eq!(built.rows.len(), 3);
    }
}
