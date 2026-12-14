//! Domain types shared by storage and every user interface.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::Money;
use crate::schedule::{Schedule, ScheduleError};

/// Name of the built-in category that cannot be edited or deleted.
///
/// Transactions and bills whose category is deleted are moved here.
pub const OTHER_CATEGORY: &str = "Other";

/// Name of the built-in category for starting balances, which cannot be
/// edited or deleted.
///
/// Transactions in it count toward balances but are left off the Details page.
pub const START_CATEGORY: &str = "Start";

macro_rules! id_type {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[cfg_attr(feature = "db", derive(sqlx::Type), sqlx(transparent))]
        #[serde(transparent)]
        pub struct $name(pub i64);

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.fmt(f)
            }
        }
    };
}

id_type!(
    /// Database id of a [`Category`].
    CategoryId
);
id_type!(
    /// Database id of an [`Account`].
    AccountId
);
id_type!(
    /// Database id of a [`Bill`].
    BillId
);
id_type!(
    /// Database id of a [`Transaction`].
    TransactionId
);
id_type!(
    /// Database id of a [`User`].
    UserId
);
id_type!(
    /// Database id of a [`Repeat`].
    RepeatId
);
id_type!(
    /// Database id of a [`Reconciliation`].
    ReconciliationId
);

/// An app account. Every transaction, bill, account and category belongs to
/// one user, and users never see each other's data.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "db", derive(sqlx::FromRow))]
pub struct User {
    /// Database id.
    pub id: UserId,
    /// Sign-in name, unique ignoring case.
    pub username: String,
}

/// A label used to group transactions, e.g. "Groceries".
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "db", derive(sqlx::FromRow))]
pub struct Category {
    /// Database id.
    pub id: CategoryId,
    /// Display name, unique ignoring case.
    pub name: String,
    /// `true` for the built-in [`OTHER_CATEGORY`] and [`START_CATEGORY`],
    /// which cannot be edited or deleted.
    pub is_protected: bool,
}

impl Category {
    /// Whether this is the built-in [`OTHER_CATEGORY`].
    #[must_use]
    pub fn is_other(&self) -> bool {
        self.is_protected && self.name == OTHER_CATEGORY
    }

    /// Whether this is the built-in [`START_CATEGORY`] for starting balances.
    #[must_use]
    pub fn is_start(&self) -> bool {
        self.is_protected && self.name == START_CATEGORY
    }
}

/// A place money moves from or to: a bank account, card, loan or payee.
///
/// Accounts are created automatically the first time a name is used on a
/// transaction or bill.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "db", derive(sqlx::FromRow))]
pub struct Account {
    /// Database id.
    pub id: AccountId,
    /// Display name, unique ignoring case.
    pub name: String,
    /// Whether the account counts toward balance totals on the Accounts page.
    ///
    /// Payees such as a grocery store are usually untracked.
    pub tracked: bool,
}

/// A saved movement of money from one account to another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transaction {
    /// Database id.
    pub id: TransactionId,
    /// Day the transaction applies to.
    pub date: NaiveDate,
    /// Free-form description.
    pub memo: String,
    /// Always positive; direction is given by `from` and `to`.
    pub amount: Money,
    /// Category the transaction is grouped under.
    pub category: Category,
    /// Account the money leaves.
    pub from: Account,
    /// Account the money enters.
    pub to: Account,
    /// The repeat this transaction is an occurrence of, if any.
    #[serde(default)]
    pub repeat: Option<RepeatId>,
    /// Whether this occurrence of a repeat was edited on its own. Editing or
    /// deleting the repeat leaves edited occurrences alone.
    #[serde(default)]
    pub repeat_edited: bool,
    /// Whether the From account's statement has confirmed this transaction.
    #[serde(default)]
    pub from_cleared: bool,
    /// Whether the To account's statement has confirmed this transaction.
    #[serde(default)]
    pub to_cleared: bool,
}

impl Transaction {
    /// The cleared mark of the side that is `account`: `None` when the
    /// account is on neither side.
    #[must_use]
    pub fn cleared_on(&self, account: AccountId) -> Option<bool> {
        if self.from.id == account {
            Some(self.from_cleared)
        } else if self.to.id == account {
            Some(self.to_cleared)
        } else {
            None
        }
    }

