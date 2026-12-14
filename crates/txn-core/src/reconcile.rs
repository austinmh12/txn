//! Reconciling an account against a bank statement: the state behind the
//! Reconcile dialog, shared by every interface.
//!
//! Step 1 is a [`ReconcileForm`] (account, statement date and balance).
//! [`ReconcileForm::start`] turns it into a [`Reconcile`], step 2: the
//! account's uncleared transactions up to the statement date, each with a
//! tick, and a live difference between the statement and the cleared
//! balance. Finish is allowed at a difference of zero and sends
//! [`Reconcile::to_request`].
//!
//! Balances use the app's sign: money into the account is positive, money
//! out negative, so a credit card you owe on is negative.

use std::collections::BTreeSet;

use chrono::NaiveDate;

use crate::api::ReconcileRequest;
use crate::dates::{format_date, parse_date};
use crate::matching::find_by_name;
use crate::messages;
use crate::model::{Account, AccountId, TransactionId};
use crate::money::Money;
use crate::snapshot::Snapshot;

/// Why a [`ReconcileForm`] can't start reconciling.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReconcileFormError {
    /// No account was entered.
    #[error("{}", messages::RECONCILE_NO_ACCOUNT)]
    NoAccount,
    /// The account name matches no account.
    #[error("{}", messages::no_such_account(.0))]
    UnknownAccount(String),
    /// The statement date can't be read.
    #[error("{}", messages::RECONCILE_BAD_DATE)]
    BadDate,
    /// The statement balance can't be read.
    #[error("{}", messages::RECONCILE_BAD_BALANCE)]
    BadBalance,
}

/// Step 1 of the Reconcile dialog: the text inputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconcileForm {
    /// Account name as typed (autocompleted like other account inputs).
    pub account: String,
    /// Statement date as typed (`M/D/YYYY` or `YYYY-MM-DD`).
    pub statement_date: String,
    /// Statement balance as typed, signed as the app shows balances.
    pub statement_balance: String,
}

impl ReconcileForm {
    /// A blank form dated `today`.
    #[must_use]
    pub fn new(today: NaiveDate) -> Self {
        Self {
            account: String::new(),
            statement_date: format_date(today),
            statement_balance: String::new(),
        }
    }

    /// The account the typed name matches, ignoring case.
    #[must_use]
    pub fn find_account<'a>(&self, snapshot: &'a Snapshot) -> Option<&'a Account> {
        find_by_name(&snapshot.accounts, &self.account)
    }

    /// The line under the account input: `Last reconciled 10/31/2026 at
    /// $1,234.56`, or [`messages::NEVER_RECONCILED`]. `None` while the
    /// name matches no account.
    #[must_use]
    pub fn last_reconciled(&self, snapshot: &Snapshot) -> Option<String> {
        let account = self.find_account(snapshot)?;
        Some(snapshot.last_reconciliation(account.id).map_or_else(
            || messages::NEVER_RECONCILED.to_owned(),
            messages::last_reconciled,
        ))
    }

    /// Step 2: the account's uncleared transactions up to the statement
    /// date.
    ///
    /// # Errors
    ///
    /// [`ReconcileFormError`] for a blank or unknown account, or a date or
    /// balance that can't be read.
    pub fn start(&self, snapshot: &Snapshot) -> Result<Reconcile, ReconcileFormError> {
        if self.account.trim().is_empty() {
            return Err(ReconcileFormError::NoAccount);
        }
        let account = self
            .find_account(snapshot)
            .ok_or_else(|| ReconcileFormError::UnknownAccount(self.account.trim().to_owned()))?;
        let date = parse_date(&self.statement_date).ok_or(ReconcileFormError::BadDate)?;
        let balance =
            Money::parse(&self.statement_balance).map_err(|_| ReconcileFormError::BadBalance)?;
        Reconcile::start(snapshot, account.id, date, balance)
            .ok_or_else(|| ReconcileFormError::UnknownAccount(self.account.trim().to_owned()))
    }
}

/// One transaction listed for ticking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconcileRow {
    /// The transaction.
    pub id: TransactionId,
    /// Its date.
    pub date: NaiveDate,
    /// Its description.
    pub memo: String,
    /// The account on its other side.
    pub other_account: String,
    /// How it moves the reconciled account: positive in, negative out.
    pub amount: Money,
}

