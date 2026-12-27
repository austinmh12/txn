//! Everything an interface loads from storage, plus the derived views the
//! Entry page and category dialogs need.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::balances::BalanceSheet;
use crate::budgets::{BudgetBook, BudgetsPanel};
use crate::details::{Details, DetailsView};
use crate::import_profiles::ImportProfile;
use crate::lookahead::{Lookahead, LowBalanceWarning};
use crate::model::{
    Account, AccountId, Budget, Category, CategoryGroup, CategoryId, GroupBudget, LowBalanceLimit,
    Reconciliation, Repeat, RepeatId, Transaction,
};
use crate::money::Money;
use crate::suggest::{self, RepeatSuggestion, SuggestionKey};
use crate::summary::{Month, MonthSummary};

/// All stored data, loaded together after every change.
///
/// Unknown keys are ignored, so JSON written while bills existed (with a
/// `bills` key) still reads.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Categories, alphabetical.
    pub categories: Vec<Category>,
    /// Accounts, alphabetical.
    pub accounts: Vec<Account>,
    /// Transactions, newest first.
    pub transactions: Vec<Transaction>,
    /// Repeats, alphabetical by memo.
    #[serde(default)]
    pub repeats: Vec<Repeat>,
    /// Finished reconciliations, newest statement first.
    #[serde(default)]
    pub reconciliations: Vec<Reconciliation>,
    /// Budget entries, by category name ignoring case, then oldest month
    /// first (see [`budgets`](crate::budgets)).
    #[serde(default)]
    pub budgets: Vec<Budget>,
    /// Category groups with their members, by name ignoring case (see
    /// [`groups`](crate::groups)).
    #[serde(default)]
    pub category_groups: Vec<CategoryGroup>,
    /// Group budget entries, by group name ignoring case, then oldest month
    /// first.
    #[serde(default)]
    pub group_budgets: Vec<GroupBudget>,
    /// Import profiles, by name ignoring case (see
    /// [`import_profiles`](crate::import_profiles)).
    #[serde(default)]
    pub import_profiles: Vec<ImportProfile>,
    /// Low-balance limits, one per account at most, by account name ignoring
    /// case (see [`lookahead`](crate::lookahead)).
    #[serde(default)]
    pub low_balance_limits: Vec<LowBalanceLimit>,
    /// Repeat suggestions the user dismissed (see [`suggest`](crate::suggest)).
    #[serde(default)]
    pub dismissed_suggestions: Vec<SuggestionKey>,
    /// The user's data version ([`Versions::data`](crate::api::Versions::data))
    /// read before loading, so a change racing the load is seen by the next
    /// poll. 0 when absent (an older server).
    #[serde(default)]
    pub data_version: u64,
}

/// How many rows refer to a category, shown when confirming its deletion.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryUsage {
    /// Transactions in the category.
    pub transactions: usize,
    /// Repeats in the category.
    #[serde(default)]
    pub repeats: usize,
}

impl Snapshot {
    /// Monthly payments that could become repeats on `today` (see
    /// [`suggest`](crate::suggest)), without dismissed ones.
    #[must_use]
    pub fn repeat_suggestions(&self, today: NaiveDate) -> Vec<RepeatSuggestion> {
        suggest::suggestions(
            &self.transactions,
            &self.repeats,
            &self.dismissed_suggestions,
            today,
        )
    }

    /// Low-balance warnings for the Lookahead window from `today` through
    /// `today + days`: the first day each tracked account with a limit ends
    /// below it (Summary shows these; Lookahead uses
    /// [`Lookahead::warnings`] on its own table).
    #[must_use]
    pub fn low_balance_warnings(&self, today: NaiveDate, days: u32) -> Vec<LowBalanceWarning> {
        if self.low_balance_limits.is_empty() {
            return Vec::new();
        }
        Lookahead::build(&self.accounts, &self.transactions, today, days)
            .warnings(&self.low_balance_limits)
    }

    /// The protected "Other" category, if loaded.
    #[must_use]
    pub fn other_category(&self) -> Option<&Category> {
        self.categories.iter().find(|c| c.is_other())
    }