    /// The amount as it moves `account`'s balance: positive into it,
    /// negative out of it. `None` when the account is on neither side.
    #[must_use]
    pub fn signed_amount_for(&self, account: AccountId) -> Option<Money> {
        if self.to.id == account {
            Some(self.amount)
        } else if self.from.id == account {
            Some(-self.amount)
        } else {
            None
        }
    }
}

/// A finished reconciliation: `account` matched its statement's `balance`
/// as of `statement_date`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reconciliation {
    /// Database id.
    pub id: ReconciliationId,
    /// The account reconciled.
    pub account: AccountId,
    /// Closing date of the statement.
    pub statement_date: NaiveDate,
    /// Closing balance, signed as the app shows balances (a credit card you
    /// owe on is negative).
    pub balance: Money,
}

/// A repeating transaction kept as a rule. Its occurrences are ordinary
/// [`Transaction`]s generated up to [`horizon`](crate::schedule::horizon)
/// and linked back by [`Transaction::repeat`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repeat {
    /// Database id.
    pub id: RepeatId,
    /// Free-form description copied to every occurrence; may be empty.
    pub memo: String,
    /// Always positive.
    pub amount: Money,
    /// Category of every occurrence.
    pub category: Category,
    /// Account the money leaves.
    pub from: Account,
    /// Account the money enters.
    pub to: Account,
    /// First occurrence; later ones are counted from it.
    pub start: NaiveDate,
    /// How it repeats; `rule.until` is the last day an occurrence may fall
    /// on, `None` for no end.
    pub rule: Schedule,
    /// Occurrences up to this day have been generated (some may since have
    /// been deleted on their own).
    pub generated_through: NaiveDate,
}

impl Repeat {
    /// The first occurrence on or after `today`; `None` once it has ended.
    #[must_use]
    pub fn next_date(&self, today: NaiveDate) -> Option<NaiveDate> {
        self.rule.next_on_or_after(self.start, today)
    }
}

/// Data needed to create or replace a [`Repeat`]: the transaction to
/// repeat (its date is the first occurrence) and how it repeats.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepeatDraft {
    /// The transaction; `transaction.date` is the start.
    pub transaction: TransactionDraft,
    /// How it repeats.
    pub rule: Schedule,
}

impl RepeatDraft {
    /// The first occurrence.
    #[must_use]
    pub const fn start(&self) -> NaiveDate {
        self.transaction.date
    }

    /// Checks the draft can be saved.
    ///
    /// # Errors
    ///
    /// As [`TransactionDraft::validate`], plus [`ValidationError::Repeat`]
    /// for a zero period or an end before the start.
    pub fn validate(&self) -> Result<(), ValidationError> {
        self.transaction.validate()?;
        self.rule.validate(self.start())?;
        Ok(())
    }
}

/// A recurring payment template. Typing its memo on the entry page fills in
/// the rest of the transaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bill {
    /// Database id.
    pub id: BillId,
    /// Memo that triggers the bill; unique ignoring case.
    pub memo: String,
    /// Default amount.
    pub amount: Money,
    /// Default category.
    pub category: Category,
    /// Default source account, if any.
    pub from: Option<Account>,
    /// Default destination account, if any.
    pub to: Option<Account>,
}

/// Data needed to create or replace a [`Transaction`].
///
/// Account and category names that do not exist yet are created on save.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransactionDraft {
    /// Day the transaction applies to.
    pub date: NaiveDate,
    /// Free-form description; may be empty.
    pub memo: String,
    /// Must be positive.
    pub amount: Money,
    /// Category name; blank means [`OTHER_CATEGORY`].
    #[serde(default)]
    pub category: String,
    /// Source account name; must not be blank.
    pub from_account: String,
    /// Destination account name; must not be blank or equal to `from_account`.
    pub to_account: String,
    /// Cleared on the From account. Saving keeps it only while the From
    /// account stays the same.
    #[serde(default)]
    pub from_cleared: bool,
    /// Cleared on the To account. Saving keeps it only while the To account
    /// stays the same.
    #[serde(default)]
    pub to_cleared: bool,
}

