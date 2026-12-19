//! Repeat suggestions: spotting a monthly payment (rent, a subscription) in
//! the history and offering to turn it into a repeat with one click.
//!
//! Transactions that aren't part of a repeat are grouped by description
//! ([`description_key`]: trimmed, ignoring case) and amount. A group is
//! suggested when its latest [`MIN_MONTHS`] or more transactions fall in
//! consecutive months, one per month, and the latest is in this month or
//! the one before (so it is still going on). Groups with two in one month
//! (a coffee shop), a blank description, a matching repeat already (same
//! description and amount) or a dismissed [`SuggestionKey`] are skipped.
//! Only transactions dated on or before today count.
//!
//! Accepting a suggestion ([`RepeatSuggestion::accept`]) creates a monthly
//! repeat starting on the first transaction of the run and attaches the
//! run's transactions to it; the repeat's own transactions start after the
//! latest one. Dismissing one stores its [`SuggestionKey`] so it does not
//! come back.

use std::collections::HashMap;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::bulk::description_key;
use crate::model::{
    Repeat, RepeatDraft, Transaction, TransactionDraft, TransactionId, names_match,
};
use crate::money::Money;
use crate::schedule::{Interval, Schedule};
use crate::summary::Month;

/// Fewest consecutive months a description and amount must recur in to be
/// suggested.
pub const MIN_MONTHS: usize = 3;

/// What a dismissed suggestion is remembered by: the description key
/// (trimmed, lower case) and the amount.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SuggestionKey {
    /// [`description_key`] of the description.
    pub memo: String,
    /// The amount.
    pub amount: Money,
}

impl SuggestionKey {
    /// The key of `memo` and `amount` (the memo is trimmed and lower-cased).
    #[must_use]
    pub fn new(memo: &str, amount: Money) -> Self {
        Self {
            memo: description_key(memo),
            amount,
        }
    }

    /// Whether this key is the one of `memo` and `amount`, ignoring case and
    /// surrounding spaces in the description.
    #[must_use]
    pub fn matches(&self, memo: &str, amount: Money) -> bool {
        self.amount == amount && names_match(&self.memo, memo)
    }
}

/// A monthly payment found in the history that could become a repeat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepeatSuggestion {
    /// Description, as on the latest transaction.
    pub memo: String,
    /// The amount every transaction has.
    pub amount: Money,
    /// Category name of the latest transaction.
    pub category: String,
    /// From account name of the latest transaction.
    pub from: String,
    /// To account name of the latest transaction.
    pub to: String,
    /// Date of the first transaction of the run: the repeat's start.
    pub start: NaiveDate,
    /// Date of the latest transaction of the run.
    pub last: NaiveDate,
    /// The run's transactions, oldest first; accepting attaches them.
    pub transactions: Vec<TransactionId>,
}

impl RepeatSuggestion {
    /// What dismissing this suggestion stores.
    #[must_use]
    pub fn key(&self) -> SuggestionKey {
        SuggestionKey::new(&self.memo, self.amount)
    }

    /// How many months in a row it was seen.
    #[must_use]
    pub fn months(&self) -> usize {
        self.transactions.len()
    }

    /// The suggested rule: every month, no end.
    #[must_use]
    pub const fn rule() -> Schedule {
        Schedule {
            every: 1,
            interval: Interval::Month,
            until: None,
        }
    }

    /// The repeat it becomes: the latest transaction's description,
    /// category and accounts, monthly from [`start`](Self::start).
    #[must_use]
    pub fn draft(&self) -> RepeatDraft {
        RepeatDraft {
            transaction: TransactionDraft {
                date: self.start,
                memo: self.memo.clone(),
                amount: self.amount,
                category: self.category.clone(),
                from_account: self.from.clone(),
                to_account: self.to.clone(),
                from_cleared: false,
                to_cleared: false,
            },
            rule: Self::rule(),
        }
    }

    /// The request that turns it into a repeat (`POST /repeats/suggestions`).
    #[must_use]
    pub fn accept(&self) -> AcceptSuggestion {
        AcceptSuggestion {
            repeat: self.draft(),
            transactions: self.transactions.clone(),
        }
    }
}

/// Body of `POST /repeats/suggestions`: the repeat to create and the past
/// transactions to attach to it. Its transactions are generated after the
/// latest attached one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptSuggestion {
    /// The repeat; its date is the start.
    pub repeat: RepeatDraft,
    /// Transactions (not yet in a repeat) that become its past occurrences.
    pub transactions: Vec<TransactionId>,
}

