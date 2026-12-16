//! Matching transactions by description, for applying one edit to all of
//! them (Transactions page) and one answer to many import rows.
//!
//! Two descriptions match when they are equal ignoring case and surrounding
//! spaces and are not blank. Descriptions that say nothing about the
//! purchase, such as `PayPal` debits, also need the same amount: which ones
//! is the user's "Match the amount too for descriptions containing" setting
//! ([`crate::settings::UserSettings::amount_words`], default `PayPal`), turned
//! into an [`AmountRule`] that every matching function takes.

use chrono::NaiveDate;
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

use crate::messages::{self, plural};
use crate::model::{Transaction, TransactionDraft, TransactionId, names_match};
use crate::money::Money;

/// The words of a new user's [`AmountRule`]: `PayPal` debits and transfers
/// to `PayPal` look the same whatever they paid for.
pub const DEFAULT_AMOUNT_WORDS: [&str; 1] = ["PayPal"];

/// Most words the "match the amount too" setting keeps.
pub const MAX_AMOUNT_WORDS: usize = 20;

/// Most characters in one "match the amount too" word.
pub const MAX_AMOUNT_WORD_CHARS: usize = 40;

/// Which descriptions only match others with the same amount: those
/// containing one of the user's words, ignoring case.
///
/// Build it from the settings with
/// [`UserSettings::amount_rule`](crate::settings::UserSettings::amount_rule);
/// [`AmountRule::default`] is the [`DEFAULT_AMOUNT_WORDS`] rule, for callers
/// with no settings.
///
/// ```
/// use txn_core::bulk::AmountRule;
///
/// let rule = AmountRule::new(&["Venmo"]);
/// assert!(rule.needs_same_amount("VENMO *PAYMENT"));
/// assert!(!rule.needs_same_amount("PAYPAL *XFER"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmountRule {
    /// Trimmed, lowercase and not blank.
    words: Vec<String>,
}

impl Default for AmountRule {
    fn default() -> Self {
        Self::new(&DEFAULT_AMOUNT_WORDS)
    }
}

impl AmountRule {
    /// A rule for `words`, matched ignoring case and surrounding spaces;
    /// blank words are ignored, so an empty list means no description needs
    /// the same amount.
    #[must_use]
    pub fn new<S: AsRef<str>>(words: &[S]) -> Self {
        Self {
            words: words
                .iter()
                .map(|word| word.as_ref().trim().to_lowercase())
                .filter(|word| !word.is_empty())
                .collect(),
        }
    }

    /// Whether `memo` only matches other rows with the same amount.
    #[must_use]
    pub fn needs_same_amount(&self, memo: &str) -> bool {
        let lower = memo.to_lowercase();
        self.words.iter().any(|word| lower.contains(word.as_str()))
    }

    /// Whether a row with `memo` and `amount` matches one with `other_memo`
    /// and `other_amount`.
    ///
    /// ```
    /// use txn_core::Money;
    /// use txn_core::bulk::AmountRule;
    ///
    /// let rule = AmountRule::default();
    /// let bill = |cents| Money::from_cents(cents);
    /// assert!(rule.same_description("NGRID BILL", bill(100), " ngrid bill", bill(250)));
    /// assert!(!rule.same_description("PAYPAL *XFER", bill(100), "PAYPAL *XFER", bill(250)));
    /// ```
    #[must_use]
    pub fn same_description(
        &self,
        memo: &str,
        amount: Money,
        other_memo: &str,
        other_amount: Money,
    ) -> bool {
        !memo.trim().is_empty()
            && description_key(memo) == description_key(other_memo)
            && (!self.needs_same_amount(memo) || amount == other_amount)
    }
}

/// Why the "match the amount too" text can't be saved.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AmountWordsError {
    /// More than [`MAX_AMOUNT_WORDS`] different words.
    #[error("{}", messages::too_many_amount_words())]
    TooMany,
    /// A word longer than [`MAX_AMOUNT_WORD_CHARS`] characters (the word, trimmed).
    #[error("{}", messages::amount_word_too_long(.0))]
    TooLong(String),
}

/// Parses the "match the amount too" text box: words separated by commas,
/// each trimmed, blank ones and repeats (ignoring case; the first is kept)
/// dropped. Blank text is an empty list (no description needs the amount).
///
/// ```
/// use txn_core::bulk::parse_amount_words;
///
/// assert_eq!(
///     parse_amount_words(" PayPal, venmo,,paypal ").unwrap(),
///     ["PayPal", "venmo"]
/// );
/// ```
///
/// # Errors
///
/// [`AmountWordsError::TooLong`] for a word over [`MAX_AMOUNT_WORD_CHARS`]
/// characters, [`AmountWordsError::TooMany`] for more than
/// [`MAX_AMOUNT_WORDS`] words.
pub fn parse_amount_words(text: &str) -> Result<Vec<String>, AmountWordsError> {
    let words = unique_words(text.split(','));
    if let Some(long) = words.iter().find(|word| !fits(word)) {
        return Err(AmountWordsError::TooLong(long.clone()));
    }
    if words.len() > MAX_AMOUNT_WORDS {
        return Err(AmountWordsError::TooMany);
    }
    Ok(words)
}

/// The words as the text box shows them: `PayPal, Venmo, Square`.
#[must_use]
pub fn format_amount_words(words: &[String]) -> String {
    words.join(", ")
}