    /// The category with `id`, or "Other" when `id` is `None` or unknown.
    /// This is what a form's empty category selection saves as.
    #[must_use]
    pub fn category_or_other(&self, id: Option<CategoryId>) -> Option<&Category> {
        id.and_then(|id| self.categories.iter().find(|c| c.id == id))
            .or_else(|| self.other_category())
    }

    /// How many transactions and repeats use the category.
    #[must_use]
    pub fn category_usage(&self, id: CategoryId) -> CategoryUsage {
        CategoryUsage {
            transactions: self
                .transactions
                .iter()
                .filter(|t| t.category.id == id)
                .count(),
            repeats: self.repeats.iter().filter(|r| r.category.id == id).count(),
        }
    }

    /// The repeat with `id`, if loaded.
    #[must_use]
    pub fn repeat(&self, id: RepeatId) -> Option<&Repeat> {
        self.repeats.iter().find(|r| r.id == id)
    }

    /// The repeat `txn` is an occurrence of, if any (for the edit dialog's
    /// note).
    #[must_use]
    pub fn repeat_of(&self, txn: &Transaction) -> Option<&Repeat> {
        self.repeat(txn.repeat?)
    }

    /// How many of the repeat's transactions deleting it removes: those
    /// dated after `today` that weren't edited on their own.
    #[must_use]
    pub fn repeat_upcoming(&self, id: RepeatId, today: NaiveDate) -> usize {
        self.transactions
            .iter()
            .filter(|t| t.repeat == Some(id) && t.date > today && !t.repeat_edited)
            .count()
    }

    /// The account's latest reconciliation (newest statement date, then
    /// newest saved), if any.
    #[must_use]
    pub fn last_reconciliation(&self, account: AccountId) -> Option<&Reconciliation> {
        self.reconciliations
            .iter()
            .filter(|r| r.account == account)
            .max_by_key(|r| (r.statement_date, r.id))
    }

    /// Transactions dated `date`, newest entry first (Entry page "Today's Transactions").
    #[must_use]
    pub fn transactions_on(&self, date: NaiveDate) -> Vec<&Transaction> {
        let mut rows: Vec<&Transaction> = self
            .transactions
            .iter()
            .filter(|t| t.date == date)
            .collect();
        rows.sort_by_key(|t| std::cmp::Reverse(t.id));
        rows
    }

    /// Transactions dated after `today` and, with `days`, no later than
    /// `today + days`, soonest first, then in entry order (Entry page
    /// "Upcoming Transactions"; `days` is the user's
    /// [`UserSettings::upcoming_days`](crate::UserSettings::upcoming_days)).
    #[must_use]
    pub fn upcoming(&self, today: NaiveDate, days: Option<u32>) -> Vec<&Transaction> {
        let last = days.and_then(|n| today.checked_add_days(chrono::Days::new(u64::from(n))));
        let mut rows: Vec<&Transaction> = self
            .transactions
            .iter()
            .filter(|t| t.date > today && last.is_none_or(|last| t.date <= last))
            .collect();
        rows.sort_by_key(|t| (t.date, t.id));
        rows
    }

    /// Tracked-account balances at the end of `date` (Entry page "Balances").
    #[must_use]
    pub fn balances_on(&self, date: NaiveDate) -> BalanceSheet {
        BalanceSheet::on_date(&self.accounts, &self.transactions, date, false)
    }

    /// Start and end balances of every tracked account over `month`
    /// (Summary page).
    #[must_use]
    pub fn month_summary(&self, month: Month) -> MonthSummary {
        MonthSummary::build(&self.accounts, &self.transactions, month)
    }

    /// The tracked accounts' total month by month up to `today` (Summary
    /// page's Net worth chart).
    #[must_use]
    pub fn net_worth(&self, today: NaiveDate) -> crate::net_worth::NetWorth {
        crate::net_worth::NetWorth::build(&self.accounts, &self.transactions, today)
    }

    /// Income, debit and transfers per category for `month`, its year and
    /// all time up to `today` (Details page), by category or tracked
    /// account (`view`).
    #[must_use]
    pub fn details(&self, month: Month, today: NaiveDate, view: DetailsView) -> Details {
        Details::build(&self.transactions, month, today, view)
    }

