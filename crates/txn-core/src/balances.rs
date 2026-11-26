//! Running account balances per day, for the Accounts page.

use std::collections::HashMap;

use chrono::NaiveDate;

use crate::model::{Account, AccountId, Transaction};
use crate::money::Money;

/// One day of end-of-day balances.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BalanceRow {
    /// The day.
    pub date: NaiveDate,
    /// End-of-day balance of each column in [`BalanceSheet::accounts`], in the same order.
    pub balances: Vec<Money>,
    /// Sum of the balances of tracked accounts.
    pub total: Money,
}

/// A grid of account balances: one column per account, one row per day.
///
/// Money leaving an account (`from`) lowers its balance and money arriving
/// (`to`) raises it, so cards and loans go negative as they are used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BalanceSheet {
    /// Columns, in the order the accounts were given.
    pub accounts: Vec<Account>,
    /// One row per calendar day, newest first.
    pub rows: Vec<BalanceRow>,
}

impl BalanceSheet {
    /// Builds the grid.
    ///
    /// Rows cover every calendar day from the first transaction to the later
    /// of the last transaction and `through` (usually today), so future
    /// scheduled transactions show their projected effect. With no
    /// transactions the grid has no rows.
    ///
    /// Untracked accounts (payees) are left out unless `include_untracked` is
    /// set; [`BalanceRow::total`] only ever sums tracked accounts.
    #[must_use]
    pub fn build(
        accounts: &[Account],
        transactions: &[Transaction],
        through: NaiveDate,
        include_untracked: bool,
    ) -> Self {
        let columns: Vec<Account> = accounts
            .iter()
            .filter(|a| include_untracked || a.tracked)
            .cloned()
            .collect();
        let column_of: HashMap<AccountId, usize> =
            columns.iter().enumerate().map(|(i, a)| (a.id, i)).collect();

        let mut by_date: Vec<&Transaction> = transactions.iter().collect();
        by_date.sort_by_key(|t| t.date);
        let (Some(first), Some(last)) = (by_date.first(), by_date.last()) else {
            return Self {
                accounts: columns,
                rows: Vec::new(),
            };
        };
        let end = last.date.max(through);

        let mut running = vec![Money::ZERO; columns.len()];
        let mut pending = by_date.iter().peekable();
        let mut rows = Vec::new();
        for date in first.date.iter_days().take_while(|d| *d <= end) {
            while let Some(txn) = pending.next_if(|t| t.date == date) {
                if let Some(&i) = column_of.get(&txn.from.id) {
                    running[i] -= txn.amount;
                }
                if let Some(&i) = column_of.get(&txn.to.id) {
                    running[i] += txn.amount;
                }
            }
            let total = tracked_total(&columns, &running);
            rows.push(BalanceRow {
                date,
                balances: running.clone(),
                total,
            });
        }
        rows.reverse();
        Self {
            accounts: columns,
            rows,
        }
    }

    /// Builds a single-row sheet of end-of-day balances on `date`.
    ///
    /// Cheaper than [`BalanceSheet::build`] when only one day is needed (the
    /// Entry page), and always has a row even before the first transaction.
    #[must_use]
    pub fn on_date(
        accounts: &[Account],
        transactions: &[Transaction],
        date: NaiveDate,
        include_untracked: bool,
    ) -> Self {
        let columns: Vec<Account> = accounts
            .iter()
            .filter(|a| include_untracked || a.tracked)
            .cloned()
            .collect();
        let column_of: HashMap<AccountId, usize> =
            columns.iter().enumerate().map(|(i, a)| (a.id, i)).collect();

        let mut balances = vec![Money::ZERO; columns.len()];
        for txn in transactions.iter().filter(|t| t.date <= date) {
            if let Some(&i) = column_of.get(&txn.from.id) {
                balances[i] -= txn.amount;
            }
            if let Some(&i) = column_of.get(&txn.to.id) {
                balances[i] += txn.amount;
            }
        }
        let total = tracked_total(&columns, &balances);
        Self {
            accounts: columns,
            rows: vec![BalanceRow {
                date,
                balances,
                total,
            }],
        }
    }

    /// The row for `date`, if it is inside the grid.
    #[must_use]
    pub fn row_on(&self, date: NaiveDate) -> Option<&BalanceRow> {
        self.rows.iter().find(|row| row.date == date)
    }
}

/// The balance of account `id` at the end of `date`: money in minus money
/// out over every transaction up to that day.
#[must_use]
pub fn balance_on(transactions: &[Transaction], id: AccountId, date: NaiveDate) -> Money {
    transactions
        .iter()
        .filter(|t| t.date <= date)
        .map(|t| {
            if t.to.id == id {
                t.amount
            } else if t.from.id == id {
                -t.amount
            } else {
                Money::ZERO
            }
        })
        .sum()
}

