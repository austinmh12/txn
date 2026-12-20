//! Matching transfers across import files.
//!
//! A card payment shows up twice: as money leaving Checking in the checking
//! file and as money arriving in Card in the card file. When an import row
//! and another row of the same import, or a transaction already saved, have
//! the same amount, are at most [`TRANSFER_MATCH_DAYS`] apart and move money
//! out of one tracked account and into a different one, the session offers
//! to keep one transfer instead of two transactions
//! ([`ImportSession::transfer_offers`]).
//!
//! The halves of a pair must not contradict each other: the From half's
//! other side is untracked (a payee, a skipped description, or still
//! missing) or already the To account, and the same the other way round.
//! Each row and each saved transaction is in at most one offer; the closest
//! dates pair first.
//!
//! Offers are only offers: until the user keeps one transfer
//! ([`ImportSession::keep_one_transfer`]) both transactions are imported.
//! A kept transfer goes from the From half's account to the To half's,
//! with the From half's date, description and category; its rows are no
//! longer asked about, and a saved half is replaced by it
//! ([`ImportBatch::replaces`](super::ImportBatch::replaces)). Keep both
//! ([`ImportSession::keep_both`]) drops the offer for good.

use std::collections::{HashMap, HashSet};

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use super::{Filled, ImportSession};
use crate::messages;
use crate::model::{Transaction, TransactionDraft, TransactionId, names_match};
use crate::money::Money;

/// How many days apart the two halves of a transfer may be.
pub const TRANSFER_MATCH_DAYS: i64 = 5;

/// One half of a possible transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TransferLeg {
    /// An import row, by its line in the file (stable while rows are fixed,
    /// edited or removed).
    Row(usize),
    /// A transaction already saved.
    Saved(TransactionId),
}

/// Which two halves an offer pairs: `from` is where the money leaves its
/// account, `to` where it arrives in the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TransferKey {
    /// The half the money leaves.
    pub from: TransferLeg,
    /// The half the money arrives in.
    pub to: TransferLeg,
}

/// The user's answer to an offer, kept in the session (and its draft).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferChoice {
    /// The offer answered.
    pub key: TransferKey,
    /// `true`: keep one transfer; `false`: keep both transactions.
    pub keep_one: bool,
}

/// One half of an offer, for showing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferHalf {
    /// Line in the file for an import row, `None` for a saved transaction.
    pub line: Option<usize>,
    /// Its date.
    pub date: NaiveDate,
    /// Its description.
    pub memo: String,
}

impl TransferHalf {
    /// `"row 4 (11/3/2026 · CARD PAYMENT)"` or `"saved 11/1/2026 · PAYMENT"`
    /// ([`messages::transfer_half`]).
    #[must_use]
    pub fn text(&self) -> String {
        messages::transfer_half(self.line, self.date, &self.memo)
    }
}

/// A pair that looks like one transfer, offered on the Import page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferOffer {
    /// Which halves it pairs; pass it to
    /// [`ImportSession::keep_one_transfer`] or [`ImportSession::keep_both`].
    pub key: TransferKey,
    /// Always positive.
    pub amount: Money,
    /// The account the money leaves.
    pub from_account: String,
    /// The account the money arrives in.
    pub to_account: String,
    /// The half the money leaves.
    pub from_half: TransferHalf,
    /// The half the money arrives in.
    pub to_half: TransferHalf,
    /// Whether the user chose to keep one transfer.
    pub keep_one: bool,
}

impl TransferOffer {
    /// The offer as one line ([`messages::transfer_offer`]).
    #[must_use]
    pub fn text(&self) -> String {
        messages::transfer_offer(
            self.amount,
            &self.from_account,
            &self.to_account,
            &self.from_half.text(),
            &self.to_half.text(),
        )
    }
}

/// The user's saved transactions by amount, and which account names are
/// tracked. Like `History` it comes from the saved data, not the import,
/// so it never makes two sessions unequal.
#[derive(Debug, Clone, Default)]
pub(super) struct Saved {
    by_amount: HashMap<Money, Vec<Transaction>>,
    /// Lower-case trimmed names of tracked accounts.
    tracked: HashSet<String>,
}

impl PartialEq for Saved {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Saved {}

fn name_key(name: &str) -> String {
    name.trim().to_lowercase()
}

impl Saved {
    pub(super) fn new(transactions: &[Transaction]) -> Self {
        let mut saved = Self::default();
        for txn in transactions {
            for account in [&txn.from, &txn.to] {
                if account.tracked {
                    saved.tracked.insert(name_key(&account.name));
                }
            }
            saved
                .by_amount
                .entry(txn.amount)
                .or_default()
                .push(txn.clone());
        }
        saved
    }