/// Step 2 of the Reconcile dialog: the uncleared transactions of one
/// account up to the statement date, and which are ticked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reconcile {
    account: Account,
    statement_date: NaiveDate,
    statement_balance: Money,
    rows: Vec<ReconcileRow>,
    cleared_so_far: Money,
    ticked: BTreeSet<TransactionId>,
}

impl Reconcile {
    /// Lists `account`'s transactions dated on or before `statement_date`
    /// whose side for the account isn't cleared yet, oldest first, with
    /// nothing ticked. `None` when the account isn't in `snapshot`.
    #[must_use]
    pub fn start(
        snapshot: &Snapshot,
        account: AccountId,
        statement_date: NaiveDate,
        statement_balance: Money,
    ) -> Option<Self> {
        let account = snapshot.accounts.iter().find(|a| a.id == account)?.clone();
        let mut reconcile = Self {
            account,
            statement_date,
            statement_balance,
            rows: Vec::new(),
            cleared_so_far: Money::ZERO,
            ticked: BTreeSet::new(),
        };
        reconcile.refresh(snapshot);
        Some(reconcile)
    }

    /// Reloads the list after a sync, keeping the ticks of rows still
    /// listed. A transaction cleared elsewhere meanwhile drops out of the
    /// list and into [`Reconcile::cleared_so_far`].
    pub fn refresh(&mut self, snapshot: &Snapshot) {
        let id = self.account.id;
        if let Some(account) = snapshot.accounts.iter().find(|a| a.id == id) {
            self.account.clone_from(account);
        }
        let mut cleared = Money::ZERO;
        let mut rows = Vec::new();
        for txn in snapshot
            .transactions
            .iter()
            .filter(|t| t.date <= self.statement_date)
        {
            let (Some(is_cleared), Some(amount)) = (txn.cleared_on(id), txn.signed_amount_for(id))
            else {
                continue;
            };
            if is_cleared {
                cleared += amount;
            } else {
                let other = if txn.from.id == id {
                    &txn.to
                } else {
                    &txn.from
                };
                rows.push(ReconcileRow {
                    id: txn.id,
                    date: txn.date,
                    memo: txn.memo.clone(),
                    other_account: other.name.clone(),
                    amount,
                });
            }
        }
        rows.sort_by_key(|row| (row.date, row.id));
        self.ticked
            .retain(|ticked| rows.iter().any(|row| row.id == *ticked));
        self.rows = rows;
        self.cleared_so_far = cleared;
    }

    /// The account being reconciled.
    #[must_use]
    pub fn account(&self) -> &Account {
        &self.account
    }

    /// The statement's closing date.
    #[must_use]
    pub fn statement_date(&self) -> NaiveDate {
        self.statement_date
    }

    /// The statement's closing balance.
    #[must_use]
    pub fn statement_balance(&self) -> Money {
        self.statement_balance
    }

    /// The uncleared transactions, oldest first.
    #[must_use]
    pub fn rows(&self) -> &[ReconcileRow] {
        &self.rows
    }

    /// Ticks or unticks a listed transaction; other ids are ignored.
    pub fn toggle(&mut self, id: TransactionId) {
        if !self.ticked.remove(&id) && self.rows.iter().any(|row| row.id == id) {
            self.ticked.insert(id);
        }
    }

    /// Ticks every listed transaction.
    pub fn tick_all(&mut self) {
        self.ticked = self.rows.iter().map(|row| row.id).collect();
    }

    /// Unticks every transaction.
    pub fn untick_all(&mut self) {
        self.ticked.clear();
    }

    /// Whether the transaction is ticked.
    #[must_use]
    pub fn is_ticked(&self, id: TransactionId) -> bool {
        self.ticked.contains(&id)
    }

    /// How many transactions are ticked.
    #[must_use]
    pub fn ticked_count(&self) -> usize {
        self.ticked.len()
    }

    /// The account's balance over sides already cleared, up to the
    /// statement date.
    #[must_use]
    pub fn cleared_so_far(&self) -> Money {
        self.cleared_so_far
    }

    /// [`Reconcile::cleared_so_far`] plus the ticked transactions.
    #[must_use]
    pub fn cleared_balance(&self) -> Money {
        self.cleared_so_far
            + self
                .rows
                .iter()
                .filter(|row| self.ticked.contains(&row.id))
                .map(|row| row.amount)
                .sum::<Money>()
    }

    /// Statement balance minus [`Reconcile::cleared_balance`].
    #[must_use]
    pub fn difference(&self) -> Money {
        self.statement_balance - self.cleared_balance()
    }

