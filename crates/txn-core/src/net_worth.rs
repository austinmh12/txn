//! The Summary page's Net worth chart: the total of the tracked accounts at
//! the end of each month, for up to the last [`NET_WORTH_MONTHS`] months.
//!
//! The current month's point is taken today, so transactions scheduled for
//! later in the month (repeats) are not counted yet. Past months use their
//! last day. The chart starts at the month of the first transaction when
//! that is more recent.

use std::collections::HashSet;

use chrono::{Months, NaiveDate};

use crate::chart::Axis;
use crate::messages;
use crate::model::{Account, AccountId, Transaction};
use crate::money::Money;
use crate::summary::Month;

/// Most months charted (two years, including the current month).
pub const NET_WORTH_MONTHS: u32 = 24;

/// Most x-axis labels the interfaces draw.
pub const NET_WORTH_LABELS: usize = 6;

/// One month on the chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetWorthPoint {
    /// The month.
    pub month: Month,
    /// The day the total is taken: the month's last day, or today for the
    /// current month.
    pub taken: NaiveDate,
    /// Sum of the tracked accounts' balances at the end of `taken`.
    pub total: Money,
}

/// The tracked accounts' total month by month, oldest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetWorth {
    /// One point per month, oldest first; empty when there are no tracked
    /// accounts or no transactions.
    pub points: Vec<NetWorthPoint>,
    /// The day the chart was built for.
    pub today: NaiveDate,
}

impl NetWorth {
    /// Builds the chart for `today` from every transaction.
    #[must_use]
    pub fn build(accounts: &[Account], transactions: &[Transaction], today: NaiveDate) -> Self {
        let tracked: HashSet<AccountId> = accounts
            .iter()
            .filter(|a| a.tracked)
            .map(|a| a.id)
            .collect();
        let Some(first_date) = transactions.iter().map(|t| t.date).min() else {
            return Self::empty(today);
        };
        if tracked.is_empty() {
            return Self::empty(today);
        }
        let current = Month::containing(today);
        let earliest = today
            .checked_sub_months(Months::new(NET_WORTH_MONTHS - 1))
            .map_or(current, Month::containing);
        let start = earliest.max(Month::containing(first_date).min(current));

        let mut by_date: Vec<&Transaction> = transactions.iter().collect();
        by_date.sort_by_key(|t| t.date);
        let mut pending = by_date.into_iter().peekable();
        let mut total = Money::ZERO;
        let mut points = Vec::new();
        let mut month = start;
        loop {
            let taken = month.last_day().min(today);
            while let Some(txn) = pending.next_if(|t| t.date <= taken) {
                if tracked.contains(&txn.to.id) {
                    total += txn.amount;
                }
                if tracked.contains(&txn.from.id) {
                    total -= txn.amount;
                }
            }
            points.push(NetWorthPoint {
                month,
                taken,
                total,
            });
            if month >= current || month.next() == month {
                break;
            }
            month = month.next();
        }
        Self { points, today }
    }

    fn empty(today: NaiveDate) -> Self {
        Self {
            points: Vec::new(),
            today,
        }
    }

    /// Whether there is nothing to chart (the interfaces show
    /// [`crate::empty::net_worth`] instead).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// The totals, oldest first.
    #[must_use]
    pub fn totals(&self) -> Vec<Money> {
        self.points.iter().map(|p| p.total).collect()
    }

    /// A y axis covering every total.
    #[must_use]
    pub fn axis(&self) -> Axis {
        Axis::fit(self.points.iter().map(|p| p.total))
    }

    /// The panel heading: `"Net worth · Jan 2025 – Dec 2026"`, or just
    /// `"Net worth"` when empty.
    #[must_use]
    pub fn title(&self) -> String {
        match (self.points.first(), self.points.last()) {
            (Some(first), Some(last)) => messages::net_worth_title(first.month, last.month),
            _ => messages::NET_WORTH_TITLE.to_owned(),
        }
    }