    pub(super) fn get(&self, id: TransactionId) -> Option<&Transaction> {
        self.by_amount.values().flatten().find(|half| half.id == id)
    }
}

/// A row or saved transaction while matching.
struct Candidate {
    leg: TransferLeg,
    /// Row index, for rows.
    row: Option<usize>,
    date: NaiveDate,
    amount: Money,
    from: Option<String>,
    to: Option<String>,
    from_tracked: bool,
    to_tracked: bool,
}

/// A pair found by [`ImportSession::transfer_matches`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TransferMatch {
    pub(super) key: TransferKey,
    pub(super) from_row: Option<usize>,
    pub(super) to_row: Option<usize>,
    pub(super) from_account: String,
    pub(super) to_account: String,
    pub(super) amount: Money,
    pub(super) keep_one: bool,
}

impl ImportSession {
    /// Whether `name` is a tracked account: the default account, or one the
    /// saved data marks tracked.
    fn is_tracked(&self, name: &str) -> bool {
        (!self.default_account.is_empty() && names_match(name, &self.default_account))
            || self.saved.tracked.contains(&name_key(name))
    }

    fn row_candidate(&self, index: usize) -> Candidate {
        let row = &self.rows[index];
        let [from, to] = self.resolve(index);
        let side = |filled: &Filled| filled.name().map(str::to_owned);
        let tracked = |filled: &Filled| filled.name().is_some_and(|name| self.is_tracked(name));
        Candidate {
            leg: TransferLeg::Row(row.line),
            row: Some(index),
            date: row.date,
            amount: if row.amount.is_negative() {
                -row.amount
            } else {
                row.amount
            },
            from_tracked: tracked(&from),
            to_tracked: tracked(&to),
            from: side(&from),
            to: side(&to),
        }
    }

    fn choice(&self, key: TransferKey) -> Option<bool> {
        self.transfer_choices
            .iter()
            .find(|choice| choice.key == key)
            .map(|choice| choice.keep_one)
    }

    /// Every pair that looks like one transfer, except those the user kept
    /// both of, in the order of their From half (rows in file order first).
    pub(super) fn transfer_matches(&self) -> Vec<TransferMatch> {
        let mut candidates: Vec<Candidate> = (0..self.rows.len())
            .map(|i| self.row_candidate(i))
            .collect();
        let amounts: HashSet<Money> = candidates.iter().map(|c| c.amount).collect();
        let Some((first, last)) = date_range(&candidates) else {
            return Vec::new();
        };
        let window = chrono::Duration::days(TRANSFER_MATCH_DAYS);
        for amount in &amounts {
            for half in self.saved.by_amount.get(amount).into_iter().flatten() {
                if half.date >= first - window && half.date <= last + window {
                    candidates.push(Candidate {
                        leg: TransferLeg::Saved(half.id),
                        row: None,
                        date: half.date,
                        amount: half.amount,
                        from: Some(half.from.name.clone()),
                        to: Some(half.to.name.clone()),
                        from_tracked: half.from.tracked,
                        to_tracked: half.to.tracked,
                    });
                }
            }
        }
        let mut by_amount: HashMap<Money, Vec<usize>> = HashMap::new();
        for (i, candidate) in candidates.iter().enumerate() {
            by_amount.entry(candidate.amount).or_default().push(i);
        }
        let mut pairs: Vec<(i64, usize, usize)> = Vec::new();
        for (x, out) in candidates.iter().enumerate() {
            let Some(from) = out.from.as_deref().filter(|_| out.from_tracked) else {
                continue;
            };
            for &y in &by_amount[&out.amount] {
                let into = &candidates[y];
                if pairs_up(out, into, from) {
                    let key = TransferKey {
                        from: out.leg,
                        to: into.leg,
                    };
                    if self.choice(key) != Some(false) {
                        pairs.push(((out.date - into.date).num_days().abs(), x, y));
                    }
                }
            }
        }
        pairs.sort_unstable();
        let mut used = vec![false; candidates.len()];
        let mut matches = Vec::new();
        for (_, x, y) in pairs {
            if used[x] || used[y] {
                continue;
            }
            used[x] = true;
            used[y] = true;
            let (out, into) = (&candidates[x], &candidates[y]);
            let key = TransferKey {
                from: out.leg,
                to: into.leg,
            };
            matches.push(TransferMatch {
                key,
                from_row: out.row,
                to_row: into.row,
                from_account: out.from.clone().unwrap_or_default(),
                to_account: into.to.clone().unwrap_or_default(),
                amount: out.amount,
                keep_one: self.choice(key) == Some(true),
            });
        }
        matches.sort_by_key(|m| {
            (
                m.from_row.or(m.to_row).unwrap_or(usize::MAX),
                m.to_row.unwrap_or(usize::MAX),
            )
        });
        matches
    }