/// Data needed to create or replace a [`Bill`].
///
/// Account and category names that do not exist yet are created on save.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BillDraft {
    /// Memo that triggers the bill; must not be blank.
    pub memo: String,
    /// Must be positive.
    pub amount: Money,
    /// Category name; blank means [`OTHER_CATEGORY`].
    #[serde(default)]
    pub category: String,
    /// Optional source account name.
    pub from_account: Option<String>,
    /// Optional destination account name.
    pub to_account: Option<String>,
}

/// A rule broken by a draft or name before it reaches the database.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
pub enum ValidationError {
    /// A required text field was empty.
    #[error("{0} is required")]
    Blank(String),
    /// The amount was zero or negative.
    #[error("amount must be greater than zero")]
    NonPositiveAmount,
    /// `from` and `to` name the same account.
    #[error("from and to must be different accounts")]
    SameAccount,
    /// The repeat options can't be used.
    #[error(transparent)]
    Repeat(#[from] ScheduleError),
    /// A transaction to clear isn't on the account being reconciled (or
    /// isn't the user's).
    #[error("{}", crate::messages::not_on_account(*.0))]
    NotOnAccount(TransactionId),
    /// The cleared balance after reconciling doesn't match the statement.
    #[error("{}", crate::messages::reconcile_mismatch(*.statement, *.cleared))]
    Unbalanced {
        /// The statement's balance.
        statement: Money,
        /// The account's cleared balance as of the statement date.
        cleared: Money,
    },
}

/// Returns `true` when two names refer to the same entity: equal after
/// trimming, ignoring case.
///
/// ```
/// assert!(txn_core::names_match(" Chase Credit Card", "chase credit card "));
/// ```
#[must_use]
pub fn names_match(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Trims `value` and rejects it when nothing is left.
///
/// # Errors
///
/// [`ValidationError::Blank`] naming `field` when `value` is blank.
pub fn require_name<'a>(value: &'a str, field: &str) -> Result<&'a str, ValidationError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        Err(ValidationError::Blank(field.to_owned()))
    } else {
        Ok(trimmed)
    }
}

/// Normalises an optional account name: blank becomes `None`.
fn optional_name(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|v| !v.is_empty())
}

/// Trimmed category name, or [`OTHER_CATEGORY`] when blank.
fn category_or_other(value: &str) -> &str {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        OTHER_CATEGORY
    } else {
        trimmed
    }
}

impl TransactionDraft {
    /// Checks the draft can be saved.
    ///
    /// # Errors
    ///
    /// - [`ValidationError::NonPositiveAmount`] if `amount <= 0`.
    /// - [`ValidationError::Blank`] if either account name is blank.
    /// - [`ValidationError::SameAccount`] if both names match.
    pub fn validate(&self) -> Result<(), ValidationError> {
        if !self.amount.is_positive() {
            return Err(ValidationError::NonPositiveAmount);
        }
        let from = require_name(&self.from_account, "from account")?;
        let to = require_name(&self.to_account, "to account")?;
        if names_match(from, to) {
            return Err(ValidationError::SameAccount);
        }
        Ok(())
    }

    /// Trimmed category name, or [`OTHER_CATEGORY`] when blank.
    #[must_use]
    pub fn category_name(&self) -> &str {
        category_or_other(&self.category)
    }
}

impl BillDraft {
    /// Checks the draft can be saved.
    ///
    /// # Errors
    ///
    /// - [`ValidationError::Blank`] if the memo is blank.
    /// - [`ValidationError::NonPositiveAmount`] if `amount <= 0`.
    /// - [`ValidationError::SameAccount`] if both accounts are set and match.
    pub fn validate(&self) -> Result<(), ValidationError> {
        require_name(&self.memo, "memo")?;
        if !self.amount.is_positive() {
            return Err(ValidationError::NonPositiveAmount);
        }
        if let (Some(from), Some(to)) = (self.from_name(), self.to_name())
            && names_match(from, to)
        {
            return Err(ValidationError::SameAccount);
        }
        Ok(())
    }

    /// Trimmed category name, or [`OTHER_CATEGORY`] when blank.
    #[must_use]
    pub fn category_name(&self) -> &str {
        category_or_other(&self.category)
    }

    /// Trimmed source account name, or `None` when unset or blank.
    #[must_use]
    pub fn from_name(&self) -> Option<&str> {
        optional_name(self.from_account.as_deref())
    }