    /// Whether Finish is allowed: the difference is zero.
    #[must_use]
    pub fn can_finish(&self) -> bool {
        self.difference() == Money::ZERO
    }

    /// The live footer: `Statement $X · Cleared $Y · Difference $Z`.
    #[must_use]
    pub fn footer(&self) -> String {
        messages::reconcile_footer(
            self.statement_balance,
            self.cleared_balance(),
            self.difference(),
        )
    }

    /// Hint next to the disabled Finish button; `None` when Finish is
    /// allowed.
    #[must_use]
    pub fn finish_hint(&self) -> Option<&'static str> {
        (!self.can_finish()).then_some(messages::RECONCILE_FINISH_HINT)
    }

    /// Shown instead of the list when nothing is left to tick.
    #[must_use]
    pub fn empty_note(&self) -> Option<String> {
        self.rows
            .is_empty()
            .then(|| messages::nothing_to_reconcile(self.statement_date))
    }

    /// The status line after the server saved it: `Reconciled Checking to
    /// 11/30/2026: 23 transactions cleared`.
    #[must_use]
    pub fn finished(&self, cleared: usize) -> String {
        messages::reconciled(&self.account.name, self.statement_date, cleared)
    }

    /// The body for [`ApiRequest::reconcile`](crate::api::request::ApiRequest::reconcile)
    /// (with [`Reconcile::account`]'s id), ticked transactions oldest first.
    #[must_use]
    pub fn to_request(&self) -> ReconcileRequest {
        ReconcileRequest {
            statement_date: self.statement_date,
            balance: self.statement_balance,
            transactions: self
                .rows
                .iter()
                .filter(|row| self.ticked.contains(&row.id))
                .map(|row| row.id)
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{account, date, transaction};
    use crate::model::{Reconciliation, ReconciliationId, Transaction};

    fn checking() -> Account {
        account(1, "Checking")
    }

    fn card() -> Account {
        account(2, "Card")
    }

    fn shop() -> Account {
        account(3, "Shop")
    }

    fn employer() -> Account {
        account(4, "Employer")
    }

    fn on(id: i64, day: u32, cents: i64, from: &Account, to: &Account) -> Transaction {
        transaction(id, date(2026, 11, day), "x", cents, from, to)
    }

    /// Checking: +1,000.00 pay (cleared), -50.00 shop, -200.00 card payment
    /// (cleared on the card only), -30.00 shop on 12/2; a card purchase.
    fn snapshot() -> Snapshot {
        let mut pay = on(1, 1, 100_000, &employer(), &checking());
        pay.to_cleared = true;
        let mut payment = on(3, 10, 20_000, &checking(), &card());
        payment.to_cleared = true;
        let late = transaction(5, date(2026, 12, 2), "late", 3_000, &checking(), &shop());
        Snapshot {
            accounts: vec![checking(), card(), shop(), employer()],
            transactions: vec![
                late,
                on(4, 12, 1_500, &card(), &shop()),
                payment,
                on(2, 5, 5_000, &checking(), &shop()),
                pay,
            ],
            ..Snapshot::default()
        }
    }

    fn reconcile(account: i64, balance: i64) -> Reconcile {
        Reconcile::start(
            &snapshot(),
            AccountId(account),
            date(2026, 11, 30),
            Money::from_cents(balance),
        )
        .unwrap()
    }

    fn row_ids(r: &Reconcile) -> Vec<i64> {
        r.rows().iter().map(|row| row.id.0).collect()
    }

    mod listing {
        use super::*;

        #[test]
        fn lists_uncleared_sides_up_to_the_date_oldest_first() {
            assert_eq!(row_ids(&reconcile(1, 0)), [2, 3]);
        }

        #[test]
        fn counts_already_cleared_sides_as_cleared_so_far() {
            assert_eq!(reconcile(1, 0).cleared_so_far(), Money::from_cents(100_000));
        }

        #[test]
        fn a_transfer_cleared_on_one_side_is_listed_for_the_other() {
            assert_eq!(row_ids(&reconcile(2, 0)), [4]);
        }

        #[test]
        fn money_in_counts_toward_the_other_sides_cleared_balance() {
            // The payment into the card is cleared on the card's side.
            assert_eq!(reconcile(2, 0).cleared_so_far(), Money::from_cents(20_000));
        }

        #[test]
        fn rows_are_signed_for_the_account() {
            let amounts: Vec<Money> = reconcile(1, 0).rows().iter().map(|r| r.amount).collect();
            assert_eq!(
                amounts,
                [Money::from_cents(-5_000), Money::from_cents(-20_000)]
            );
        }

        #[test]
        fn rows_name_the_other_account() {
            let others: Vec<String> = reconcile(1, 0)
                .rows()
                .iter()
                .map(|r| r.other_account.clone())
                .collect();
            assert_eq!(others, ["Shop", "Card"]);
        }

        #[test]
        fn includes_the_statement_date_itself() {
            let r = Reconcile::start(&snapshot(), AccountId(1), date(2026, 11, 5), Money::ZERO)
                .unwrap();
            assert_eq!(row_ids(&r), [2]);
        }

        #[test]
        fn unknown_account_is_none() {
            assert_eq!(
                Reconcile::start(&snapshot(), AccountId(9), date(2026, 11, 30), Money::ZERO),
                None
            );
        }

        #[test]
        fn empty_list_has_a_note() {
            let r = Reconcile::start(&snapshot(), AccountId(1), date(2026, 11, 2), Money::ZERO)
                .unwrap();
            assert_eq!(
                r.empty_note().as_deref(),
                Some("No uncleared transactions on or before 11/2/2026")
            );
        }
    }

    mod ticking {
        use super::*;

        #[test]
        fn toggle_ticks_a_row() {
            let mut r = reconcile(1, 0);
            r.toggle(TransactionId(2));
            assert!(r.is_ticked(TransactionId(2)));
        }

        #[test]
        fn toggle_twice_unticks() {
            let mut r = reconcile(1, 0);
            r.toggle(TransactionId(2));
            r.toggle(TransactionId(2));
            assert!(!r.is_ticked(TransactionId(2)));
        }

        #[test]
        fn toggle_ignores_unlisted_ids() {
            let mut r = reconcile(1, 0);
            r.toggle(TransactionId(5));
            assert_eq!(r.ticked_count(), 0);
        }

        #[test]
        fn tick_all_ticks_every_row() {
            let mut r = reconcile(1, 0);
            r.tick_all();
            assert_eq!(r.ticked_count(), 2);
        }

        #[test]
        fn untick_all_clears_ticks() {
            let mut r = reconcile(1, 0);
            r.tick_all();
            r.untick_all();
            assert_eq!(r.ticked_count(), 0);
        }
    }

    mod difference {
        use super::*;

        #[test]
        fn cleared_balance_adds_ticked_rows() {
            let mut r = reconcile(1, 0);
            r.toggle(TransactionId(2));
            assert_eq!(r.cleared_balance(), Money::from_cents(95_000));
        }

        #[test]
        fn difference_is_statement_minus_cleared() {
            let mut r = reconcile(1, 75_000);
            r.toggle(TransactionId(2));
            assert_eq!(r.difference(), Money::from_cents(-20_000));
        }

        #[test]
        fn cannot_finish_while_there_is_a_difference() {
            let mut r = reconcile(1, 75_000);
            r.toggle(TransactionId(2));
            assert!(!r.can_finish());
        }

        #[test]
        fn can_finish_at_zero() {
            let mut r = reconcile(1, 75_000);
            r.tick_all();
            assert!(r.can_finish());
        }

        #[test]
        fn finish_hint_while_not_balanced() {
            assert_eq!(
                reconcile(1, 1).finish_hint(),
                Some(messages::RECONCILE_FINISH_HINT)
            );
        }

        #[test]
        fn no_finish_hint_when_balanced() {
            assert_eq!(reconcile(1, 100_000).finish_hint(), None);
        }

        #[test]
        fn a_card_you_owe_on_is_negative() {
            // Card: +200.00 payment (cleared), -15.00 purchase.
            let mut r = reconcile(2, 18_500);
            r.tick_all();
            assert!(r.can_finish());
        }

        #[test]
        fn footer_shows_the_three_amounts() {
            let mut r = reconcile(1, 75_000);
            r.toggle(TransactionId(2));
            assert_eq!(
                r.footer(),
                "Statement $750.00 · Cleared $950.00 · Difference -$200.00"
            );
        }
    }

    mod request {
        use super::*;

        #[test]
        fn sends_ticked_ids_oldest_first() {
            let mut r = reconcile(1, 75_000);
            r.toggle(TransactionId(3));
            r.toggle(TransactionId(2));
            assert_eq!(
                r.to_request(),
                ReconcileRequest {
                    statement_date: date(2026, 11, 30),
                    balance: Money::from_cents(75_000),
                    transactions: vec![TransactionId(2), TransactionId(3)],
                }
            );
        }

        #[test]
        fn finished_names_account_date_and_count() {
            assert_eq!(
                reconcile(1, 0).finished(2),
                "Reconciled Checking to 11/30/2026: 2 transactions cleared"
            );
        }
    }

    mod refresh {
        use super::*;

        #[test]
        fn keeps_ticks_of_rows_still_listed() {
            let mut r = reconcile(1, 0);
            r.toggle(TransactionId(2));
            r.refresh(&snapshot());
            assert!(r.is_ticked(TransactionId(2)));
        }

        #[test]
        fn drops_ticks_of_rows_gone() {
            let mut r = reconcile(1, 0);
            r.toggle(TransactionId(2));
            let mut snap = snapshot();
            snap.transactions.retain(|t| t.id != TransactionId(2));
            r.refresh(&snap);
            assert_eq!(r.ticked_count(), 0);
        }

        #[test]
        fn lists_new_transactions() {
            let mut r = reconcile(1, 0);
            let mut snap = snapshot();
            snap.transactions.push(on(6, 20, 700, &shop(), &checking()));
            r.refresh(&snap);
            assert_eq!(row_ids(&r), [2, 3, 6]);
        }

        #[test]
        fn moves_rows_cleared_elsewhere_into_cleared_so_far() {
            let mut r = reconcile(1, 0);
            let mut snap = snapshot();
            for txn in &mut snap.transactions {
                if txn.id == TransactionId(2) {
                    txn.from_cleared = true;
                }
            }
            r.refresh(&snap);
            assert_eq!(
                (row_ids(&r), r.cleared_so_far()),
                (vec![3], Money::from_cents(95_000))
            );
        }
    }

    mod form {
        use super::*;

        fn form(account: &str, date: &str, balance: &str) -> ReconcileForm {
            ReconcileForm {
                account: account.into(),
                statement_date: date.into(),
                statement_balance: balance.into(),
            }
        }

        #[test]
        fn new_is_blank_and_dated_today() {
            assert_eq!(
                ReconcileForm::new(date(2026, 12, 14)),
                form("", "12/14/2026", "")
            );
        }

        #[test]
        fn starts_for_the_named_account_ignoring_case() {
            let r = form("checking", "11/30/2026", "750")
                .start(&snapshot())
                .unwrap();
            assert_eq!(
                (r.account().id, r.statement_date(), r.statement_balance()),
                (AccountId(1), date(2026, 11, 30), Money::from_cents(75_000))
            );
        }

        #[test]
        fn blank_account_is_refused() {
            assert_eq!(
                form(" ", "11/30/2026", "1").start(&snapshot()),
                Err(ReconcileFormError::NoAccount)
            );
        }

        #[test]
        fn unknown_account_is_refused() {
            assert_eq!(
                form("Savings", "11/30/2026", "1").start(&snapshot()),
                Err(ReconcileFormError::UnknownAccount("Savings".into()))
            );
        }

        #[test]
        fn bad_date_is_refused() {
            assert_eq!(
                form("Checking", "soon", "1").start(&snapshot()),
                Err(ReconcileFormError::BadDate)
            );
        }

        #[test]
        fn bad_balance_is_refused() {
            assert_eq!(
                form("Checking", "11/30/2026", "lots").start(&snapshot()),
                Err(ReconcileFormError::BadBalance)
            );
        }

        #[test]
        fn negative_balance_is_read() {
            let r = form("Card", "11/30/2026", "-1,234.56")
                .start(&snapshot())
                .unwrap();
            assert_eq!(r.statement_balance(), Money::from_cents(-123_456));
        }

        #[test]
        fn last_reconciled_line_for_a_reconciled_account() {
            let mut snap = snapshot();
            snap.reconciliations.push(Reconciliation {
                id: ReconciliationId(1),
                account: AccountId(1),
                statement_date: date(2026, 10, 31),
                balance: Money::from_cents(123_456),
            });
            assert_eq!(
                form("Checking", "", "").last_reconciled(&snap).as_deref(),
                Some("Last reconciled 10/31/2026 at $1,234.56")
            );
        }

        #[test]
        fn last_reconciled_line_for_a_new_account() {
            assert_eq!(
                form("Card", "", "").last_reconciled(&snapshot()).as_deref(),
                Some(messages::NEVER_RECONCILED)
            );
        }

        #[test]
        fn no_last_reconciled_line_for_an_unknown_name() {
            assert_eq!(form("Nope", "", "").last_reconciled(&snapshot()), None);
        }
    }
}