/// The repeat suggestions on `today`, by description ignoring case (see the
/// [module docs](self) for the rules).
#[must_use]
pub fn suggestions(
    transactions: &[Transaction],
    repeats: &[Repeat],
    dismissed: &[SuggestionKey],
    today: NaiveDate,
) -> Vec<RepeatSuggestion> {
    let mut groups: HashMap<SuggestionKey, Vec<&Transaction>> = HashMap::new();
    for txn in transactions {
        if txn.repeat.is_none() && txn.date <= today && !txn.memo.trim().is_empty() {
            groups
                .entry(SuggestionKey::new(&txn.memo, txn.amount))
                .or_default()
                .push(txn);
        }
    }
    let mut found: Vec<RepeatSuggestion> = groups
        .into_iter()
        .filter(|(key, _)| !dismissed.contains(key))
        .filter(|(key, _)| {
            !repeats
                .iter()
                .any(|repeat| key.matches(&repeat.memo, repeat.amount))
        })
        .filter_map(|(_, group)| monthly_run(group, today))
        .collect();
    found.sort_by(|a, b| {
        description_key(&a.memo)
            .cmp(&description_key(&b.memo))
            .then(a.amount.cmp(&b.amount))
    });
    found
}

/// The suggestion for one group, when its latest transactions recur
/// monthly up to this month or the last.
fn monthly_run(mut group: Vec<&Transaction>, today: NaiveDate) -> Option<RepeatSuggestion> {
    group.sort_by_key(|txn| (txn.date, txn.id.0));
    let latest = *group.last()?;
    let this_month = Month::containing(today);
    let latest_month = Month::containing(latest.date);
    if latest_month != this_month && latest_month != this_month.previous() {
        return None;
    }
    let mut run = vec![latest];
    let mut month = latest_month;
    for txn in group.iter().rev().skip(1) {
        let seen = Month::containing(txn.date);
        if seen == month {
            // Twice in a month is not a monthly payment.
            return None;
        }
        if seen != month.previous() {
            break;
        }
        run.push(txn);
        month = seen;
    }
    if run.len() < MIN_MONTHS {
        return None;
    }
    run.reverse();
    let first = run.first()?;
    Some(RepeatSuggestion {
        memo: latest.memo.trim().to_owned(),
        amount: latest.amount,
        category: latest.category.name.clone(),
        from: latest.from.name.clone(),
        to: latest.to.name.clone(),
        start: first.date,
        last: latest.date,
        transactions: run.iter().map(|txn| txn.id).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Account, AccountId, Category, CategoryId, RepeatId};

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn account(id: i64, name: &str) -> Account {
        Account {
            id: AccountId(id),
            name: name.to_owned(),
            tracked: true,
        }
    }

    fn txn(id: i64, date: NaiveDate, memo: &str, cents: i64) -> Transaction {
        Transaction {
            id: TransactionId(id),
            date,
            memo: memo.to_owned(),
            amount: Money::from_cents(cents),
            category: Category {
                id: CategoryId(1),
                name: "Housing".to_owned(),
                is_protected: false,
            },
            from: account(1, "Checking"),
            to: account(2, "Landlord"),
            repeat: None,
            repeat_edited: false,
            from_cleared: false,
            to_cleared: false,
        }
    }

    fn rent(id: i64, month: u32) -> Transaction {
        txn(id, day(2026, month, 1), "Rent", 120_000)
    }

    const TODAY: (i32, u32, u32) = (2026, 12, 10);

    fn today() -> NaiveDate {
        day(TODAY.0, TODAY.1, TODAY.2)
    }

    fn found(transactions: &[Transaction]) -> Vec<RepeatSuggestion> {
        suggestions(transactions, &[], &[], today())
    }

    #[test]
    fn three_consecutive_months_are_suggested() {
        let txns = [rent(1, 10), rent(2, 11), rent(3, 12)];
        let found = found(&txns);
        assert_eq!(found.len(), 1);
        let suggestion = &found[0];
        assert_eq!(suggestion.memo, "Rent");
        assert_eq!(suggestion.start, day(2026, 10, 1));
        assert_eq!(suggestion.last, day(2026, 12, 1));
        assert_eq!(
            suggestion.transactions,
            [TransactionId(1), TransactionId(2), TransactionId(3)]
        );
        assert_eq!(suggestion.from, "Checking");
        assert_eq!(suggestion.to, "Landlord");
        assert_eq!(suggestion.category, "Housing");
    }

    #[test]
    fn two_months_are_not_enough() {
        assert_eq!(
            found(&[rent(1, 11), rent(2, 12)]),
            [] as [RepeatSuggestion; 0]
        );
    }

    #[test]
    fn descriptions_match_ignoring_case_and_spaces() {
        let txns = [
            txn(1, day(2026, 10, 1), "rent", 120_000),
            txn(2, day(2026, 11, 1), " RENT ", 120_000),
            txn(3, day(2026, 12, 1), "Rent", 120_000),
        ];
        let found = found(&txns);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].memo, "Rent", "the latest description is used");
    }

    #[test]
    fn a_different_amount_is_a_different_group() {
        let txns = [
            rent(1, 10),
            txn(2, day(2026, 11, 1), "Rent", 125_000),
            rent(3, 12),
        ];
        assert_eq!(found(&txns), [] as [RepeatSuggestion; 0]);
    }

    #[test]
    fn transactions_in_a_repeat_are_skipped() {
        let mut txns = [rent(1, 10), rent(2, 11), rent(3, 12)];
        txns[0].repeat = Some(RepeatId(9));
        assert_eq!(found(&txns), [] as [RepeatSuggestion; 0]);
    }

    #[test]
    fn twice_in_one_month_is_not_monthly() {
        let txns = [
            rent(1, 10),
            rent(2, 11),
            txn(3, day(2026, 11, 20), "Rent", 120_000),
            rent(4, 12),
        ];
        assert_eq!(found(&txns), [] as [RepeatSuggestion; 0]);
    }

    #[test]
    fn only_the_latest_run_of_months_counts() {
        let txns = [
            rent(1, 3),
            rent(2, 4),
            rent(3, 5),
            rent(4, 9),
            rent(5, 10),
            rent(6, 11),
        ];
        let found = found(&txns);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].start, day(2026, 9, 1));
        assert_eq!(found[0].months(), 3);
    }

    #[test]
    fn a_run_that_stopped_is_not_suggested() {
        assert_eq!(
            found(&[rent(1, 7), rent(2, 8), rent(3, 9), rent(4, 10)]),
            [] as [RepeatSuggestion; 0]
        );
    }

    #[test]
    fn future_transactions_are_ignored() {
        let txns = [
            rent(1, 10),
            rent(2, 11),
            txn(3, day(2027, 1, 1), "Rent", 120_000),
        ];
        assert_eq!(found(&txns), [] as [RepeatSuggestion; 0]);
    }

    #[test]
    fn blank_descriptions_are_skipped() {
        let txns = [
            txn(1, day(2026, 10, 1), " ", 500),
            txn(2, day(2026, 11, 1), "", 500),
            txn(3, day(2026, 12, 1), "", 500),
        ];
        assert_eq!(found(&txns), [] as [RepeatSuggestion; 0]);
    }

    #[test]
    fn dismissed_keys_are_skipped() {
        let txns = [rent(1, 10), rent(2, 11), rent(3, 12)];
        let dismissed = [SuggestionKey::new(" RENT", Money::from_cents(120_000))];
        assert_eq!(
            suggestions(&txns, &[], &dismissed, today()),
            [] as [RepeatSuggestion; 0]
        );
    }

    #[test]
    fn a_matching_repeat_hides_the_suggestion() {
        let txns = [rent(1, 10), rent(2, 11), rent(3, 12)];
        let repeat = Repeat {
            id: RepeatId(1),
            memo: "rent".to_owned(),
            amount: Money::from_cents(120_000),
            category: txns[0].category.clone(),
            from: txns[0].from.clone(),
            to: txns[0].to.clone(),
            start: day(2027, 1, 1),
            rule: RepeatSuggestion::rule(),
            generated_through: day(2027, 12, 1),
        };
        assert_eq!(
            suggestions(&txns, &[repeat], &[], today()),
            [] as [RepeatSuggestion; 0]
        );
    }

    #[test]
    fn suggestions_are_sorted_by_description() {
        let mut txns = vec![rent(1, 10), rent(2, 11), rent(3, 12)];
        for (i, month) in [10, 11, 12].into_iter().enumerate() {
            txns.push(txn(
                10 + i64::try_from(i).unwrap(),
                day(2026, month, 5),
                "Gym",
                4_000,
            ));
        }
        let memos: Vec<String> = found(&txns).into_iter().map(|s| s.memo).collect();
        assert_eq!(memos, ["Gym", "Rent"]);
    }

    #[test]
    fn accept_creates_a_monthly_repeat_from_the_start() {
        let txns = [rent(1, 10), rent(2, 11), rent(3, 12)];
        let accept = found(&txns)[0].accept();
        assert_eq!(accept.repeat.transaction.date, day(2026, 10, 1));
        assert_eq!(accept.repeat.rule, RepeatSuggestion::rule());
        assert_eq!(accept.repeat.transaction.from_account, "Checking");
        assert_eq!(accept.transactions.len(), 3);
    }

    #[test]
    fn key_matches_ignoring_case() {
        let key = SuggestionKey::new("  Netflix ", Money::from_cents(1_599));
        assert_eq!(key.memo, "netflix");
        assert!(key.matches("NETFLIX", Money::from_cents(1_599)));
        assert!(!key.matches("NETFLIX", Money::from_cents(1_600)));
    }
}