    /// Trimmed destination account name, or `None` when unset or blank.
    #[must_use]
    pub fn to_name(&self) -> Option<&str> {
        optional_name(self.to_account.as_deref())
    }
}

#[cfg(test)]
pub(crate) mod fixtures {
    //! Builders shared by unit tests across the crate.

    use super::*;

    pub fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    pub fn category(id: i64, name: &str) -> Category {
        Category {
            id: CategoryId(id),
            name: name.to_owned(),
            is_protected: name == OTHER_CATEGORY || name == START_CATEGORY,
        }
    }

    pub fn account(id: i64, name: &str) -> Account {
        Account {
            id: AccountId(id),
            name: name.to_owned(),
            tracked: true,
        }
    }

    pub fn transaction(
        id: i64,
        date: NaiveDate,
        memo: &str,
        cents: i64,
        from: &Account,
        to: &Account,
    ) -> Transaction {
        Transaction {
            id: TransactionId(id),
            date,
            memo: memo.to_owned(),
            amount: Money::from_cents(cents),
            category: category(1, OTHER_CATEGORY),
            from: from.clone(),
            to: to.clone(),
            repeat: None,
            repeat_edited: false,
            from_cleared: false,
            to_cleared: false,
        }
    }

    /// A monthly repeat of `cents` from "Checking" to "Landlord" starting
    /// on `start`, with no end.
    pub fn repeat(id: i64, memo: &str, cents: i64, start: NaiveDate) -> Repeat {
        Repeat {
            id: RepeatId(id),
            memo: memo.to_owned(),
            amount: Money::from_cents(cents),
            category: category(1, OTHER_CATEGORY),
            from: account(1, "Checking"),
            to: account(2, "Landlord"),
            start,
            rule: Schedule {
                every: 1,
                interval: crate::schedule::Interval::Month,
                until: None,
            },
            generated_through: start,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::date;
    use super::*;

    fn txn_draft() -> TransactionDraft {
        TransactionDraft {
            date: date(2026, 11, 24),
            memo: "Nat Grid".into(),
            amount: Money::from_cents(20_082),
            category: "Utilities".into(),
            from_account: "Empower Checking".into(),
            to_account: "Nat Grid".into(),
            from_cleared: false,
            to_cleared: false,
        }
    }

    fn bill_draft() -> BillDraft {
        BillDraft {
            memo: "Spotify".into(),
            amount: Money::from_cents(2199),
            category: "Subscription".into(),
            from_account: Some("Empower Checking".into()),
            to_account: None,
        }
    }

    mod category_kind {
        use super::super::fixtures::category;
        use super::*;

        #[test]
        fn start_category_is_start() {
            assert!(category(2, START_CATEGORY).is_start());
        }

        #[test]
        fn other_category_is_not_start() {
            assert!(!category(1, OTHER_CATEGORY).is_start());
        }

        #[test]
        fn unprotected_category_named_start_is_not_start() {
            let mut start = category(2, START_CATEGORY);
            start.is_protected = false;
            assert!(!start.is_start());
        }

        #[test]
        fn other_category_is_other() {
            assert!(category(1, OTHER_CATEGORY).is_other());
        }

        #[test]
        fn start_category_is_not_other() {
            assert!(!category(2, START_CATEGORY).is_other());
        }
    }

    mod names_match {
        use super::*;

        #[test]
        fn ignores_case() {
            assert!(names_match("Ally Savings", "ally SAVINGS"));
        }

        #[test]
        fn ignores_surrounding_whitespace() {
            assert!(names_match("  Ally Savings", "Ally Savings  "));
        }

        #[test]
        fn rejects_different_names() {
            assert!(!names_match("Ally Savings", "Ally Checking"));
        }
    }

    mod require_name {
        use super::*;

        #[test]
        fn returns_trimmed_value() {
            assert_eq!(require_name("  Gas ", "name"), Ok("Gas"));
        }

        #[test]
        fn rejects_whitespace_only() {
            assert_eq!(
                require_name("   ", "name"),
                Err(ValidationError::Blank("name".into()))
            );
        }
    }

    mod transaction_draft_validate {
        use super::*;

        #[test]
        fn accepts_complete_draft() {
            assert_eq!(txn_draft().validate(), Ok(()));
        }

        #[test]
        fn rejects_zero_amount() {
            let draft = TransactionDraft {
                amount: Money::ZERO,
                ..txn_draft()
            };
            assert_eq!(draft.validate(), Err(ValidationError::NonPositiveAmount));
        }

        #[test]
        fn rejects_blank_from_account() {
            let draft = TransactionDraft {
                from_account: " ".into(),
                ..txn_draft()
            };
            assert_eq!(
                draft.validate(),
                Err(ValidationError::Blank("from account".into()))
            );
        }

        #[test]
        fn rejects_blank_to_account() {
            let draft = TransactionDraft {
                to_account: String::new(),
                ..txn_draft()
            };
            assert_eq!(
                draft.validate(),
                Err(ValidationError::Blank("to account".into()))
            );
        }

        #[test]
        fn category_name_is_trimmed() {
            let draft = TransactionDraft {
                category: "  Gas ".into(),
                ..txn_draft()
            };
            assert_eq!(draft.category_name(), "Gas");
        }

        #[test]
        fn blank_category_means_other() {
            let draft = TransactionDraft {
                category: " ".into(),
                ..txn_draft()
            };
            assert_eq!(draft.category_name(), OTHER_CATEGORY);
        }

        #[test]
        fn category_defaults_to_blank_when_missing_from_json() {
            let json = r#"{"date":"2026-11-24","memo":"","amount":100,
                "from_account":"A","to_account":"B"}"#;
            let draft: TransactionDraft = serde_json::from_str(json).unwrap();
            assert_eq!(draft.category_name(), OTHER_CATEGORY);
        }

        #[test]
        fn rejects_same_account_ignoring_case() {
            let draft = TransactionDraft {
                to_account: "empower checking".into(),
                ..txn_draft()
            };
            assert_eq!(draft.validate(), Err(ValidationError::SameAccount));
        }
    }

    mod repeat_draft_validate {
        use super::*;
        use crate::schedule::Interval;

        fn draft(every: u32, until: Option<NaiveDate>) -> RepeatDraft {
            RepeatDraft {
                transaction: txn_draft(),
                rule: Schedule {
                    every,
                    interval: Interval::Month,
                    until,
                },
            }
        }

        #[test]
        fn accepts_a_repeat_with_no_end() {
            assert_eq!(draft(1, None).validate(), Ok(()));
        }

        #[test]
        fn checks_the_transaction() {
            let mut repeat = draft(1, None);
            repeat.transaction.amount = Money::ZERO;
            assert_eq!(repeat.validate(), Err(ValidationError::NonPositiveAmount));
        }

        #[test]
        fn rejects_zero_period() {
            assert_eq!(
                draft(0, None).validate(),
                Err(ValidationError::Repeat(ScheduleError::BadPeriod))
            );
        }

        #[test]
        fn rejects_end_before_start() {
            assert_eq!(
                draft(1, Some(date(2026, 11, 1))).validate(),
                Err(ValidationError::Repeat(ScheduleError::EndBeforeStart {
                    start: date(2026, 11, 24),
                    end: date(2026, 11, 1)
                }))
            );
        }

        #[test]
        fn round_trips_through_json() {
            let repeat = draft(2, Some(date(2027, 1, 1)));
            let json = serde_json::to_string(&repeat).unwrap();
            assert_eq!(serde_json::from_str::<RepeatDraft>(&json).unwrap(), repeat);
        }
    }

    mod repeat_next_date {
        use super::super::fixtures::repeat;
        use super::*;

        #[test]
        fn is_today_when_it_falls_today() {
            let rent = repeat(1, "Rent", 100, date(2026, 1, 10));
            assert_eq!(rent.next_date(date(2026, 12, 10)), Some(date(2026, 12, 10)));
        }

        #[test]
        fn is_the_next_occurrence() {
            let rent = repeat(1, "Rent", 100, date(2026, 1, 10));
            assert_eq!(rent.next_date(date(2026, 12, 11)), Some(date(2027, 1, 10)));
        }

        #[test]
        fn is_none_after_the_end() {
            let mut rent = repeat(1, "Rent", 100, date(2026, 1, 10));
            rent.rule.until = Some(date(2026, 6, 30));
            assert_eq!(rent.next_date(date(2026, 12, 11)), None);
        }
    }

    #[test]
    fn transaction_without_repeat_fields_reads_as_unlinked() {
        let json = r#"{"id":1,"date":"2026-11-24","memo":"","amount":100,
            "category":{"id":1,"name":"Other","is_protected":true},
            "from":{"id":1,"name":"A","tracked":true},
            "to":{"id":2,"name":"B","tracked":true}}"#;
        let txn: Transaction = serde_json::from_str(json).unwrap();
        assert_eq!((txn.repeat, txn.repeat_edited), (None, false));
    }