fn tracked_total(columns: &[Account], balances: &[Money]) -> Money {
    columns
        .iter()
        .zip(balances)
        .filter(|(account, _)| account.tracked)
        .map(|(_, balance)| *balance)
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{account, date, transaction};

    fn accounts() -> Vec<Account> {
        let mut grid = account(3, "Nat Grid");
        grid.tracked = false;
        let mut employer = account(4, "Employer");
        employer.tracked = false;
        vec![
            account(1, "Empower Checking"),
            account(2, "Chase Credit Card"),
            grid,
            employer,
        ]
    }

    fn transactions() -> Vec<Transaction> {
        let a = accounts();
        let (checking, card, grid, employer) = (&a[0], &a[1], &a[2], &a[3]);
        vec![
            transaction(
                1,
                date(2026, 11, 20),
                "Paycheck",
                140_000,
                employer,
                checking,
            ),
            transaction(2, date(2026, 11, 22), "Nat Grid", 20_000, checking, grid),
            transaction(3, date(2026, 11, 22), "Card bill", 5_000, card, grid),
            transaction(4, date(2026, 11, 23), "Pay card", 5_000, checking, card),
        ]
    }

    fn sheet(through: NaiveDate) -> BalanceSheet {
        BalanceSheet::build(&accounts(), &transactions(), through, false)
    }

    fn cents(row: &BalanceRow) -> Vec<i64> {
        row.balances.iter().map(|m| m.cents()).collect()
    }

    #[test]
    fn has_no_rows_without_transactions() {
        let built = BalanceSheet::build(&accounts(), &[], date(2026, 11, 24), false);
        assert_eq!(built.rows, []);
    }

    #[test]
    fn hides_untracked_accounts_by_default() {
        let names: Vec<_> = sheet(date(2026, 11, 23))
            .accounts
            .into_iter()
            .map(|a| a.name)
            .collect();
        assert_eq!(names, ["Empower Checking", "Chase Credit Card"]);
    }

    #[test]
    fn includes_untracked_accounts_on_request() {
        let built = BalanceSheet::build(&accounts(), &transactions(), date(2026, 11, 23), true);
        assert_eq!(built.accounts.len(), 4);
    }

    #[test]
    fn has_one_row_per_day_newest_first() {
        let dates: Vec<_> = sheet(date(2026, 11, 23))
            .rows
            .iter()
            .map(|r| r.date)
            .collect();
        assert_eq!(
            dates,
            [
                date(2026, 11, 23),
                date(2026, 11, 22),
                date(2026, 11, 21),
                date(2026, 11, 20)
            ]
        );
    }

    #[test]
    fn extends_rows_through_given_date() {
        let built = sheet(date(2026, 11, 25));
        assert_eq!(built.rows.first().map(|r| r.date), Some(date(2026, 11, 25)));
    }

    #[test]
    fn ignores_through_date_before_last_transaction() {
        let built = sheet(date(2026, 1, 1));
        assert_eq!(built.rows.first().map(|r| r.date), Some(date(2026, 11, 23)));
    }

    #[test]
    fn days_without_transactions_carry_balance_forward() {
        let built = sheet(date(2026, 11, 23));
        assert_eq!(
            cents(built.row_on(date(2026, 11, 21)).unwrap()),
            [140_000, 0]
        );
    }

    #[test]
    fn from_subtracts_and_to_adds() {
        let built = sheet(date(2026, 11, 23));
        assert_eq!(
            cents(built.row_on(date(2026, 11, 22)).unwrap()),
            [120_000, -5_000]
        );
    }

    #[test]
    fn balances_accumulate_across_days() {
        let built = sheet(date(2026, 11, 23));
        assert_eq!(
            cents(built.row_on(date(2026, 11, 23)).unwrap()),
            [115_000, 0]
        );
    }

    #[test]
    fn total_sums_tracked_accounts_only() {
        let built = BalanceSheet::build(&accounts(), &transactions(), date(2026, 11, 23), true);
        let total = built.row_on(date(2026, 11, 22)).map(|r| r.total.cents());
        assert_eq!(total, Some(115_000));
    }

    mod on_date {
        use super::*;

        fn single(date_: NaiveDate) -> BalanceSheet {
            BalanceSheet::on_date(&accounts(), &transactions(), date_, false)
        }

        #[test]
        fn has_exactly_one_row_for_the_date() {
            let dates: Vec<_> = single(date(2026, 11, 22))
                .rows
                .iter()
                .map(|r| r.date)
                .collect();
            assert_eq!(dates, [date(2026, 11, 22)]);
        }

        #[test]
        fn matches_full_grid_row() {
            let full = sheet(date(2026, 11, 23));
            let day = date(2026, 11, 22);
            assert_eq!(single(day).row_on(day), full.row_on(day));
        }

        #[test]
        fn ignores_transactions_after_the_date() {
            let day = date(2026, 11, 20);
            assert_eq!(cents(&single(day).rows[0]), [140_000, 0]);
        }

        #[test]
        fn is_zero_before_first_transaction() {
            let day = date(2026, 1, 1);
            assert_eq!(cents(&single(day).rows[0]), [0, 0]);
        }

        #[test]
        fn hides_untracked_accounts_by_default() {
            assert_eq!(single(date(2026, 11, 22)).accounts.len(), 2);
        }
    }

    #[test]
    fn row_on_returns_none_outside_grid() {
        assert_eq!(sheet(date(2026, 11, 23)).row_on(date(2026, 11, 19)), None);
    }
}
