//! Month summary: each tracked account's balance at the start and end of a
//! month, for the Summary page.

use std::fmt;
use std::ops::RangeInclusive;

use chrono::{Datelike, Months, NaiveDate};

use crate::balances::{BalanceRow, BalanceSheet};
use crate::model::{Account, Transaction};
use crate::money::{Money, Tone};

/// A calendar month of a particular year, e.g. November 2026.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Month {
    /// Always the first day of the month.
    first: NaiveDate,
}

impl Month {
    /// The month `number` (1 = January) of `year`, or `None` if out of range.
    #[must_use]
    pub fn new(year: i32, number: u32) -> Option<Self> {
        NaiveDate::from_ymd_opt(year, number, 1).map(|first| Self { first })
    }

    /// The month `date` falls in.
    #[must_use]
    pub fn containing(date: NaiveDate) -> Self {
        Self {
            first: date.with_day(1).unwrap_or(date),
        }
    }

    /// Reads `YYYY-MM` (as produced by HTML month inputs) or `M/YYYY`.
    ///
    /// ```
    /// # use txn_core::Month;
    /// assert_eq!(Month::parse("2026-11"), Month::new(2026, 11));
    /// assert_eq!(Month::parse("11/2026"), Month::new(2026, 11));
    /// ```
    #[must_use]
    pub fn parse(input: &str) -> Option<Self> {
        let input = input.trim();
        let (year, number) = if let Some((year, number)) = input.split_once('-') {
            (year, number)
        } else {
            let (number, year) = input.split_once('/')?;
            (year, number)
        };
        let all_digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        if !all_digits(year) || !all_digits(number) {
            return None;
        }
        Self::new(year.parse().ok()?, number.parse().ok()?)
    }

    /// The year, e.g. 2026.
    #[must_use]
    pub fn year(self) -> i32 {
        self.first.year()
    }

    /// The month number, 1 (January) to 12 (December).
    #[must_use]
    pub fn number(self) -> u32 {
        self.first.month()
    }

    /// The first day of the month.
    #[must_use]
    pub fn first_day(self) -> NaiveDate {
        self.first
    }

    /// The last day of the month.
    #[must_use]
    pub fn last_day(self) -> NaiveDate {
        self.first
            .checked_add_months(Months::new(1))
            .and_then(|next| next.pred_opt())
            .unwrap_or(NaiveDate::MAX)
    }

    /// The following month (unchanged at the end of the supported range).
    #[must_use]
    pub fn next(self) -> Self {
        self.shifted(|d| d.checked_add_months(Months::new(1)))
    }

    /// The preceding month (unchanged at the start of the supported range).
    #[must_use]
    pub fn previous(self) -> Self {
        self.shifted(|d| d.checked_sub_months(Months::new(1)))
    }

    /// The same month `years` years later (earlier when negative), keeping
    /// the month when the result would be out of range.
    #[must_use]
    pub fn add_years(self, years: i32) -> Self {
        Self::new(self.year().saturating_add(years), self.number()).unwrap_or(self)
    }

    /// The value of an HTML `<input type="month">`, e.g. `2026-01`.
    #[must_use]
    pub fn input_value(self) -> String {
        self.first.format("%Y-%m").to_string()
    }

    /// The month's English name, e.g. "November".
    #[must_use]
    pub fn name(self) -> &'static str {
        MONTH_NAMES[self.first.month0() as usize]
    }

    fn shifted(self, step: impl FnOnce(NaiveDate) -> Option<NaiveDate>) -> Self {
        step(self.first).map_or(self, |first| Self { first })
    }
}

/// English month names, January first.
pub const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

impl fmt::Display for Month {
    /// "November 2026".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.name(), self.year())
    }
}

/// A balance at the start and end of a month.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Movement {
    /// Balance before the first day of the month.
    pub start: Money,
    /// Balance at the end of the last day of the month.
    pub end: Money,
}

impl Movement {
    /// How much the balance changed over the month.
    #[must_use]
    pub fn change(self) -> Money {
        self.end - self.start
    }

    /// Direction of the change: positive (up), negative (down) or zero
    /// (unchanged). Interfaces colour the end balance green, red or yellow.
    #[must_use]
    pub fn tone(self) -> Tone {
        self.change().tone()
    }
}

/// One account's row of a [`MonthSummary`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryLine {
    /// The account.
    pub account: Account,
    /// Its start and end balances.
    pub movement: Movement,
}