    /// The Summary page's Budgets panel for `month`; `None` (hidden) when
    /// no category has a budget that month.
    #[must_use]
    pub fn budgets_panel(&self, month: Month, today: NaiveDate) -> Option<BudgetsPanel> {
        BudgetsPanel::build(self.budget_book(), &self.transactions, month, today)
    }

    /// Category and group budgets with the groups: what the Summary budget
    /// columns and section lines read.
    #[must_use]
    pub fn budget_book(&self) -> BudgetBook<'_> {
        BudgetBook {
            budgets: &self.budgets,
            groups: &self.category_groups,
            group_budgets: &self.group_budgets,
        }
    }
}

/// Sum of the amounts of `transactions` (panel header totals).
#[must_use]
pub fn total(transactions: &[&Transaction]) -> Money {
    transactions.iter().map(|t| t.amount).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{account, category, date, repeat, transaction};

    mod low_balance_warnings {
        use super::*;

        fn data(limit_cents: Option<i64>) -> Snapshot {
            let (checking, payee) = (account(1, "Checking"), account(2, "Payee"));
            let rent = transaction(1, date(2026, 12, 20), "Rent", 5_000, &checking, &payee);
            Snapshot {
                accounts: vec![checking, payee],
                transactions: vec![rent],
                low_balance_limits: limit_cents
                    .map(|cents| LowBalanceLimit {
                        account: AccountId(1),
                        limit: Money::from_cents(cents),
                    })
                    .into_iter()
                    .collect(),
                ..Snapshot::default()
            }
        }

        #[test]
        fn warns_inside_the_window() {
            let warnings = data(Some(0)).low_balance_warnings(date(2026, 12, 18), 14);
            assert_eq!(
                warnings.iter().map(|w| w.date).collect::<Vec<_>>(),
                [date(2026, 12, 20)]
            );
        }

        #[test]
        fn nothing_after_the_window() {
            assert_eq!(
                data(Some(0)).low_balance_warnings(date(2026, 12, 18), 1),
                Vec::new()
            );
        }

        #[test]
        fn nothing_without_limits() {
            assert_eq!(
                data(None).low_balance_warnings(date(2026, 12, 18), 14),
                Vec::new()
            );
        }
    }

    fn snapshot() -> Snapshot {
        let (a, b) = (account(1, "Checking"), account(2, "Grid"));
        let utilities = category(2, "Utilities");
        let t = |id, day, cents| {
            let mut txn = transaction(id, date(2026, 11, day), "x", cents, &a, &b);
            txn.category = utilities.clone();
            txn
        };
        let transactions = vec![
            t(5, 28, 100),
            t(4, 26, 200),
            t(3, 26, 300),
            t(2, 24, 400),
            t(1, 24, 500),
        ];
        Snapshot {
            categories: vec![category(1, "Other"), utilities],
            accounts: vec![a.clone(), b.clone()],
            transactions,
            repeats: Vec::new(),
            reconciliations: Vec::new(),
            budgets: Vec::new(),
            category_groups: Vec::new(),
            group_budgets: Vec::new(),
            import_profiles: Vec::new(),
            low_balance_limits: Vec::new(),
            dismissed_suggestions: Vec::new(),
            data_version: 0,
        }
    }

    /// `snapshot()` where transactions 3 to 5 belong to repeat 1, and 5 was
    /// edited on its own.
    fn with_repeat() -> Snapshot {
        let mut snap = snapshot();
        let mut rent = repeat(1, "Rent", 100, date(2026, 11, 24));
        rent.category = category(2, "Utilities");
        snap.repeats.push(rent);
        for txn in &mut snap.transactions {
            if txn.id.0 >= 3 {
                txn.repeat = Some(RepeatId(1));
            }
            txn.repeat_edited = txn.id.0 == 5;
        }
        snap
    }

    fn ids(rows: &[&Transaction]) -> Vec<i64> {
        rows.iter().map(|t| t.id.0).collect()
    }

    #[test]
    fn other_category_is_the_protected_one() {
        assert_eq!(
            snapshot().other_category().map(|c| c.id),
            Some(CategoryId(1))
        );
    }

    #[test]
    fn other_category_skips_the_protected_start_category() {
        let mut snap = snapshot();
        snap.categories
            .insert(0, category(3, crate::model::START_CATEGORY));
        assert_eq!(snap.other_category().map(|c| c.id), Some(CategoryId(1)));
    }

    #[test]
    fn category_or_other_finds_selected() {
        let snap = snapshot();
        assert_eq!(
            snap.category_or_other(Some(CategoryId(2)))
                .map(|c| c.name.as_str()),
            Some("Utilities")
        );
    }

    #[test]
    fn category_or_other_falls_back_for_none() {
        let snap = snapshot();
        assert_eq!(
            snap.category_or_other(None).map(|c| c.name.as_str()),
            Some("Other")
        );
    }

    #[test]
    fn category_or_other_falls_back_for_unknown_id() {
        let snap = snapshot();
        assert_eq!(
            snap.category_or_other(Some(CategoryId(99))).map(|c| c.id),
            Some(CategoryId(1))
        );
    }

    #[test]
    fn category_usage_counts_transactions() {
        assert_eq!(
            snapshot().category_usage(CategoryId(2)),
            CategoryUsage {
                transactions: 5,
                repeats: 0
            }
        );
    }

    #[test]
    fn category_usage_counts_repeats() {
        assert_eq!(with_repeat().category_usage(CategoryId(2)).repeats, 1);
    }

    #[test]
    fn repeat_of_finds_the_series() {
        let snap = with_repeat();
        let txn = snap.transactions.iter().find(|t| t.id.0 == 3).unwrap();
        assert_eq!(snap.repeat_of(txn).map(|r| r.memo.as_str()), Some("Rent"));
    }

    #[test]
    fn repeat_of_an_unlinked_transaction_is_none() {
        let snap = with_repeat();
        let txn = snap.transactions.iter().find(|t| t.id.0 == 1).unwrap();
        assert_eq!(snap.repeat_of(txn), None);
    }

    #[test]
    fn repeat_upcoming_counts_later_unedited_occurrences() {
        // 3 and 4 are on 11/26, 5 (edited) on 11/28.
        assert_eq!(
            with_repeat().repeat_upcoming(RepeatId(1), date(2026, 11, 24)),
            2
        );
    }

    #[test]
    fn repeat_upcoming_skips_today() {
        assert_eq!(
            with_repeat().repeat_upcoming(RepeatId(1), date(2026, 11, 26)),
            0
        );
    }

    #[test]
    fn transactions_on_lists_newest_entry_first() {
        let snap = snapshot();
        assert_eq!(ids(&snap.transactions_on(date(2026, 11, 24))), [2, 1]);
    }

    #[test]
    fn upcoming_excludes_today_and_lists_soonest_first() {
        let snap = snapshot();
        assert_eq!(ids(&snap.upcoming(date(2026, 11, 24), None)), [3, 4, 5]);
    }

    #[test]
    fn upcoming_stops_after_the_given_days() {
        let snap = snapshot();
        assert_eq!(ids(&snap.upcoming(date(2026, 11, 24), Some(2))), [3, 4]);
    }

    #[test]
    fn upcoming_includes_the_last_day() {
        let snap = snapshot();
        assert_eq!(ids(&snap.upcoming(date(2026, 11, 24), Some(4))), [3, 4, 5]);
    }

    #[test]
    fn upcoming_for_one_day_is_tomorrow_only() {
        let snap = snapshot();
        assert_eq!(ids(&snap.upcoming(date(2026, 11, 25), Some(1))), [3, 4]);
    }

    #[test]
    fn total_sums_amounts() {
        let snap = snapshot();
        assert_eq!(
            total(&snap.transactions_on(date(2026, 11, 26))),
            Money::from_cents(500)
        );
    }

    #[test]
    fn balances_on_includes_transactions_through_date() {
        let snap = snapshot();
        let row = &snap.balances_on(date(2026, 11, 24)).rows[0];
        assert_eq!(row.balances[0], Money::from_cents(-900));
    }

    #[test]
    fn month_summary_covers_tracked_accounts_for_the_month() {
        let summary = snapshot().month_summary(Month::containing(date(2026, 11, 1)));
        assert_eq!(summary.lines[0].movement.end, Money::from_cents(-1_500));
    }

    #[test]
    fn details_total_the_month_by_category() {
        // Every fixture transaction is Checking -> Grid, both tracked: a transfer.
        let details = snapshot().details(
            Month::containing(date(2026, 11, 1)),
            date(2026, 11, 26),
            crate::details::DetailsView::Category,
        );
        assert_eq!(details.transfers.total.month, Money::from_cents(1_500));
    }

    #[test]
    fn snapshot_without_data_version_reads_as_zero() {
        let json = r#"{"categories":[],"accounts":[],"transactions":[]}"#;
        assert_eq!(
            serde_json::from_str::<Snapshot>(json).unwrap().data_version,
            0
        );
    }

    #[test]
    fn serializes_round_trip() {
        let mut snap = with_repeat();
        snap.data_version = 12;
        let json = serde_json::to_string(&snap).unwrap();
        assert_eq!(serde_json::from_str::<Snapshot>(&json).unwrap(), snap);
    }

    mod last_reconciliation {
        use super::*;
        use crate::model::{AccountId, Reconciliation, ReconciliationId};

        fn reconciliation(id: i64, account: i64, day: u32) -> Reconciliation {
            Reconciliation {
                id: ReconciliationId(id),
                account: AccountId(account),
                statement_date: date(2026, 10, day),
                balance: Money::from_cents(100),
            }
        }

        fn reconciled() -> Snapshot {
            let mut snap = snapshot();
            snap.reconciliations = vec![
                reconciliation(3, 2, 31),
                reconciliation(2, 1, 31),
                reconciliation(1, 1, 1),
            ];
            snap
        }

        #[test]
        fn is_the_newest_statement_of_the_account() {
            assert_eq!(
                reconciled()
                    .last_reconciliation(AccountId(1))
                    .map(|r| r.id.0),
                Some(2)
            );
        }

        #[test]
        fn ignores_the_list_order() {
            let mut snap = reconciled();
            snap.reconciliations.reverse();
            assert_eq!(
                snap.last_reconciliation(AccountId(1)).map(|r| r.id.0),
                Some(2)
            );
        }

        #[test]
        fn is_none_for_a_never_reconciled_account() {
            assert_eq!(reconciled().last_reconciliation(AccountId(9)), None);
        }

        #[test]
        fn round_trips_through_json() {
            let snap = reconciled();
            let json = serde_json::to_string(&snap).unwrap();
            assert_eq!(serde_json::from_str::<Snapshot>(&json).unwrap(), snap);
        }
    }

    #[test]
    fn snapshot_with_old_bills_key_still_reads() {
        let json =
            r#"{"categories":[],"accounts":[],"bills":[{"id":1,"memo":"Grid"}],"transactions":[]}"#;
        assert_eq!(
            serde_json::from_str::<Snapshot>(json).unwrap(),
            Snapshot::default()
        );
    }

    #[test]
    fn category_usage_with_old_bills_key_still_reads() {
        let json = r#"{"transactions":2,"bills":1,"repeats":3}"#;
        assert_eq!(
            serde_json::from_str::<CategoryUsage>(json).unwrap(),
            CategoryUsage {
                transactions: 2,
                repeats: 3
            }
        );
    }

    #[test]
    fn snapshot_without_repeats_reads_as_none() {
        let json = r#"{"categories":[],"accounts":[],"transactions":[]}"#;
        assert_eq!(
            serde_json::from_str::<Snapshot>(json)
                .unwrap()
                .repeats
                .len(),
            0
        );
    }

    #[test]
    fn snapshot_without_reconciliations_reads_as_none() {
        let json = r#"{"categories":[],"accounts":[],"transactions":[]}"#;
        assert_eq!(
            serde_json::from_str::<Snapshot>(json)
                .unwrap()
                .reconciliations
                .len(),
            0
        );
    }
}
