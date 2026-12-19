//! Lookahead page: each tracked account's end-of-day balance for today and
//! the next few days, so upcoming (scheduled) transactions show their effect.
//!
//! The number of days is typed by the user; [`parse_days`] checks it and
//! [`Lookahead::build`] makes the table. Rows run oldest first, from today
//! through today plus that many days.
//!
//! Low-balance warnings: each account may have a [`LowBalanceLimit`] (stored
//! per user). [`Lookahead::warnings`] finds the first day in the table a
//! tracked account ends below its limit, [`Lookahead::is_low`] marks every
//! such cell, and [`LowBalanceForm`] is the dialog that sets a limit. The
//! Summary page shows the same warnings for the Lookahead page's window
//! ([`Snapshot::low_balance_warnings`](crate::Snapshot::low_balance_warnings)).

use chrono::{Days, NaiveDate};
use thiserror::Error;

use crate::api::LowBalanceChange;
use crate::balances::{BalanceRow, BalanceSheet};
use crate::messages;
use crate::model::{Account, AccountId, LowBalanceLimit, Transaction};
use crate::money::Money;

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

impl Lookahead {
    /// Each column's limit, in [`Lookahead::accounts`] order (`None` for an
    /// account without one).
    #[must_use]
    pub fn limits(&self, limits: &[LowBalanceLimit]) -> Vec<Option<Money>> {
        self.accounts
            .iter()
            .map(|a| limit_for(limits, a.id))
            .collect()
    }

    /// Whether the balance in `row`, `column` is below that account's limit
    /// (false outside the table or without a limit). UIs colour these cells.
    #[must_use]
    pub fn is_low(&self, row: usize, column: usize, limits: &[LowBalanceLimit]) -> bool {
        let balance = self.rows.get(row).and_then(|r| r.balances.get(column));
        let account = self.accounts.get(column);
        match (balance, account) {
            (Some(&balance), Some(account)) => is_below(balance, limit_for(limits, account.id)),
            _ => false,
        }
    }

    /// One warning per account that ends a day of the table below its
    /// limit: the first such day, in column order.
    #[must_use]
    pub fn warnings(&self, limits: &[LowBalanceLimit]) -> Vec<LowBalanceWarning> {
        self.accounts
            .iter()
            .enumerate()
            .filter_map(|(column, account)| {
                let limit = limit_for(limits, account.id)?;
                self.rows.iter().find_map(|row| {
                    let balance = *row.balances.get(column)?;
                    (balance < limit).then(|| LowBalanceWarning {
                        account: account.clone(),
                        date: row.date,
                        balance,
                        limit,
                    })
                })
            })
            .collect()
    }
}

/// The account's limit, if it has one.
#[must_use]
pub fn limit_for(limits: &[LowBalanceLimit], account: AccountId) -> Option<Money> {
    limits
        .iter()
        .find(|l| l.account == account)
        .map(|l| l.limit)
}

/// Whether `balance` is below `limit` (never without a limit). Equal to
/// the limit is not low.
#[must_use]
pub fn is_below(balance: Money, limit: Option<Money>) -> bool {
    limit.is_some_and(|limit| balance < limit)
}

/// The first day a tracked account's projected balance drops below its
/// limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LowBalanceWarning {
    /// The account.
    pub account: Account,
    /// The first day it ends below the limit.
    pub date: NaiveDate,
    /// Its end-of-day balance that day.
    pub balance: Money,
    /// Its limit.
    pub limit: Money,
}

impl LowBalanceWarning {
    /// The warning line (see [`messages::low_balance_warning`]).
    #[must_use]
    pub fn text(&self, today: NaiveDate) -> String {
        messages::low_balance_warning(
            &self.account.name,
            self.date,
            self.balance,
            self.limit,
            today,
        )
    }
}

/// Why the typed limit was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("{}", messages::LOW_BALANCE_BAD_AMOUNT)]
pub struct LowBalanceFormError;

/// The low-balance dialog of one account: the amount to warn below.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LowBalanceForm {
    /// The account whose limit is being set.
    pub account: AccountId,
    /// Typed limit; blank means no warning.
    pub limit: String,
}

impl LowBalanceForm {
    /// The dialog for `account`, prefilled with its current limit (blank
    /// without one).
    #[must_use]
    pub fn new(account: AccountId, limits: &[LowBalanceLimit]) -> Self {
        Self {
            account,
            limit: limit_for(limits, account)
                .map(Money::to_input_string)
                .unwrap_or_default(),
        }
    }