    /// The line under the heading: `"$12,345.67 now · ▲ $2,000.00 since Jan
    /// 2025"`; `None` when empty.
    #[must_use]
    pub fn line(&self) -> Option<String> {
        let last = self.points.last()?;
        let since = self
            .points
            .first()
            .filter(|_| self.points.len() > 1)
            .map(|first| (first.month, first.total));
        Some(messages::net_worth_line(last.total, since))
    }

    /// Hover text of point `index` (see [`messages::net_worth_point`]).
    #[must_use]
    pub fn hover(&self, index: usize) -> Option<String> {
        let point = self.points.get(index)?;
        let previous = index
            .checked_sub(1)
            .and_then(|i| self.points.get(i))
            .map(|p| (p.month, p.total));
        Some(messages::net_worth_point(
            point.month,
            point.taken,
            point.total,
            self.today,
            previous,
        ))
    }

    /// Label of point `index` on the x axis: `"Jan 2026"`.
    #[must_use]
    pub fn label(&self, index: usize) -> Option<String> {
        self.points
            .get(index)
            .map(|p| messages::net_worth_month(p.month))
    }

    /// Which points get an x-axis label, at most `max` of them, spread
    /// evenly and always including the first and the last: `(index,
    /// label)`, oldest first.
    #[must_use]
    pub fn x_labels(&self, max: usize) -> Vec<(usize, String)> {
        let count = self.points.len();
        let max = max.max(1);
        let indices: Vec<usize> = if count <= max {
            (0..count).collect()
        } else if max == 1 {
            vec![count - 1]
        } else {
            let mut indices: Vec<usize> = (0..max)
                .map(|i| (i * (count - 1) + (max - 1) / 2) / (max - 1))
                .collect();
            indices.dedup();
            indices
        };
        indices
            .into_iter()
            .filter_map(|i| Some((i, self.label(i)?)))
            .collect()
    }