/// Stored words brought within the rules [`parse_amount_words`] checks,
/// without refusing: trimmed, blank ones, repeats and words over
/// [`MAX_AMOUNT_WORD_CHARS`] characters dropped, then the first
/// [`MAX_AMOUNT_WORDS`] kept.
#[must_use]
pub fn clean_amount_words(words: &[String]) -> Vec<String> {
    let mut words = unique_words(words.iter().map(String::as_str));
    words.retain(|word| fits(word));
    words.truncate(MAX_AMOUNT_WORDS);
    words
}

/// Trimmed, non-blank words, without repeats ignoring case (first kept).
fn unique_words<'a>(words: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut unique: Vec<String> = Vec::new();
    for word in words.map(str::trim).filter(|word| !word.is_empty()) {
        if !unique.iter().any(|kept| names_match(kept, word)) {
            unique.push(word.to_owned());
        }
    }
    unique
}

/// Whether `word` is short enough to keep.
fn fits(word: &str) -> bool {
    word.chars().count() <= MAX_AMOUNT_WORD_CHARS
}

/// The key two descriptions share when they match, ignoring the amount:
/// trimmed and lowercased. Blank descriptions never match anything (see
/// [`AmountRule::same_description`]), but still have a key (the empty
/// string), so callers indexing by key must skip blank ones.
///
/// ```
/// use txn_core::bulk::description_key;
///
/// assert_eq!(description_key("  NGRID Bill "), "ngrid bill");
/// ```
#[must_use]
pub fn description_key(memo: &str) -> String {
    memo.trim().to_lowercase()
}

/// The other transactions with the same description as `txn` under `rule`.
#[must_use]
pub fn matching<'a>(
    transactions: &'a [Transaction],
    txn: &Transaction,
    rule: &AmountRule,
) -> Vec<&'a Transaction> {
    transactions
        .iter()
        .filter(|other| {
            other.id != txn.id
                && rule.same_description(&txn.memo, txn.amount, &other.memo, other.amount)
        })
        .collect()
}

/// Which matches the edit dialog's "Also apply" copies an edit to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BulkScope {
    /// Every match; a changed amount is never copied.
    #[default]
    All,
    /// "Only this and later ones": matches dated on or after the edited
    /// transaction's date **as saved** (its original date, or the new one
    /// when the dialog changes it). A changed amount is copied too.
    ThisAndLater,
}

impl BulkScope {
    /// Whether a match dated `date` is in scope when the edited transaction
    /// is saved with date `edited`.
    #[must_use]
    pub fn includes(self, date: NaiveDate, edited: NaiveDate) -> bool {
        match self {
            Self::All => true,
            Self::ThisAndLater => date >= edited,
        }
    }

    /// Whether a changed amount is copied to the matches.
    #[must_use]
    pub const fn copies_amount(self) -> bool {
        matches!(self, Self::ThisAndLater)
    }
}

/// The other transactions with the same description as `original` (under
/// `rule`) that an edit saved with date `edited` copies to under `scope`.
#[must_use]
pub fn matching_in<'a>(
    transactions: &'a [Transaction],
    original: &Transaction,
    edited: NaiveDate,
    scope: BulkScope,
    rule: &AmountRule,
) -> Vec<&'a Transaction> {
    matching(transactions, original, rule)
        .into_iter()
        .filter(|txn| scope.includes(txn.date, edited))
        .collect()
}

/// Label of the "apply to matching" option for `txn`, e.g. `Also apply to 4
/// other transactions with this description`; `None` when nothing matches.
/// Counts every match ([`BulkScope::All`]); see [`apply_label_for`].
#[must_use]
pub fn apply_label(
    transactions: &[Transaction],
    txn: &Transaction,
    rule: &AmountRule,
) -> Option<String> {
    let count = matching(transactions, txn, rule).len();
    (count > 0).then(|| messages::also_apply(count, rule.needs_same_amount(&txn.memo), false))
}

/// Label of the "apply to matching" option while `original` is being
/// edited into `draft`, counting the matches in `scope` (dated on or after
/// `draft.date` for [`BulkScope::ThisAndLater`]), e.g. `Also apply to 2
/// other transactions with this description, amount included` when the
/// scope copies a changed amount. `None` when nothing matches at all (the
/// option is hidden); the count may be 0 under
/// [`BulkScope::ThisAndLater`].
#[must_use]
pub fn apply_label_for(
    transactions: &[Transaction],
    original: &Transaction,
    draft: &TransactionDraft,
    scope: BulkScope,
    rule: &AmountRule,
) -> Option<String> {
    if matching(transactions, original, rule).is_empty() {
        return None;
    }
    let count = matching_in(transactions, original, draft.date, scope, rule).len();
    let amount = scope.copies_amount() && draft.amount != original.amount;
    Some(messages::also_apply(
        count,
        rule.needs_same_amount(&original.memo),
        amount,
    ))
}

/// The fields of an edit to copy to other transactions; `None` fields are
/// left as they are. Dates are never copied; the amount only with
/// [`BulkScope::ThisAndLater`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulkEdit {
    /// Transactions to change.
    pub ids: Vec<TransactionId>,
    /// New description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memo: Option<String>,
    /// New category name (created if new; blank means "Other").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// New source account name (created if new).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_account: Option<String>,
    /// New destination account name (created if new).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_account: Option<String>,
    /// New amount (only planned with [`BulkScope::ThisAndLater`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<Money>,
}

impl BulkEdit {
    /// The changes `draft` makes to `original`, for every other transaction
    /// matching `original` under `rule`: [`BulkEdit::plan_in`] with
    /// [`BulkScope::All`].
    #[must_use]
    pub fn plan(
        original: &Transaction,
        draft: &TransactionDraft,
        transactions: &[Transaction],
        rule: &AmountRule,
    ) -> Option<Self> {
        Self::plan_in(original, draft, transactions, BulkScope::All, rule)
    }