    /// The change to save: blank removes the limit, anything else must be an
    /// amount (negative allowed).
    ///
    /// # Errors
    ///
    /// [`LowBalanceFormError`] for text that isn't an amount.
    pub fn to_change(&self) -> Result<LowBalanceChange, LowBalanceFormError> {
        let limit = if self.limit.trim().is_empty() {
            None
        } else {
            Some(Money::parse(&self.limit).map_err(|_| LowBalanceFormError)?)
        };
        Ok(LowBalanceChange { limit })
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

    mod low_balance {
        use super::*;

        fn limit(account: i64, cents: i64) -> LowBalanceLimit {
            LowBalanceLimit {
                account: AccountId(account),
                limit: Money::from_cents(cents),
            }
        }

        #[test]
        fn warns_on_the_first_day_below_the_limit() {
            let warnings = table(14).warnings(&[limit(1, 96_000)]);
            let first: Vec<_> = warnings
                .iter()
                .map(|w| (w.date, w.balance.cents()))
                .collect();
            assert_eq!(first, [(date(2026, 12, 11), 95_000)]);
        }

        #[test]
        fn warning_carries_the_limit_and_account() {
            let warnings = table(14).warnings(&[limit(1, 96_000)]);
            let w = &warnings[0];
            assert_eq!(
                (w.account.name.as_str(), w.limit.cents()),
                ("Checking", 96_000)
            );
        }

        #[test]
        fn no_warning_when_never_below() {
            assert_eq!(table(14).warnings(&[limit(1, 95_000)]), Vec::new());
        }

        #[test]
        fn no_warning_outside_the_window() {
            assert_eq!(table(2).warnings(&[limit(1, 96_000)]), Vec::new());
        }

        #[test]
        fn today_counts() {
            let warnings = table(3).warnings(&[limit(2, 1)]);
            assert_eq!(warnings[0].date, date(2026, 12, 8));
        }

        #[test]
        fn negative_limits_work() {
            let warnings = table(3).warnings(&[limit(2, -1_000)]);
            assert_eq!(warnings[0].date, date(2026, 12, 9));
        }

        #[test]
        fn untracked_accounts_never_warn() {
            assert_eq!(table(3).warnings(&[limit(3, 0)]), Vec::new());
        }

        #[test]
        fn warnings_follow_column_order() {
            let warnings = table(14).warnings(&[limit(2, 1), limit(1, 96_000)]);
            let names: Vec<_> = warnings.iter().map(|w| w.account.name.as_str()).collect();
            assert_eq!(names, ["Checking", "Card"]);
        }

        #[test]
        fn is_low_marks_cells_below_the_limit() {
            let marks: Vec<_> = (0..4)
                .map(|r| table(3).is_low(r, 0, &[limit(1, 96_000)]))
                .collect();
            assert_eq!(marks, [false, false, false, true]);
        }

        #[test]
        fn is_low_is_false_outside_the_table() {
            assert!(!table(3).is_low(9, 0, &[limit(1, 96_000)]));
        }

        #[test]
        fn limits_follow_the_columns() {
            assert_eq!(
                table(3).limits(&[limit(2, 500)]),
                [None, Some(Money::from_cents(500))]
            );
        }

        #[test]
        fn equal_to_the_limit_is_not_low() {
            assert!(!is_below(
                Money::from_cents(500),
                Some(Money::from_cents(500))
            ));
        }

        #[test]
        fn warning_text_uses_messages() {
            let warnings = table(14).warnings(&[limit(1, 96_000)]);
            assert_eq!(
                warnings[0].text(date(2026, 12, 8)),
                "Checking drops to $950.00 on 12/11/2026 (in 3 days), below its $960.00 limit"
            );
        }

        mod form {
            use super::*;

            #[test]
            fn prefills_the_current_limit() {
                let form = LowBalanceForm::new(AccountId(1), &[limit(1, 10_050)]);
                assert_eq!(form.limit, Money::from_cents(10_050).to_input_string());
            }

            #[test]
            fn starts_blank_without_a_limit() {
                assert_eq!(LowBalanceForm::new(AccountId(1), &[]).limit, "");
            }

            #[test]
            fn blank_removes_the_limit() {
                let form = LowBalanceForm {
                    account: AccountId(1),
                    limit: "  ".into(),
                };
                assert_eq!(form.to_change(), Ok(LowBalanceChange { limit: None }));
            }

            #[test]
            fn parses_an_amount() {
                let form = LowBalanceForm {
                    account: AccountId(1),
                    limit: "100".into(),
                };
                assert_eq!(
                    form.to_change(),
                    Ok(LowBalanceChange {
                        limit: Some(Money::from_cents(10_000))
                    })
                );
            }

            #[test]
            fn allows_negative() {
                let form = LowBalanceForm {
                    account: AccountId(1),
                    limit: "-50".into(),
                };
                assert_eq!(
                    form.to_change().map(|c| c.limit),
                    Ok(Some(Money::from_cents(-5_000)))
                );
            }

            #[test]
            fn refuses_text() {
                let form = LowBalanceForm {
                    account: AccountId(1),
                    limit: "lots".into(),
                };
                assert_eq!(form.to_change(), Err(LowBalanceFormError));
            }
        }
    }

    #[test]
    fn rows_exist_without_transactions() {
        let built = Lookahead::build(&accounts(), &[], date(2026, 12, 8), 2);
        assert_eq!(built.rows.len(), 3);
    }
}