    /// Rows that belong to a kept transfer, so they are not asked about
    /// and not imported on their own.
    pub(super) fn rows_in_kept_transfers(matches: &[TransferMatch]) -> HashSet<usize> {
        matches
            .iter()
            .filter(|m| m.keep_one)
            .flat_map(|m| [m.from_row, m.to_row])
            .flatten()
            .collect()
    }

    fn half(&self, leg: TransferLeg, row: Option<usize>) -> Option<TransferHalf> {
        match (leg, row) {
            (_, Some(index)) => {
                let row = &self.rows[index];
                Some(TransferHalf {
                    line: Some(row.line),
                    date: row.date,
                    memo: row.memo.clone(),
                })
            }
            (TransferLeg::Saved(id), None) => self.saved.get(id).map(|half| TransferHalf {
                line: None,
                date: half.date,
                memo: half.memo.clone(),
            }),
            (TransferLeg::Row(_), None) => None,
        }
    }

    /// Pairs that look like one transfer (see the [module docs](self)),
    /// for the Import page to offer. Offers the user kept both of are left
    /// out; kept ones have [`TransferOffer::keep_one`] set.
    ///
    /// Call [`ImportSession::set_history`] first: saved transactions and
    /// which accounts are tracked come from it.
    #[must_use]
    pub fn transfer_offers(&self) -> Vec<TransferOffer> {
        self.transfer_matches()
            .into_iter()
            .filter_map(|m| {
                let from_half = self.half(m.key.from, m.from_row)?;
                let to_half = self.half(m.key.to, m.to_row)?;
                Some(TransferOffer {
                    key: m.key,
                    amount: m.amount,
                    from_account: m.from_account,
                    to_account: m.to_account,
                    from_half,
                    to_half,
                    keep_one: m.keep_one,
                })
            })
            .collect()
    }

    /// How many offers are still unanswered, for
    /// [`messages::transfers_found`].
    #[must_use]
    pub fn open_transfer_count(&self) -> usize {
        self.transfer_offers()
            .iter()
            .filter(|offer| !offer.keep_one)
            .count()
    }

    /// The one transaction a kept transfer saves, and the saved transaction
    /// it replaces, if a half is saved. It has the From half's date,
    /// description and category; a saved half keeps its cleared mark.
    /// `None` only if a saved half is no longer known.
    pub(super) fn transfer_draft(
        &self,
        m: &TransferMatch,
    ) -> Option<(TransactionDraft, Option<TransactionId>)> {
        let saved = |leg| match leg {
            TransferLeg::Saved(id) => self.saved.get(id),
            TransferLeg::Row(_) => None,
        };
        let (from_saved, to_saved) = (saved(m.key.from), saved(m.key.to));
        let (date, memo, category) = match (m.from_row, from_saved) {
            (Some(index), _) => {
                let row = &self.rows[index];
                (
                    row.date,
                    row.memo.clone(),
                    self.category(index).name().to_owned(),
                )
            }
            (None, Some(half)) => (half.date, half.memo.clone(), half.category.name.clone()),
            (None, None) => return None,
        };
        let draft = TransactionDraft {
            date,
            memo,
            amount: m.amount,
            category,
            from_account: m.from_account.clone(),
            to_account: m.to_account.clone(),
            from_cleared: from_saved.is_some_and(|half| half.from_cleared),
            to_cleared: to_saved.is_some_and(|half| half.to_cleared),
        };
        Some((draft, from_saved.or(to_saved).map(|half| half.id)))
    }

    fn choose(&mut self, key: TransferKey, keep_one: bool) {
        self.transfer_choices.retain(|choice| choice.key != key);
        self.transfer_choices.push(TransferChoice { key, keep_one });
    }

    /// Keeps one transfer instead of the two transactions `key` pairs.
    pub fn keep_one_transfer(&mut self, key: TransferKey) {
        self.choose(key, true);
    }

    /// Keeps both transactions `key` pairs; the offer goes away.
    pub fn keep_both(&mut self, key: TransferKey) {
        self.choose(key, false);
    }