    /// The changes `draft` makes to `original`, for the other transactions
    /// matching `original` (under `rule`) in `scope` ([`matching_in`]). Only fields that
    /// changed are copied; the amount only when the scope
    /// [copies it](BulkScope::copies_amount). Matches the change would leave
    /// with the same From and To account are left out.
    ///
    /// `None` when nothing in scope matches or no copied field changed (e.g.
    /// only the date was edited).
    #[must_use]
    pub fn plan_in(
        original: &Transaction,
        draft: &TransactionDraft,
        transactions: &[Transaction],
        scope: BulkScope,
        rule: &AmountRule,
    ) -> Option<Self> {
        let changed =
            |new: &str, old: &str| (!names_match(new, old)).then(|| new.trim().to_owned());
        let memo =
            (draft.memo.trim() != original.memo.trim()).then(|| draft.memo.trim().to_owned());
        let category = changed(draft.category_name(), &original.category.name);
        let from_account = changed(&draft.from_account, &original.from.name);
        let to_account = changed(&draft.to_account, &original.to.name);
        let amount =
            (scope.copies_amount() && draft.amount != original.amount).then_some(draft.amount);
        if memo.is_none()
            && category.is_none()
            && from_account.is_none()
            && to_account.is_none()
            && amount.is_none()
        {
            return None;
        }
        let ids: Vec<TransactionId> = matching_in(transactions, original, draft.date, scope, rule)
            .into_iter()
            .filter(|txn| {
                let from = from_account.as_deref().unwrap_or(&txn.from.name);
                let to = to_account.as_deref().unwrap_or(&txn.to.name);
                !names_match(from, to)
            })
            .map(|txn| txn.id)
            .collect();
        if ids.is_empty() {
            return None;
        }
        Some(Self {
            ids,
            memo,
            category,
            from_account,
            to_account,
            amount,
        })
    }
}

/// An edited transaction plus the edit to copy to its matches, as sent to
/// `PUT /api/transactions/{id}/matching`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateWithMatching {
    /// The edited transaction's new values.
    pub draft: TransactionDraft,
    /// What to copy to the matching transactions.
    pub bulk: BulkEdit,
    /// Which matches: the server copies only to listed ones in scope (dated
    /// on or after `draft.date` for [`BulkScope::ThisAndLater`]) and never
    /// copies the amount for [`BulkScope::All`]. Missing means `All`, as
    /// before the scope existed.
    #[serde(default)]
    pub scope: BulkScope,
}

/// Response to [`UpdateWithMatching`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdatedWithMatching {
    /// The edited transaction as saved.
    pub transaction: Transaction,
    /// How many matching transactions were changed.
    pub matching: u64,
}

/// Most example descriptions a [`RenamePreview`] lists.
pub const RENAME_EXAMPLES: usize = 5;

/// Why a [`DescriptionRename`] can't run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RenameError {
    /// No pattern was typed.
    #[error("type a pattern to match")]
    BlankPattern,
    /// The pattern is not a valid regular expression.
    #[error("the pattern is not valid: {0}")]
    Pattern(String),
    /// No new description was typed.
    #[error("type the new description")]
    BlankDescription,
    /// No description matches the pattern.
    #[error("no description matches the pattern")]
    NoMatches,
    /// Every matching description already reads the new description.
    #[error("every matching transaction already has that description")]
    NothingToChange,
    /// No new account name was typed.
    #[error("type the new name")]
    BlankName,
    /// No account name matches the pattern.
    #[error("no account name matches the pattern")]
    NoAccounts,
    /// The only matching account already has the new name.
    #[error("that account already has that name")]
    NameUnchanged,
}

/// Replaces the description of every transaction whose whole description
/// matches a regular expression, ignoring case: `Amazon.*` changes "AMAZON
/// MKTP US*2K4" but not "Paid Amazon". Only the description changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DescriptionRename {
    /// Regular expression the whole description must match.
    pub pattern: String,
    /// The new description.
    pub description: String,
}

/// What a [`DescriptionRename`] would change, shown before running it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenamePreview {
    /// Transactions whose description matches.
    pub matches: usize,
    /// Matches whose description would actually change.
    pub changes: usize,
    /// Up to [`RENAME_EXAMPLES`] distinct matching descriptions, in table order.
    pub examples: Vec<String>,
}

impl RenamePreview {
    /// e.g. `Matches 12 transactions: "AMAZON MKTP", "Amazon.com"…`.
    #[must_use]
    pub fn note(&self) -> String {
        self.note_for("transaction")
    }

    /// Like [`RenamePreview::note`], counting `noun`s, e.g. `Matches 3 rows: …`.
    #[must_use]
    pub fn note_for(&self, noun: &str) -> String {
        let examples: Vec<String> = self.examples.iter().map(|e| format!("\"{e}\"")).collect();
        let more = if self.examples.len() == RENAME_EXAMPLES {
            "…"
        } else {
            ""
        };
        format!(
            "Matches {}: {}{more}",
            plural(self.matches, noun),
            examples.join(", ")
        )
    }
}

impl DescriptionRename {
    fn regex(&self) -> Result<Regex, RenameError> {
        let pattern = self.pattern.trim();
        if pattern.is_empty() {
            return Err(RenameError::BlankPattern);
        }
        RegexBuilder::new(&format!("^(?:{pattern})$"))
            .case_insensitive(true)
            .build()
            .map_err(|e| RenameError::Pattern(first_line(&e.to_string())))
    }