    /// The point nearest to `fraction` (0.0 = the first, 1.0 = the last)
    /// of the plot's width, for hovering; `None` when empty.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a fraction of at most 24 points"
    )]
    pub fn index_at(&self, fraction: f64) -> Option<usize> {
        let last = self.points.len().checked_sub(1)?;
        let position = (fraction.clamp(0.0, 1.0) * last as f64).round() as usize;
        Some(position.min(last))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{account, date, transaction};

    fn month(year: i32, number: u32) -> Month {
        Month::new(year, number).unwrap()
    }

    fn opening() -> Account {
        Account {
            tracked: false,
            ..account(9, "Opening")
        }
    }

    fn sample() -> Vec<Transaction> {
        let checking = account(1, "Checking");
        let card = account(2, "Card");
        let shop = Account {
            tracked: false,
            ..account(3, "Shop")
        };
        vec![
            transaction(
                1,
                date(2026, 10, 1),
                "Start",
                100_000,
                &opening(),
                &checking,
            ),
            transaction(2, date(2026, 11, 5), "Shoes", 20_000, &card, &shop),
            transaction(3, date(2026, 11, 20), "Pay card", 20_000, &checking, &card),
            transaction(4, date(2026, 12, 10), "Food", 5_000, &checking, &shop),
            transaction(5, date(2026, 12, 25), "Later", 7_000, &checking, &shop),
        ]
    }

    fn accounts() -> Vec<Account> {
        vec![account(1, "Checking"), account(2, "Card"), opening()]
    }

    fn built() -> NetWorth {
        NetWorth::build(&accounts(), &sample(), date(2026, 12, 19))
    }

    #[test]
    fn starts_at_the_month_of_the_first_transaction() {
        assert_eq!(
            built().points.first().map(|p| p.month),
            Some(month(2026, 10))
        );
    }

    #[test]
    fn one_point_per_month_through_the_current_month() {
        assert_eq!(
            built().points.iter().map(|p| p.month).collect::<Vec<_>>(),
            [month(2026, 10), month(2026, 11), month(2026, 12)]
        );
    }

    #[test]
    fn totals_are_tracked_balances_at_month_end() {
        assert_eq!(
            built().totals(),
            [100_000, 80_000, 75_000].map(Money::from_cents)
        );
    }

    #[test]
    fn current_month_is_taken_today_without_later_transactions() {
        let last = *built().points.last().unwrap();
        assert_eq!(
            (last.taken, last.total),
            (date(2026, 12, 19), Money::from_cents(75_000))
        );
    }

    #[test]
    fn past_months_are_taken_on_their_last_day() {
        assert_eq!(built().points[1].taken, date(2026, 11, 30));
    }

    #[test]
    fn keeps_at_most_two_years() {
        let checking = account(1, "Checking");
        let txns = vec![transaction(
            1,
            date(2020, 1, 1),
            "Old",
            1_000,
            &opening(),
            &checking,
        )];
        let worth = NetWorth::build(&accounts(), &txns, date(2026, 12, 19));
        assert_eq!(
            (
                worth.points.len(),
                worth.points[0].month,
                worth.points[0].total
            ),
            (24, month(2025, 1), Money::from_cents(1_000))
        );
    }

    #[test]
    fn is_empty_without_transactions() {
        assert!(NetWorth::build(&accounts(), &[], date(2026, 12, 19)).is_empty());
    }

    #[test]
    fn is_empty_without_tracked_accounts() {
        assert!(NetWorth::build(&[opening()], &sample(), date(2026, 12, 19)).is_empty());
    }

    #[test]
    fn only_future_transactions_chart_this_month_at_zero() {
        let checking = account(1, "Checking");
        let txns = vec![transaction(
            1,
            date(2027, 3, 1),
            "Later",
            1_000,
            &opening(),
            &checking,
        )];
        let worth = NetWorth::build(&accounts(), &txns, date(2026, 12, 19));
        assert_eq!(
            worth.points,
            [NetWorthPoint {
                month: month(2026, 12),
                taken: date(2026, 12, 19),
                total: Money::ZERO
            }]
        );
    }

    #[test]
    fn title_spans_the_months() {
        assert_eq!(built().title(), "Net worth · Oct 2026 – Dec 2026");
    }

    #[test]
    fn empty_title_is_just_net_worth() {
        assert_eq!(
            NetWorth::build(&accounts(), &[], date(2026, 12, 19)).title(),
            "Net worth"
        );
    }

    #[test]
    fn line_compares_now_with_the_first_month() {
        assert_eq!(
            built().line().as_deref(),
            Some("$750.00 now · ▼ $250.00 since Oct 2026")
        );
    }

    #[test]
    fn hover_of_a_past_month_compares_with_the_month_before() {
        assert_eq!(
            built().hover(1).as_deref(),
            Some("End of Nov 2026: $800.00 · ▼ $200.00 vs Oct 2026")
        );
    }

    #[test]
    fn hover_of_the_current_month_says_today() {
        assert_eq!(
            built().hover(2).as_deref(),
            Some("Today (12/19/2026): $750.00 · ▼ $50.00 vs Nov 2026")
        );
    }

    #[test]
    fn hover_past_the_end_is_none() {
        assert_eq!(built().hover(3), None);
    }

    #[test]
    fn x_labels_list_every_month_when_they_fit() {
        assert_eq!(
            built().x_labels(6),
            [
                (0, "Oct 2026".to_owned()),
                (1, "Nov 2026".to_owned()),
                (2, "Dec 2026".to_owned())
            ]
        );
    }

    #[test]
    fn x_labels_spread_out_and_keep_both_ends() {
        let checking = account(1, "Checking");
        let txns = vec![transaction(
            1,
            date(2020, 1, 1),
            "Old",
            1_000,
            &opening(),
            &checking,
        )];
        let worth = NetWorth::build(&accounts(), &txns, date(2026, 12, 19));
        let indices: Vec<usize> = worth.x_labels(6).into_iter().map(|(i, _)| i).collect();
        assert_eq!(indices, [0, 5, 9, 14, 18, 23]);
    }

    #[test]
    fn index_at_picks_the_nearest_point() {
        assert_eq!(
            [0.0, 0.3, 0.8, 1.5].map(|f| built().index_at(f)),
            [Some(0), Some(1), Some(2), Some(2)]
        );
    }
}