    #[test]
    fn transaction_without_cleared_fields_reads_as_uncleared() {
        let json = r#"{"id":1,"date":"2026-11-24","memo":"","amount":100,
            "category":{"id":1,"name":"Other","is_protected":true},
            "from":{"id":1,"name":"A","tracked":true},
            "to":{"id":2,"name":"B","tracked":true}}"#;
        let txn: Transaction = serde_json::from_str(json).unwrap();
        assert_eq!((txn.from_cleared, txn.to_cleared), (false, false));
    }

    #[test]
    fn draft_without_cleared_fields_reads_as_uncleared() {
        let json = r#"{"date":"2026-11-24","memo":"","amount":100,
            "from_account":"A","to_account":"B"}"#;
        let draft: TransactionDraft = serde_json::from_str(json).unwrap();
        assert_eq!((draft.from_cleared, draft.to_cleared), (false, false));
    }

    mod cleared_on {
        use super::super::fixtures::{account, transaction};
        use super::*;

        fn payment() -> Transaction {
            let mut txn = transaction(
                1,
                date(2026, 11, 24),
                "Payment",
                5_000,
                &account(1, "Checking"),
                &account(2, "Card"),
            );
            txn.to_cleared = true;
            txn
        }

        #[test]
        fn gives_the_from_side_mark() {
            assert_eq!(payment().cleared_on(AccountId(1)), Some(false));
        }

        #[test]
        fn gives_the_to_side_mark() {
            assert_eq!(payment().cleared_on(AccountId(2)), Some(true));
        }

        #[test]
        fn is_none_for_another_account() {
            assert_eq!(payment().cleared_on(AccountId(3)), None);
        }

        #[test]
        fn signed_amount_is_negative_out_of_the_from_account() {
            assert_eq!(
                payment().signed_amount_for(AccountId(1)),
                Some(Money::from_cents(-5_000))
            );
        }

        #[test]
        fn signed_amount_is_positive_into_the_to_account() {
            assert_eq!(
                payment().signed_amount_for(AccountId(2)),
                Some(Money::from_cents(5_000))
            );
        }

        #[test]
        fn signed_amount_is_none_for_another_account() {
            assert_eq!(payment().signed_amount_for(AccountId(3)), None);
        }
    }

    mod bill_draft_validate {
        use super::*;

        #[test]
        fn accepts_bill_with_one_account() {
            assert_eq!(bill_draft().validate(), Ok(()));
        }

        #[test]
        fn rejects_blank_memo() {
            let draft = BillDraft {
                memo: "  ".into(),
                ..bill_draft()
            };
            assert_eq!(draft.validate(), Err(ValidationError::Blank("memo".into())));
        }

        #[test]
        fn rejects_negative_amount() {
            let draft = BillDraft {
                amount: Money::from_cents(-1),
                ..bill_draft()
            };
            assert_eq!(draft.validate(), Err(ValidationError::NonPositiveAmount));
        }

        #[test]
        fn rejects_matching_accounts() {
            let draft = BillDraft {
                to_account: Some(" EMPOWER CHECKING ".into()),
                ..bill_draft()
            };
            assert_eq!(draft.validate(), Err(ValidationError::SameAccount));
        }

        #[test]
        fn blank_category_means_other() {
            let draft = BillDraft {
                category: String::new(),
                ..bill_draft()
            };
            assert_eq!(draft.category_name(), OTHER_CATEGORY);
        }

        #[test]
        fn treats_blank_account_as_none() {
            let draft = BillDraft {
                to_account: Some("   ".into()),
                ..bill_draft()
            };
            assert_eq!(draft.to_name(), None);
        }
    }
}