    /// The transactions whose whole description matches the pattern.
    ///
    /// # Errors
    ///
    /// [`RenameError::BlankPattern`] or [`RenameError::Pattern`].
    pub fn matching<'a>(
        &self,
        transactions: &'a [Transaction],
    ) -> Result<Vec<&'a Transaction>, RenameError> {
        let regex = self.regex()?;
        Ok(transactions
            .iter()
            .filter(|t| regex.is_match(t.memo.trim()))
            .collect())
    }

    /// Indexes of the `memos` that match the pattern as a whole.
    ///
    /// # Errors
    ///
    /// [`RenameError::BlankPattern`] or [`RenameError::Pattern`].
    pub fn matching_memos(&self, memos: &[&str]) -> Result<Vec<usize>, RenameError> {
        let regex = self.regex()?;
        Ok(memos
            .iter()
            .enumerate()
            .filter(|(_, memo)| regex.is_match(memo.trim()))
            .map(|(i, _)| i)
            .collect())
    }

    /// What the rename would change among `memos` (descriptions of
    /// transactions or of import rows).
    ///
    /// # Errors
    ///
    /// As [`DescriptionRename::matching_memos`], plus [`RenameError::NoMatches`].
    pub fn preview_memos(&self, memos: &[&str]) -> Result<RenamePreview, RenameError> {
        let found = self.matching_memos(memos)?;
        if found.is_empty() {
            return Err(RenameError::NoMatches);
        }
        let new = self.description.trim();
        let mut examples: Vec<String> = Vec::new();
        for &i in &found {
            let memo = memos[i].trim();
            if examples.len() < RENAME_EXAMPLES && !examples.iter().any(|e| e == memo) {
                examples.push(memo.to_owned());
            }
        }
        Ok(RenamePreview {
            matches: found.len(),
            changes: found.iter().filter(|&&i| memos[i].trim() != new).count(),
            examples,
        })
    }

    /// Indexes of the `memos` the rename changes: matches that don't
    /// already read the new description.
    ///
    /// # Errors
    ///
    /// As [`DescriptionRename::preview_memos`], plus
    /// [`RenameError::BlankDescription`] and [`RenameError::NothingToChange`].
    pub fn plan_memos(&self, memos: &[&str]) -> Result<Vec<usize>, RenameError> {
        let new = self.description.trim();
        let found = self.matching_memos(memos)?;
        if new.is_empty() {
            return Err(RenameError::BlankDescription);
        }
        if found.is_empty() {
            return Err(RenameError::NoMatches);
        }
        let changed: Vec<usize> = found
            .into_iter()
            .filter(|&i| memos[i].trim() != new)
            .collect();
        if changed.is_empty() {
            return Err(RenameError::NothingToChange);
        }
        Ok(changed)
    }

    /// What running the rename on `transactions` would change.
    ///
    /// # Errors
    ///
    /// As [`DescriptionRename::preview_memos`].
    pub fn preview(&self, transactions: &[Transaction]) -> Result<RenamePreview, RenameError> {
        self.preview_memos(&memos_of(transactions))
    }

    /// The edit to save: the new description for every match that doesn't
    /// already have it.
    ///
    /// # Errors
    ///
    /// As [`DescriptionRename::plan_memos`].
    pub fn plan(&self, transactions: &[Transaction]) -> Result<BulkEdit, RenameError> {
        let ids = self
            .plan_memos(&memos_of(transactions))?
            .into_iter()
            .map(|i| transactions[i].id)
            .collect();
        Ok(BulkEdit {
            ids,
            memo: Some(self.description.trim().to_owned()),
            ..BulkEdit::default()
        })
    }

    /// Confirmation before running `plan`: `Change the description of 12
    /// transactions matching "Amazon.*" to "Amazon"?`.
    #[must_use]
    pub fn confirm(&self, plan: &BulkEdit) -> String {
        format!(
            "Change the description of {} matching \"{}\" to \"{}\"?",
            plural(plan.ids.len(), "transaction"),
            self.pattern.trim(),
            self.description.trim()
        )
    }
}

fn memos_of(transactions: &[Transaction]) -> Vec<&str> {
    transactions.iter().map(|t| t.memo.as_str()).collect()
}

/// Status after a description rename changed `changed` import rows.
#[must_use]
pub fn rows_renamed(changed: usize, description: &str) -> String {
    format!(
        "Changed the description of {} to \"{}\"",
        plural(changed, "row"),
        description.trim()
    )
}

/// Status after a description rename changed `changed` transactions.
#[must_use]
pub fn descriptions_renamed(changed: u64, description: &str) -> String {
    let count = usize::try_from(changed).unwrap_or(usize::MAX);
    format!(
        "Changed the description of {} to \"{}\"",
        plural(count, "transaction"),
        description.trim()
    )
}

/// Response to `PUT /api/transactions/bulk`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulkEdited {
    /// How many transactions changed.
    pub changed: u64,
}