/// Start and end balances of every tracked account over one month.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonthSummary {
    /// The month summarised.
    pub month: Month,
    /// One line per tracked account, in the order the accounts were given.
    pub lines: Vec<SummaryLine>,
    /// Sum of all lines.
    pub total: Movement,
}

impl MonthSummary {
    /// Builds the summary of `month` from all transactions.
    ///
    /// Transactions dated in the future are included, so a future month
    /// shows projected balances.
    #[must_use]
    pub fn build(accounts: &[Account], transactions: &[Transaction], month: Month) -> Self {
        let end = BalanceSheet::on_date(accounts, transactions, month.last_day(), false);
        let start = month
            .first_day()
            .pred_opt()
            .map(|day| BalanceSheet::on_date(accounts, transactions, day, false));
        let end_row = end.rows.first();
        let start_row = start.as_ref().and_then(|s| s.rows.first());
        let balance = |row: Option<&BalanceRow>, i: usize| {
            row.and_then(|r| r.balances.get(i))
                .copied()
                .unwrap_or_default()
        };
        let lines = end
            .accounts
            .iter()
            .enumerate()
            .map(|(i, account)| SummaryLine {
                account: account.clone(),
                movement: Movement {
                    start: balance(start_row, i),
                    end: balance(end_row, i),
                },
            })
            .collect();
        Self {
            month,
            lines,
            total: Movement {
                start: start_row.map(|r| r.total).unwrap_or_default(),
                end: end_row.map(|r| r.total).unwrap_or_default(),
            },
        }
    }
}