    /// Keeps one transfer for every offer not yet answered. Returns how
    /// many it kept.
    pub fn keep_all_transfers(&mut self) -> usize {
        let open: Vec<TransferKey> = self
            .transfer_offers()
            .into_iter()
            .filter(|offer| !offer.keep_one)
            .map(|offer| offer.key)
            .collect();
        for &key in &open {
            self.choose(key, true);
        }
        open.len()
    }
}

/// Kept transfers by the row they are saved at: the first of their rows
/// (the other row is dropped).
pub(super) fn kept_at_first_row(matches: &[TransferMatch]) -> HashMap<usize, &TransferMatch> {
    matches
        .iter()
        .filter(|m| m.keep_one)
        .filter_map(|m| {
            [m.from_row, m.to_row]
                .into_iter()
                .flatten()
                .min()
                .map(|first| (first, m))
        })
        .collect()
}

/// The earliest and latest date among `candidates`.
fn date_range(candidates: &[Candidate]) -> Option<(NaiveDate, NaiveDate)> {
    let first = candidates.iter().map(|c| c.date).min()?;
    let last = candidates.iter().map(|c| c.date).max()?;
    Some((first, last))
}

/// Whether money leaving tracked account `from` in `out` and arriving in
/// `into` look like one transfer.
fn pairs_up(out: &Candidate, into: &Candidate, from: &str) -> bool {
    let Some(to) = into.to.as_deref().filter(|_| into.to_tracked) else {
        return false;
    };
    let both_saved = out.row.is_none() && into.row.is_none();
    let fits = |tracked: bool, name: Option<&str>, other: &str| {
        !tracked || name.is_some_and(|name| names_match(name, other))
    };
    out.leg != into.leg
        && !both_saved
        && !names_match(from, to)
        && (out.date - into.date).num_days().abs() <= TRANSFER_MATCH_DAYS
        && fits(out.to_tracked, out.to.as_deref(), to)
        && fits(into.from_tracked, into.from.as_deref(), from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::{ColumnMap, CsvOptions, ImportDraft, parse_csv};
    use crate::model::Account;
    use crate::model::fixtures::{account, date, transaction};

    fn payee(id: i64, name: &str) -> Account {
        Account {
            tracked: false,
            ..account(id, name)
        }
    }

    fn checking() -> Account {
        account(1, "Checking")
    }

    fn card() -> Account {
        account(2, "Card")
    }

    /// Checking paid $500 to an untracked "CARD PAYMENT" on 11/1.
    fn saved_payment() -> Transaction {
        transaction(
            10,
            date(2026, 11, 1),
            "ONLINE PAYMENT",
            50_000,
            &checking(),
            &payee(3, "CARD PAYMENT"),
        )
    }

    /// Opening balances, so both accounts are known to be tracked.
    fn starts() -> Vec<Transaction> {
        vec![
            transaction(
                1,
                date(2026, 1, 1),
                "Start",
                100,
                &payee(4, "Start"),
                &checking(),
            ),
            transaction(
                2,
                date(2026, 1, 1),
                "Start",
                100,
                &payee(4, "Start"),
                &card(),
            ),
        ]
    }

    fn card_file(csv: &str, saved: &[Transaction]) -> ImportSession {
        let mut session = ImportSession::new(parse_csv(csv).unwrap());
        session.set_default_account("Card");
        let mut history = starts();
        history.extend_from_slice(saved);
        session.set_history(&history);
        session
    }

    const CARD: &str = "Date,Description,Amount\n\
        11/3/2026,PAYMENT THANK YOU,500.00\n\
        11/3/2026,GROCER,-42.00\n";

    /// Both halves in one file, named in From and To columns.
    const BOTH: &str = "Date,Description,Amount,From,To\n\
        11/2/2026,CARD PAYMENT,500.00,Checking,\n\
        11/4/2026,PAYMENT THANK YOU,500.00,,Card\n";

    fn both_file() -> ImportSession {
        let mut session = ImportSession::new(parse_csv(BOTH).unwrap());
        session.set_history(&starts());
        session
    }

    fn only_offer(session: &ImportSession) -> TransferOffer {
        let offers = session.transfer_offers();
        assert_eq!(offers.len(), 1, "{offers:?}");
        offers[0].clone()
    }

    mod finding {
        use super::*;

        #[test]
        fn row_matches_a_saved_transaction_from_another_file() {
            let offer = only_offer(&card_file(CARD, &[saved_payment()]));
            assert_eq!(
                offer.text(),
                "$500.00 from Checking to Card: saved 11/1/2026 · ONLINE PAYMENT and \
                 row 2 (11/3/2026 · PAYMENT THANK YOU)"
            );
        }

        #[test]
        fn offer_starts_unanswered() {
            assert!(!only_offer(&card_file(CARD, &[saved_payment()])).keep_one);
        }

        #[test]
        fn rows_of_the_same_import_match() {
            let offer = only_offer(&both_file());
            assert_eq!(
                offer.key,
                TransferKey {
                    from: TransferLeg::Row(2),
                    to: TransferLeg::Row(3)
                }
            );
        }

        #[test]
        fn different_amounts_do_not_match() {
            let session = card_file(
                "Date,Description,Amount\n11/3/2026,PAYMENT,499.99\n",
                &[saved_payment()],
            );
            assert_eq!(session.transfer_offers(), Vec::new());
        }

        #[test]
        fn more_than_the_window_apart_does_not_match() {
            let session = card_file(
                "Date,Description,Amount\n11/7/2026,PAYMENT,500\n",
                &[saved_payment()],
            );
            assert_eq!(session.transfer_offers(), Vec::new());
        }

        #[test]
        fn exactly_the_window_apart_matches() {
            let session = card_file(
                "Date,Description,Amount\n11/6/2026,PAYMENT,500\n",
                &[saved_payment()],
            );
            assert_eq!(session.transfer_offers().len(), 1);
        }

        #[test]
        fn money_leaving_both_accounts_does_not_match() {
            let session = card_file(
                "Date,Description,Amount\n11/3/2026,REFUND,-500\n",
                &[saved_payment()],
            );
            assert_eq!(session.transfer_offers(), Vec::new());
        }

        #[test]
        fn same_account_on_both_halves_does_not_match() {
            let mut session = card_file(CARD, &[]);
            session.set_default_account("Checking");
            let mut history = starts();
            history.push(saved_payment());
            session.set_history(&history);
            assert_eq!(session.transfer_offers(), Vec::new());
        }

        #[test]
        fn saved_half_going_to_another_tracked_account_does_not_match() {
            let to_savings = transaction(
                10,
                date(2026, 11, 1),
                "TO SAVINGS",
                50_000,
                &checking(),
                &account(5, "Savings"),
            );
            assert_eq!(card_file(CARD, &[to_savings]).transfer_offers(), Vec::new());
        }

        #[test]
        fn saved_transfer_already_to_the_account_matches() {
            let transfer = transaction(
                10,
                date(2026, 11, 1),
                "PAYMENT",
                50_000,
                &checking(),
                &card(),
            );
            assert_eq!(card_file(CARD, &[transfer]).transfer_offers().len(), 1);
        }

        #[test]
        fn untracked_payees_never_match() {
            let to_shop = transaction(
                10,
                date(2026, 11, 1),
                "SHOP",
                50_000,
                &payee(6, "Shop"),
                &payee(7, "Other shop"),
            );
            assert_eq!(card_file(CARD, &[to_shop]).transfer_offers(), Vec::new());
        }

        #[test]
        fn closest_date_wins_and_each_half_pairs_once() {
            let later = transaction(
                11,
                date(2026, 11, 2),
                "LATER PAYMENT",
                50_000,
                &checking(),
                &payee(3, "CARD PAYMENT"),
            );
            let offer = only_offer(&card_file(CARD, &[saved_payment(), later]));
            assert_eq!(offer.key.from, TransferLeg::Saved(TransactionId(11)));
        }

        #[test]
        fn open_count_leaves_out_kept_offers() {
            let mut session = card_file(CARD, &[saved_payment()]);
            let key = only_offer(&session).key;
            session.keep_one_transfer(key);
            assert_eq!(session.open_transfer_count(), 0);
        }
    }

    mod choosing {
        use super::*;

        #[test]
        fn keep_both_drops_the_offer() {
            let mut session = card_file(CARD, &[saved_payment()]);
            let key = only_offer(&session).key;
            session.keep_both(key);
            assert_eq!(session.transfer_offers(), Vec::new());
        }

        #[test]
        fn keep_one_marks_the_offer() {
            let mut session = card_file(CARD, &[saved_payment()]);
            let key = only_offer(&session).key;
            session.keep_one_transfer(key);
            assert!(only_offer(&session).keep_one);
        }

        #[test]
        fn keep_both_after_keep_one_drops_it() {
            let mut session = card_file(CARD, &[saved_payment()]);
            let key = only_offer(&session).key;
            session.keep_one_transfer(key);
            session.keep_both(key);
            assert_eq!(session.transfer_offers(), Vec::new());
        }

        #[test]
        fn keep_all_keeps_every_open_offer() {
            let mut session = both_file();
            assert_eq!(
                (session.keep_all_transfers(), session.open_transfer_count()),
                (1, 0)
            );
        }

        #[test]
        fn kept_rows_are_not_asked_about() {
            let mut session = both_file();
            assert_eq!(session.missing_count(), 2);
            let key = only_offer(&session).key;
            session.keep_one_transfer(key);
            assert_eq!(session.missing_count(), 0);
        }

        #[test]
        fn choices_survive_a_draft() {
            let mut session = both_file();
            let key = only_offer(&session).key;
            session.keep_one_transfer(key);
            let draft = ImportDraft::new(
                "both.csv",
                BOTH,
                CsvOptions::default(),
                ColumnMap::default(),
                Some(session.clone()),
            );
            let mut back = ImportDraft::from_json(&draft.to_json())
                .unwrap()
                .session
                .unwrap();
            back.set_history(&starts());
            assert!(only_offer(&back).keep_one);
        }
    }

    mod planning {
        use super::*;

        #[test]
        fn open_offers_import_both_transactions() {
            let mut session = card_file(CARD, &[saved_payment()]);
            session.skip_all();
            let plan = session.plan(&[]).unwrap();
            assert_eq!(
                (
                    plan.batch.transactions.len(),
                    plan.batch.replaces.len(),
                    plan.transfers
                ),
                (2, 0, 0)
            );
        }

        #[test]
        fn kept_transfer_with_a_saved_half_replaces_it() {
            let mut session = card_file(CARD, &[saved_payment()]);
            session.skip_all();
            let key = only_offer(&session).key;
            session.keep_one_transfer(key);
            let plan = session.plan(&[saved_payment()]).unwrap();
            assert_eq!(plan.batch.replaces, vec![TransactionId(10)]);
        }

        #[test]
        fn kept_transfer_takes_the_from_half() {
            let mut session = card_file(CARD, &[saved_payment()]);
            session.skip_all();
            let key = only_offer(&session).key;
            session.keep_one_transfer(key);
            let plan = session.plan(&[]).unwrap();
            let draft = &plan.batch.transactions[0];
            assert_eq!(
                (
                    draft.date,
                    draft.memo.as_str(),
                    draft.from_account.as_str(),
                    draft.to_account.as_str(),
                    draft.amount
                ),
                (
                    date(2026, 11, 1),
                    "ONLINE PAYMENT",
                    "Checking",
                    "Card",
                    Money::from_cents(50_000)
                )
            );
        }

        #[test]
        fn kept_transfer_keeps_the_saved_cleared_mark() {
            let cleared = Transaction {
                from_cleared: true,
                ..saved_payment()
            };
            let mut session = card_file(CARD, &[cleared]);
            session.skip_all();
            let key = only_offer(&session).key;
            session.keep_one_transfer(key);
            let draft = &session.plan(&[]).unwrap().batch.transactions[0];
            assert_eq!((draft.from_cleared, draft.to_cleared), (true, false));
        }

        #[test]
        fn kept_transfer_counts_and_other_rows_stay() {
            let mut session = card_file(CARD, &[saved_payment()]);
            session.skip_all();
            let key = only_offer(&session).key;
            session.keep_one_transfer(key);
            let plan = session.plan(&[]).unwrap();
            assert_eq!((plan.batch.transactions.len(), plan.transfers), (2, 1));
        }

        #[test]
        fn kept_transfer_of_two_rows_is_one_transaction() {
            let mut session = both_file();
            session.keep_all_transfers();
            let plan = session.plan(&[]).unwrap();
            assert_eq!(
                (
                    plan.batch.transactions.len(),
                    plan.batch.transactions[0].date,
                    plan.batch.transactions[0].memo.as_str(),
                    plan.batch.replaces.is_empty()
                ),
                (1, date(2026, 11, 2), "CARD PAYMENT", true)
            );
        }

        #[test]
        fn kept_transfer_skipped_rows_add_no_payees() {
            let mut session = card_file(CARD, &[saved_payment()]);
            session.skip_all();
            let key = only_offer(&session).key;
            session.keep_one_transfer(key);
            let plan = session.plan(&[]).unwrap();
            assert_eq!(plan.batch.untracked_accounts, vec!["GROCER".to_owned()]);
        }
    }
}