/// The first line of a (possibly multi-line) regex error.
fn first_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .rfind(|line| line.starts_with("error:"))
        .map_or_else(
            || text.lines().next().unwrap_or_default().trim().to_owned(),
            |line| line.trim_start_matches("error:").trim().to_owned(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Account;
    use crate::model::fixtures::{account, category, date, transaction};

    fn checking() -> Account {
        account(1, "Checking")
    }

    fn card() -> Account {
        account(2, "Card")
    }

    fn grid() -> Account {
        account(3, "NGRID36")
    }

    /// Three grid bills (two from Checking, one from the card), a coffee and
    /// two `PayPal` debits.
    fn transactions() -> Vec<Transaction> {
        let t = |id, memo: &str, cents, from: &Account, to: &Account| {
            transaction(id, date(2026, 11, 1), memo, cents, from, to)
        };
        vec![
            t(1, "NGRID36 BILL PAYMENT", 12_000, &checking(), &grid()),
            t(2, " ngrid36 bill payment ", 13_000, &checking(), &grid()),
            t(3, "NGRID36 BILL PAYMENT", 12_500, &card(), &grid()),
            t(4, "Coffee", 500, &checking(), &account(4, "Cafe")),
            t(
                5,
                "PAYPAL *INST XFER",
                1_599,
                &checking(),
                &account(5, "PayPal"),
            ),
            t(
                6,
                "PAYPAL *INST XFER",
                4_210,
                &checking(),
                &account(5, "PayPal"),
            ),
            t(
                7,
                "paypal *inst xfer",
                1_599,
                &checking(),
                &account(5, "PayPal"),
            ),
        ]
    }

    fn draft_of(txn: &Transaction) -> TransactionDraft {
        TransactionDraft {
            date: txn.date,
            memo: txn.memo.clone(),
            amount: txn.amount,
            category: txn.category.name.clone(),
            from_account: txn.from.name.clone(),
            to_account: txn.to.name.clone(),
            from_cleared: txn.from_cleared,
            to_cleared: txn.to_cleared,
        }
    }

    fn paypal() -> AmountRule {
        AmountRule::default()
    }

    fn ids(found: &[&Transaction]) -> Vec<i64> {
        found.iter().map(|t| t.id.0).collect()
    }

    mod description_key {
        use super::*;

        #[test]
        fn ignores_case_and_surrounding_spaces() {
            assert_eq!(description_key("  NGrid Bill "), "ngrid bill");
        }

        #[test]
        fn blank_description_has_an_empty_key() {
            assert_eq!(description_key("   "), "");
        }

        #[test]
        fn equal_keys_mean_same_description() {
            let amount = Money::from_cents(100);
            assert_eq!(
                description_key("A b") == description_key(" a B"),
                paypal().same_description("A b", amount, " a B", amount)
            );
        }
    }

    mod amount_rule {
        use super::*;

        /// Two Venmo payments with different amounts, as rows 8 and 9.
        fn with_venmo() -> Vec<Transaction> {
            let mut all = transactions();
            let venmo = account(6, "Venmo");
            all.push(transaction(
                8,
                date(2026, 11, 2),
                "VENMO *PAYMENT",
                2_000,
                &checking(),
                &venmo,
            ));
            all.push(transaction(
                9,
                date(2026, 11, 3),
                "venmo *payment",
                3_000,
                &checking(),
                &venmo,
            ));
            all
        }

        #[test]
        fn default_is_paypal() {
            assert_eq!(AmountRule::default(), AmountRule::new(&["PayPal"]));
        }

        #[test]
        fn words_match_ignoring_case_and_spaces() {
            assert!(AmountRule::new(&[" VenMo "]).needs_same_amount("Paid venmo friend"));
        }

        #[test]
        fn blank_words_match_nothing() {
            assert!(!AmountRule::new(&["", "  "]).needs_same_amount("Coffee"));
        }

        #[test]
        fn a_user_word_needs_the_same_amount() {
            let all = with_venmo();
            let rule = AmountRule::new(&["PayPal", "Venmo"]);
            assert_eq!(ids(&matching(&all, &all[7], &rule)), Vec::<i64>::new());
        }

        #[test]
        fn without_the_word_different_amounts_match() {
            let all = with_venmo();
            assert_eq!(ids(&matching(&all, &all[7], &paypal())), [9]);
        }

        #[test]
        fn removing_paypal_lets_paypal_amounts_differ() {
            let all = transactions();
            let rule = AmountRule::new::<String>(&[]);
            assert_eq!(ids(&matching(&all, &all[4], &rule)), [6, 7]);
        }

        #[test]
        fn label_follows_the_rule() {
            let all = transactions();
            let rule = AmountRule::new::<String>(&[]);
            assert_eq!(
                apply_label(&all, &all[4], &rule),
                Some("Also apply to 2 other transactions with this description".into())
            );
        }

        #[test]
        fn plan_follows_the_rule() {
            let all = with_venmo();
            let mut draft = draft_of(&all[7]);
            draft.category = "Gifts".into();
            let rule = AmountRule::new(&["venmo"]);
            assert_eq!(BulkEdit::plan(&all[7], &draft, &all, &rule), None);
        }

        #[test]
        fn label_for_mentions_the_amount_under_a_user_word() {
            let mut all = with_venmo();
            all[8].amount = all[7].amount;
            let draft = draft_of(&all[7]);
            let rule = AmountRule::new(&["venmo"]);
            assert_eq!(
                apply_label_for(&all, &all[7], &draft, BulkScope::All, &rule).as_deref(),
                Some("Also apply to 1 other transaction with this description and amount")
            );
        }
    }

    mod amount_words {
        use super::*;

        fn words(list: &[&str]) -> Vec<String> {
            list.iter().map(|&w| w.to_owned()).collect()
        }

        #[test]
        fn parse_splits_on_commas_and_trims() {
            assert_eq!(
                parse_amount_words(" PayPal ,Venmo, Square "),
                Ok(words(&["PayPal", "Venmo", "Square"]))
            );
        }

        #[test]
        fn parse_drops_blanks_and_repeats_ignoring_case() {
            assert_eq!(
                parse_amount_words("PayPal,, ,paypal, PAYPAL ,Venmo"),
                Ok(words(&["PayPal", "Venmo"]))
            );
        }

        #[test]
        fn parse_blank_text_is_an_empty_list() {
            assert_eq!(parse_amount_words("  , "), Ok(Vec::new()));
        }

        #[test]
        fn parse_allows_twenty_words() {
            let text: Vec<String> = (0..20).map(|i| format!("w{i}")).collect();
            assert_eq!(parse_amount_words(&text.join(",")).map(|w| w.len()), Ok(20));
        }

        #[test]
        fn parse_refuses_more_than_twenty_words() {
            let text: Vec<String> = (0..21).map(|i| format!("w{i}")).collect();
            assert_eq!(
                parse_amount_words(&text.join(",")),
                Err(AmountWordsError::TooMany)
            );
        }

        #[test]
        fn parse_allows_forty_characters() {
            let word = "x".repeat(40);
            assert_eq!(parse_amount_words(&word), Ok(vec![word]));
        }

        #[test]
        fn parse_refuses_a_longer_word() {
            let word = "é".repeat(41);
            assert_eq!(
                parse_amount_words(&format!("PayPal, {word} ")),
                Err(AmountWordsError::TooLong(word))
            );
        }

        #[test]
        fn errors_read_from_messages() {
            assert_eq!(
                (
                    AmountWordsError::TooMany.to_string(),
                    AmountWordsError::TooLong("abc".into()).to_string()
                ),
                (
                    messages::too_many_amount_words(),
                    messages::amount_word_too_long("abc")
                )
            );
        }

        #[test]
        fn format_joins_with_commas() {
            assert_eq!(
                format_amount_words(&words(&["PayPal", "Venmo", "Square"])),
                "PayPal, Venmo, Square"
            );
        }

        #[test]
        fn format_then_parse_round_trips() {
            let list = words(&["PayPal", "Venmo"]);
            assert_eq!(parse_amount_words(&format_amount_words(&list)), Ok(list));
        }

        #[test]
        fn clean_trims_and_drops_blanks_repeats_and_long_words() {
            let long = "x".repeat(41);
            assert_eq!(
                clean_amount_words(&words(&[" Venmo ", "", "venmo", &long, "PayPal"])),
                words(&["Venmo", "PayPal"])
            );
        }

        #[test]
        fn clean_keeps_the_first_twenty() {
            let list: Vec<String> = (0..25).map(|i| format!("w{i}")).collect();
            assert_eq!(clean_amount_words(&list), list[..20]);
        }
    }

    mod matching {
        use super::*;

        #[test]
        fn finds_other_transactions_with_the_same_description() {
            let all = transactions();
            assert_eq!(ids(&matching(&all, &all[0], &paypal())), [2, 3]);
        }

        #[test]
        fn paypal_also_needs_the_same_amount() {
            let all = transactions();
            assert_eq!(ids(&matching(&all, &all[4], &paypal())), [7]);
        }

        #[test]
        fn blank_descriptions_match_nothing() {
            let mut all = transactions();
            all[3].memo = String::new();
            all[0].memo = " ".into();
            assert_eq!(ids(&matching(&all, &all[3], &paypal())), Vec::<i64>::new());
        }

        #[test]
        fn label_counts_other_transactions() {
            let all = transactions();
            assert_eq!(
                apply_label(&all, &all[0], &paypal()),
                Some("Also apply to 2 other transactions with this description".into())
            );
        }

        #[test]
        fn paypal_label_mentions_the_amount() {
            let all = transactions();
            assert_eq!(
                apply_label(&all, &all[4], &paypal()),
                Some("Also apply to 1 other transaction with this description and amount".into())
            );
        }

        #[test]
        fn no_label_without_matches() {
            let all = transactions();
            assert_eq!(apply_label(&all, &all[3], &paypal()), None);
        }
    }

    mod rename {
        use super::*;

        fn rename(pattern: &str, description: &str) -> DescriptionRename {
            DescriptionRename {
                pattern: pattern.into(),
                description: description.into(),
            }
        }

        /// Amazon rows plus one that only mentions Amazon.
        fn amazon() -> Vec<Transaction> {
            let t = |id, memo: &str| {
                transaction(id, date(2026, 11, 1), memo, 100, &checking(), &card())
            };
            vec![
                t(1, "AMAZON MKTP US*2K4"),
                t(2, "Amazon.com"),
                t(3, "Paid Amazon"),
                t(4, "Amazon"),
                t(5, "AMAZON MKTP US*2K4"),
            ]
        }

        #[test]
        fn whole_description_must_match_ignoring_case() {
            let all = amazon();
            assert_eq!(
                ids(&rename("amazon.*", "Amazon").matching(&all).unwrap()),
                [1, 2, 4, 5]
            );
        }

        #[test]
        fn plan_skips_descriptions_already_renamed() {
            let all = amazon();
            assert_eq!(
                rename("Amazon.*", " Amazon ").plan(&all),
                Ok(BulkEdit {
                    ids: vec![TransactionId(1), TransactionId(2), TransactionId(5)],
                    memo: Some("Amazon".into()),
                    ..BulkEdit::default()
                })
            );
        }

        #[test]
        fn invalid_pattern_is_reported() {
            let all = amazon();
            assert!(matches!(
                rename("Amazon(", "x").plan(&all),
                Err(RenameError::Pattern(_))
            ));
        }

        #[test]
        fn blank_pattern_is_refused() {
            assert_eq!(
                rename(" ", "x").plan(&amazon()),
                Err(RenameError::BlankPattern)
            );
        }

        #[test]
        fn blank_description_is_refused() {
            assert_eq!(
                rename("Amazon.*", " ").plan(&amazon()),
                Err(RenameError::BlankDescription)
            );
        }

        #[test]
        fn no_matches_is_refused() {
            assert_eq!(
                rename("Netflix", "x").plan(&amazon()),
                Err(RenameError::NoMatches)
            );
        }

        #[test]
        fn nothing_to_change_is_refused() {
            assert_eq!(
                rename("amazon", "Amazon").plan(&amazon()),
                Err(RenameError::NothingToChange)
            );
        }

        #[test]
        fn preview_counts_and_lists_distinct_examples() {
            assert_eq!(
                rename("Amazon.*", "Amazon").preview(&amazon()),
                Ok(RenamePreview {
                    matches: 4,
                    changes: 3,
                    examples: vec![
                        "AMAZON MKTP US*2K4".into(),
                        "Amazon.com".into(),
                        "Amazon".into()
                    ],
                })
            );
        }

        #[test]
        fn preview_note() {
            let preview = rename("Amazon.*", "Amazon").preview(&amazon()).unwrap();
            assert_eq!(
                preview.note(),
                "Matches 4 transactions: \"AMAZON MKTP US*2K4\", \"Amazon.com\", \"Amazon\""
            );
        }

        #[test]
        fn confirmation_names_count_pattern_and_description() {
            let rename = rename("Amazon.*", "Amazon");
            let plan = rename.plan(&amazon()).unwrap();
            assert_eq!(
                rename.confirm(&plan),
                "Change the description of 3 transactions matching \"Amazon.*\" to \"Amazon\"?"
            );
        }

        #[test]
        fn status_message() {
            assert_eq!(
                descriptions_renamed(3, "Amazon"),
                "Changed the description of 3 transactions to \"Amazon\""
            );
        }
    }

    mod plan {
        use super::*;

        #[test]
        fn copies_only_changed_fields() {
            let all = transactions();
            let mut draft = draft_of(&all[0]);
            draft.to_account = "National Grid".into();
            draft.category = "Utilities".into();
            assert_eq!(
                BulkEdit::plan(&all[0], &draft, &all, &paypal()),
                Some(BulkEdit {
                    ids: vec![TransactionId(2), TransactionId(3)],
                    memo: None,
                    category: Some("Utilities".into()),
                    from_account: None,
                    to_account: Some("National Grid".into()),
                    amount: None,
                })
            );
        }

        #[test]
        fn copies_a_changed_description() {
            let all = transactions();
            let mut draft = draft_of(&all[0]);
            draft.memo = "National Grid bill".into();
            let plan = BulkEdit::plan(&all[0], &draft, &all, &paypal()).unwrap();
            assert_eq!(plan.memo.as_deref(), Some("National Grid bill"));
        }

        #[test]
        fn case_change_of_an_account_is_not_a_change() {
            let all = transactions();
            let mut draft = draft_of(&all[0]);
            draft.from_account = "checking".into();
            assert_eq!(BulkEdit::plan(&all[0], &draft, &all, &paypal()), None);
        }

        #[test]
        fn date_and_amount_changes_are_not_copied() {
            let all = transactions();
            let mut draft = draft_of(&all[0]);
            draft.date = date(2027, 1, 1);
            draft.amount = Money::from_cents(1);
            assert_eq!(BulkEdit::plan(&all[0], &draft, &all, &paypal()), None);
        }

        #[test]
        fn nothing_matching_means_no_plan() {
            let all = transactions();
            let mut draft = draft_of(&all[3]);
            draft.category = "Food".into();
            assert_eq!(BulkEdit::plan(&all[3], &draft, &all, &paypal()), None);
        }

        #[test]
        fn blank_category_is_copied_as_other() {
            let mut all = transactions();
            all[0].category = category(5, "Utilities");
            let mut draft = draft_of(&all[0]);
            draft.category = String::new();
            let plan = BulkEdit::plan(&all[0], &draft, &all, &paypal()).unwrap();
            assert_eq!(plan.category.as_deref(), Some("Other"));
        }

        #[test]
        fn leaves_out_matches_that_would_have_the_same_account_twice() {
            let all = transactions();
            let mut draft = draft_of(&all[0]);
            draft.to_account = "Card".into();
            let plan = BulkEdit::plan(&all[0], &draft, &all, &paypal()).unwrap();
            assert_eq!(plan.ids, [TransactionId(2)]);
        }

        #[test]
        fn paypal_plan_only_touches_same_amount() {
            let all = transactions();
            let mut draft = draft_of(&all[4]);
            draft.to_account = "Spotify".into();
            assert_eq!(
                BulkEdit::plan(&all[4], &draft, &all, &paypal())
                    .unwrap()
                    .ids,
                [TransactionId(7)]
            );
        }

        #[test]
        fn unset_fields_are_left_out_of_json() {
            let edit = BulkEdit {
                ids: vec![TransactionId(2)],
                category: Some("Utilities".into()),
                ..BulkEdit::default()
            };
            assert_eq!(
                serde_json::to_string(&edit).unwrap(),
                r#"{"ids":[2],"category":"Utilities"}"#
            );
        }
    }

    mod scope {
        use super::*;

        /// Rent on the 1st of Oct, Nov, Dec and Jan; the one in Nov is edited.
        fn rents() -> Vec<Transaction> {
            let t = |id, day| {
                transaction(
                    id,
                    day,
                    "RENT",
                    150_000,
                    &checking(),
                    &account(6, "Landlord"),
                )
            };
            vec![
                t(1, date(2026, 10, 1)),
                t(2, date(2026, 11, 1)),
                t(3, date(2026, 12, 1)),
                t(4, date(2027, 1, 1)),
            ]
        }

        #[test]
        fn this_and_later_plans_only_later_matches() {
            let all = rents();
            let mut draft = draft_of(&all[1]);
            draft.category = "Housing".into();
            let plan = BulkEdit::plan_in(&all[1], &draft, &all, BulkScope::ThisAndLater, &paypal())
                .unwrap();
            assert_eq!(plan.ids, [TransactionId(3), TransactionId(4)]);
        }

        #[test]
        fn this_and_later_uses_the_new_date() {
            let all = rents();
            let mut draft = draft_of(&all[1]);
            draft.category = "Housing".into();
            draft.date = date(2026, 12, 15);
            let plan = BulkEdit::plan_in(&all[1], &draft, &all, BulkScope::ThisAndLater, &paypal())
                .unwrap();
            assert_eq!(plan.ids, [TransactionId(4)]);
        }

        #[test]
        fn this_and_later_includes_the_same_day() {
            let all = rents();
            let mut draft = draft_of(&all[1]);
            draft.category = "Housing".into();
            draft.date = date(2026, 12, 1);
            let plan = BulkEdit::plan_in(&all[1], &draft, &all, BulkScope::ThisAndLater, &paypal())
                .unwrap();
            assert_eq!(plan.ids, [TransactionId(3), TransactionId(4)]);
        }

        #[test]
        fn this_and_later_copies_a_changed_amount() {
            let all = rents();
            let mut draft = draft_of(&all[1]);
            draft.amount = Money::from_cents(160_000);
            let plan = BulkEdit::plan_in(&all[1], &draft, &all, BulkScope::ThisAndLater, &paypal())
                .unwrap();
            assert_eq!(plan.amount, Some(Money::from_cents(160_000)));
        }

        #[test]
        fn all_never_copies_the_amount() {
            let all = rents();
            let mut draft = draft_of(&all[1]);
            draft.amount = Money::from_cents(160_000);
            assert_eq!(
                BulkEdit::plan_in(&all[1], &draft, &all, BulkScope::All, &paypal()),
                None
            );
        }

        #[test]
        fn unchanged_amount_is_not_copied() {
            let all = rents();
            let mut draft = draft_of(&all[1]);
            draft.category = "Housing".into();
            let plan = BulkEdit::plan_in(&all[1], &draft, &all, BulkScope::ThisAndLater, &paypal())
                .unwrap();
            assert_eq!(plan.amount, None);
        }

        #[test]
        fn nothing_later_means_no_plan() {
            let all = rents();
            let mut draft = draft_of(&all[3]);
            draft.category = "Housing".into();
            assert_eq!(
                BulkEdit::plan_in(&all[3], &draft, &all, BulkScope::ThisAndLater, &paypal()),
                None
            );
        }

        #[test]
        fn label_counts_matches_in_scope() {
            let all = rents();
            let draft = draft_of(&all[1]);
            assert_eq!(
                apply_label_for(&all, &all[1], &draft, BulkScope::ThisAndLater, &paypal())
                    .as_deref(),
                Some("Also apply to 2 other transactions with this description")
            );
            assert_eq!(
                apply_label_for(&all, &all[1], &draft, BulkScope::All, &paypal()).as_deref(),
                Some("Also apply to 3 other transactions with this description")
            );
        }

        #[test]
        fn label_follows_a_changed_date() {
            let all = rents();
            let mut draft = draft_of(&all[1]);
            draft.date = date(2027, 2, 1);
            assert_eq!(
                apply_label_for(&all, &all[1], &draft, BulkScope::ThisAndLater, &paypal())
                    .as_deref(),
                Some("Also apply to 0 other transactions with this description")
            );
        }

        #[test]
        fn label_mentions_a_copied_amount() {
            let all = rents();
            let mut draft = draft_of(&all[1]);
            draft.amount = Money::from_cents(1);
            assert_eq!(
                apply_label_for(&all, &all[1], &draft, BulkScope::ThisAndLater, &paypal())
                    .as_deref(),
                Some("Also apply to 2 other transactions with this description, amount included")
            );
            assert_eq!(
                apply_label_for(&all, &all[1], &draft, BulkScope::All, &paypal()).as_deref(),
                Some("Also apply to 3 other transactions with this description")
            );
        }

        #[test]
        fn no_label_without_any_match() {
            let all = transactions();
            let draft = draft_of(&all[3]);
            assert_eq!(
                apply_label_for(&all, &all[3], &draft, BulkScope::ThisAndLater, &paypal()),
                None
            );
        }

        #[test]
        fn scope_defaults_to_all_in_json() {
            let body: UpdateWithMatching = serde_json::from_value(serde_json::json!({
                "draft": draft_of(&rents()[0]),
                "bulk": { "ids": [2] },
            }))
            .unwrap();
            assert_eq!(body.scope, BulkScope::All);
        }

        #[test]
        fn scope_json_is_snake_case() {
            assert_eq!(
                serde_json::to_string(&BulkScope::ThisAndLater).unwrap(),
                "\"this_and_later\""
            );
        }
    }
}