/// Years a month picker should offer: from the earliest to the latest of
/// the transactions' years and `today`'s year.
#[must_use]
pub fn picker_years(transactions: &[Transaction], today: NaiveDate) -> RangeInclusive<i32> {
    let years = transactions.iter().map(|t| t.date.year());
    let first = years
        .clone()
        .min()
        .unwrap_or(today.year())
        .min(today.year());
    let last = years.max().unwrap_or(today.year()).max(today.year());
    first..=last
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{account, date, transaction};

    fn month(year: i32, number: u32) -> Month {
        Month::new(year, number).unwrap()
    }

    mod month {
        use super::*;

        #[test]
        fn new_rejects_month_thirteen() {
            assert_eq!(Month::new(2026, 13), None);
        }

        #[test]
        fn containing_finds_month_of_date() {
            assert_eq!(Month::containing(date(2026, 11, 25)), month(2026, 11));
        }

        #[test]
        fn first_day_is_the_first() {
            assert_eq!(month(2026, 11).first_day(), date(2026, 11, 1));
        }

        #[test]
        fn last_day_of_november_is_the_thirtieth() {
            assert_eq!(month(2026, 11).last_day(), date(2026, 11, 30));
        }

        #[test]
        fn last_day_of_leap_february_is_the_twenty_ninth() {
            assert_eq!(month(2028, 2).last_day(), date(2028, 2, 29));
        }

        #[test]
        fn next_of_december_is_january_of_next_year() {
            assert_eq!(month(2026, 12).next(), month(2027, 1));
        }

        #[test]
        fn previous_of_january_is_december_of_last_year() {
            assert_eq!(month(2026, 1).previous(), month(2025, 12));
        }

        #[test]
        fn add_years_keeps_the_month() {
            assert_eq!(month(2026, 3).add_years(-2), month(2024, 3));
        }

        #[test]
        fn displays_name_and_year() {
            assert_eq!(month(2026, 11).to_string(), "November 2026");
        }

        #[test]
        fn input_value_pads_the_month() {
            assert_eq!(month(2026, 1).input_value(), "2026-01");
        }

        #[test]
        fn parses_iso_month() {
            assert_eq!(Month::parse("2026-01"), Some(month(2026, 1)));
        }

        #[test]
        fn parses_us_month_without_leading_zero() {
            assert_eq!(Month::parse(" 1/2026 "), Some(month(2026, 1)));
        }

        #[test]
        fn parse_round_trips_input_value() {
            assert_eq!(
                Month::parse(&month(2026, 9).input_value()),
                Some(month(2026, 9))
            );
        }

        #[test]
        fn parse_rejects_month_thirteen() {
            assert_eq!(Month::parse("2026-13"), None);
        }

        #[test]
        fn parse_rejects_text() {
            assert_eq!(Month::parse("November"), None);
        }

        #[test]
        fn parse_rejects_empty_input() {
            assert_eq!(Month::parse(""), None);
        }
    }

    mod movement {
        use super::*;

        fn movement(start: i64, end: i64) -> Movement {
            Movement {
                start: Money::from_cents(start),
                end: Money::from_cents(end),
            }
        }

        #[test]
        fn change_is_end_minus_start() {
            assert_eq!(movement(-500, 200).change(), Money::from_cents(700));
        }

        #[test]
        fn rising_balance_is_positive() {
            assert_eq!(movement(100, 200).tone(), Tone::Positive);
        }

        #[test]
        fn falling_balance_is_negative() {
            assert_eq!(movement(-100, -200).tone(), Tone::Negative);
        }

        #[test]
        fn unchanged_balance_is_zero() {
            assert_eq!(movement(300, 300).tone(), Tone::Zero);
        }
    }

    mod month_summary {
        use super::*;

        fn accounts() -> Vec<Account> {
            let mut employer = account(3, "Employer");
            employer.tracked = false;
            vec![
                account(1, "Empower Checking"),
                account(2, "Chase Credit Card"),
                employer,
            ]
        }

        /// Oct 31 paycheck, Nov 1 and Nov 30 card spends, Dec 1 card payment.
        fn transactions() -> Vec<Transaction> {
            let a = accounts();
            let (checking, card, employer) = (&a[0], &a[1], &a[2]);
            vec![
                transaction(1, date(2026, 10, 31), "Pay", 100_000, employer, checking),
                transaction(2, date(2026, 11, 1), "Food", 2_000, card, employer),
                transaction(3, date(2026, 11, 30), "Gas", 3_000, card, employer),
                transaction(4, date(2026, 12, 1), "Pay card", 5_000, checking, card),
            ]
        }

        fn november() -> MonthSummary {
            MonthSummary::build(&accounts(), &transactions(), month(2026, 11))
        }

        fn cents(summary: &MonthSummary) -> Vec<(i64, i64)> {
            summary
                .lines
                .iter()
                .map(|l| (l.movement.start.cents(), l.movement.end.cents()))
                .collect()
        }

        #[test]
        fn lists_tracked_accounts_only_in_given_order() {
            let names: Vec<_> = november()
                .lines
                .into_iter()
                .map(|l| l.account.name)
                .collect();
            assert_eq!(names, ["Empower Checking", "Chase Credit Card"]);
        }

        #[test]
        fn start_includes_last_day_of_previous_month_and_end_includes_last_day() {
            assert_eq!(cents(&november()), [(100_000, 100_000), (0, -5_000)]);
        }

        #[test]
        fn total_sums_tracked_starts_and_ends() {
            assert_eq!(
                november().total,
                Movement {
                    start: Money::from_cents(100_000),
                    end: Money::from_cents(95_000)
                }
            );
        }

        #[test]
        fn month_before_any_transaction_is_all_zero() {
            let summary = MonthSummary::build(&accounts(), &transactions(), month(2025, 1));
            assert_eq!(cents(&summary), [(0, 0), (0, 0)]);
        }

        #[test]
        fn future_month_includes_scheduled_transactions() {
            let summary = MonthSummary::build(&accounts(), &transactions(), month(2026, 12));
            assert_eq!(cents(&summary), [(100_000, 95_000), (-5_000, 0)]);
        }

        #[test]
        fn remembers_its_month() {
            assert_eq!(november().month, month(2026, 11));
        }
    }

    mod picker_years {
        use super::*;

        fn txn_on(day: NaiveDate) -> Transaction {
            let (a, b) = (account(1, "A"), account(2, "B"));
            transaction(1, day, "x", 1, &a, &b)
        }

        #[test]
        fn is_todays_year_without_transactions() {
            assert_eq!(picker_years(&[], date(2026, 11, 25)), 2026..=2026);
        }

        #[test]
        fn spans_earliest_to_latest_transaction() {
            let txns = [txn_on(date(2023, 5, 1)), txn_on(date(2028, 1, 1))];
            assert_eq!(picker_years(&txns, date(2026, 11, 25)), 2023..=2028);
        }

        #[test]
        fn extends_to_today() {
            let txns = [txn_on(date(2020, 5, 1))];
            assert_eq!(picker_years(&txns, date(2026, 11, 25)), 2020..=2026);
        }
    }
}
