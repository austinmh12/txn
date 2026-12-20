//! Full backups of one user's data (Settings → Back up… / Restore…).
//!
//! A [`Backup`] is one JSON file holding the user's settings, categories,
//! accounts, repeats, transactions, reconciliations, budgets, category
//! groups (with their budgets) and import profiles (files made before
//! budgets, groups or profiles existed have none: the keys are optional). It never contains
//! database ids: accounts and categories are referred to by **name** (unique
//! per user ignoring case) and repeats by a **file-local id** (1, 2, 3…), so
//! a backup can be restored into any user. Money is whole cents and dates
//! are `YYYY-MM-DD`, as everywhere in the API.
//!
//! ```json
//! {
//!   "format": "txn-backup",
//!   "version": 1,
//!   "created_at": "2026-12-14T19:40:00Z",
//!   "settings": { "start_page": "summary", ... },
//!   "categories": [{ "name": "Groceries" }],
//!   "accounts": [{ "name": "Checking", "tracked": true }],
//!   "repeats": [{ "id": 1, "memo": "Rent", "amount": 150000, "category": "Housing",
//!                 "from": "Checking", "to": "Landlord", "start_date": "2026-01-01",
//!                 "every": 1, "unit": "month", "until": null,
//!                 "generated_through": "2027-12-01" }],
//!   "transactions": [{ "date": "2026-01-01", "memo": "Rent", "amount": 150000,
//!                      "category": "Housing", "from": "Checking", "to": "Landlord",
//!                      "repeat": 1, "repeat_edited": false,
//!                      "from_cleared": true, "to_cleared": false }],
//!   "reconciliations": [{ "account": "Checking", "statement_date": "2026-01-31",
//!                         "balance": 123456, "created_at": "2026-02-02T10:00:00Z" }],
//!   "budgets": [{ "category": "Groceries", "start_month": "2026-06-01", "amount": 60000 }],
//!   "category_groups": [{ "name": "Food", "categories": ["Groceries", "Dining"] }],
//!   "group_budgets": [{ "group": "Food", "start_month": "2026-06-01", "amount": 90000 }],
//!   "import_profiles": [{ "name": "Chase checking",
//!                         "options": { "has_header": true, "skip_rows": 0 },
//!                         "columns": { "date": 0, "description": 2, "amount": 3 },
//!                         "default_account": "Checking" }]
//! }
//! ```
//!
//! [`Backup::from_json`] parses and [validates](Backup::validate) a file;
//! every error is a [`BackupError`] whose text comes from
//! [`messages`](crate::messages). Unknown keys are ignored.

use std::collections::HashSet;

use chrono::{DateTime, Datelike, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use crate::import_profiles::{ImportProfileDraft, ProfileError};
use crate::messages;
use crate::model::{OTHER_CATEGORY, START_CATEGORY, names_match};
use crate::money::Money;
use crate::schedule::{Interval, Schedule, ScheduleError};
use crate::settings::UserSettings;
use crate::snapshot::Snapshot;

/// The `format` every backup file carries.
pub const FORMAT: &str = "txn-backup";

/// The newest backup `version` this build reads and the one it writes.
pub const VERSION: u32 = 1;

/// One user's data, as saved in a backup file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Backup {
    /// Always [`FORMAT`].
    pub format: String,
    /// [`VERSION`] when written by this build.
    pub version: u32,
    /// When the backup was made (UTC).
    pub created_at: DateTime<Utc>,
    /// The user's settings.
    #[serde(default)]
    pub settings: UserSettings,
    /// Every category, including the built-in "Other" and "Start".
    #[serde(default)]
    pub categories: Vec<BackupCategory>,
    /// Every account.
    #[serde(default)]
    pub accounts: Vec<BackupAccount>,
    /// Every repeat, with its file-local id.
    #[serde(default)]
    pub repeats: Vec<BackupRepeat>,
    /// Every transaction, oldest first.
    #[serde(default)]
    pub transactions: Vec<BackupTransaction>,
    /// Every finished reconciliation, oldest statement first.
    #[serde(default)]
    pub reconciliations: Vec<BackupReconciliation>,
    /// Every budget entry, by category name ignoring case, then oldest
    /// month first.
    #[serde(default)]
    pub budgets: Vec<BackupBudget>,
    /// Every category group with its categories (by name), groups by name
    /// ignoring case.
    #[serde(default)]
    pub category_groups: Vec<BackupGroup>,
    /// Every group budget entry, by group name ignoring case, then oldest
    /// month first.
    #[serde(default)]
    pub group_budgets: Vec<BackupGroupBudget>,
    /// Every import profile, by name ignoring case (files made before
    /// profiles existed have none: the key is optional).
    #[serde(default)]
    pub import_profiles: Vec<ImportProfileDraft>,
}

/// A category in a backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupCategory {
    /// Name, unique ignoring case.
    pub name: String,
}

/// An account in a backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupAccount {
    /// Name, unique ignoring case.
    pub name: String,
    /// Whether it counts toward balance totals.
    #[serde(default = "yes")]
    pub tracked: bool,
    /// Its low-balance limit, if it has one (absent in older files).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low_balance_limit: Option<Money>,
}

const fn yes() -> bool {
    true
}

/// A repeat in a backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupRepeat {
    /// File-local id that transactions refer to; unique in the file.
    pub id: u64,
    /// Description copied to every occurrence.
    #[serde(default)]
    pub memo: String,
    /// Positive amount in cents.
    pub amount: Money,
    /// Category name.
    pub category: String,
    /// Name of the account the money leaves.
    pub from: String,
    /// Name of the account the money enters.
    pub to: String,
    /// First occurrence.
    pub start_date: NaiveDate,
    /// How many `unit`s apart occurrences are; at least 1.
    pub every: u32,
    /// Day, week, month or year.
    pub unit: Interval,
    /// Last day an occurrence may fall on; `None` for no end.
    #[serde(default)]
    pub until: Option<NaiveDate>,
    /// Occurrences up to this day have been generated.
    pub generated_through: NaiveDate,
}

impl BackupRepeat {
    /// The repeat's rule.
    #[must_use]
    pub const fn schedule(&self) -> Schedule {
        Schedule {
            every: self.every,
            interval: self.unit,
            until: self.until,
        }
    }
}

/// A transaction in a backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupTransaction {
    /// Day it applies to.
    pub date: NaiveDate,
    /// Description.
    #[serde(default)]
    pub memo: String,
    /// Positive amount in cents.
    pub amount: Money,
    /// Category name.
    pub category: String,
    /// Name of the account the money leaves.
    pub from: String,
    /// Name of the account the money enters.
    pub to: String,
    /// File-local id of the repeat it is an occurrence of.
    #[serde(default)]
    pub repeat: Option<u64>,
    /// Whether this occurrence was edited on its own.
    #[serde(default)]
    pub repeat_edited: bool,
    /// Cleared on the From account.
    #[serde(default)]
    pub from_cleared: bool,
    /// Cleared on the To account.
    #[serde(default)]
    pub to_cleared: bool,
}

/// A finished reconciliation in a backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupReconciliation {
    /// Name of the account reconciled.
    pub account: String,
    /// Closing date of the statement.
    pub statement_date: NaiveDate,
    /// Closing balance in cents, signed as the app shows balances.
    pub balance: Money,
    /// When it was finished.
    pub created_at: DateTime<Utc>,
}

/// A budget entry in a backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupBudget {
    /// Category name (not "Start").
    pub category: String,
    /// First day of the first month it applies to.
    pub start_month: NaiveDate,
    /// Monthly amount in cents, zero or more (0 = no budget from then on).
    pub amount: Money,
}

/// A category group in a backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupGroup {
    /// Name, unique ignoring case.
    pub name: String,
    /// Names of its categories (each in one group at most; "Other" and
    /// "Start" allowed).
    #[serde(default)]
    pub categories: Vec<String>,
}

/// A group budget entry in a backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupGroupBudget {
    /// Group name.
    pub group: String,
    /// First day of the first month it applies to.
    pub start_month: NaiveDate,
    /// Monthly amount in cents, zero or more.
    pub amount: Money,
}

/// How many rows of each kind a backup (or the user's current data) has.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupCounts {
    /// Transactions.
    pub transactions: usize,
    /// Repeats.
    pub repeats: usize,
    /// Accounts.
    pub accounts: usize,
    /// Categories, built-ins included.
    pub categories: usize,
    /// Reconciliations.
    pub reconciliations: usize,
    /// Budget entries, of categories and groups.
    #[serde(default)]
    pub budgets: usize,
    /// Category groups.
    #[serde(default)]
    pub groups: usize,
}

impl BackupCounts {
    /// The counts of loaded data, for "Everything you have now (…)" in
    /// [`messages::confirm_restore`].
    #[must_use]
    pub fn of_snapshot(snapshot: &Snapshot) -> Self {
        Self {
            transactions: snapshot.transactions.len(),
            repeats: snapshot.repeats.len(),
            accounts: snapshot.accounts.len(),
            categories: snapshot.categories.len(),
            reconciliations: snapshot.reconciliations.len(),
            budgets: snapshot.budgets.len() + snapshot.group_budgets.len(),
            groups: snapshot.category_groups.len(),
        }
    }
}

/// The kind of row a [`BackupError`] is about, shown as `"Transaction 12"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackupItem {
    /// An entry of `categories`.
    Category,
    /// An entry of `accounts`.
    Account,
    /// An entry of `repeats`.
    Repeat,
    /// An entry of `transactions`.
    Transaction,
    /// An entry of `reconciliations`.
    Reconciliation,
    /// An entry of `budgets`.
    Budget,
    /// An entry of `category_groups`.
    Group,
    /// An entry of `group_budgets`.
    GroupBudget,
}

impl BackupItem {
    /// `"Category"`, `"Account"`, …: starts a sentence.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Category => "Category",
            Self::Account => "Account",
            Self::Repeat => "Repeat",
            Self::Transaction => "Transaction",
            Self::Reconciliation => "Reconciliation",
            Self::Budget => "Budget",
            Self::Group => "Group",
            Self::GroupBudget => "Group budget",
        }
    }

    /// `"category"`, `"account"`, …: inside a sentence.
    #[must_use]
    pub const fn noun(self) -> &'static str {
        match self {
            Self::Category => "category",
            Self::Account => "account",
            Self::Repeat => "repeat",
            Self::Transaction => "transaction",
            Self::Reconciliation => "reconciliation",
            Self::Budget => "budget",
            Self::Group => "group",
            Self::GroupBudget => "group budget",
        }
    }
}

/// Why a backup file can't be restored. Rows are numbered from 1 in the
/// order of their list in the file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
pub enum BackupError {
    /// Not a backup: another JSON file, or the wrong `format`.
    #[error("{}", messages::NOT_A_BACKUP)]
    NotABackup,
    /// Made by a newer app.
    #[error("{}", messages::backup_too_new(*.0))]
    NewerVersion(u32),
    /// Not valid JSON, or a field has the wrong type; serde's message with
    /// its line and column.
    #[error("{}", messages::backup_unreadable(.0))]
    Unreadable(String),
    /// A category or account with a blank name.
    #[error("{}", messages::backup_blank_name(.item.label(), *.index))]
    BlankName {
        /// Category or account.
        item: BackupItem,
        /// Its position (from 1).
        index: usize,
    },
    /// A category or account name listed twice, ignoring case.
    #[error("{}", messages::backup_duplicate_name(.item.noun(), .name))]
    DuplicateName {
        /// Category or account.
        item: BackupItem,
        /// The name (as written the second time).
        name: String,
    },
    /// A row names an account or category that isn't listed.
    #[error("{}", messages::backup_missing_name(.item.label(), *.index, .kind.noun(), .name))]
    MissingName {
        /// The row with the reference.
        item: BackupItem,
        /// Its position (from 1).
        index: usize,
        /// Account or category.
        kind: BackupItem,
        /// The name it refers to.
        name: String,
    },
    /// A transaction refers to a repeat id that isn't listed.
    #[error("{}", messages::backup_missing_repeat(*.index, *.id))]
    MissingRepeat {
        /// The transaction's position (from 1).
        index: usize,
        /// The repeat id.
        id: u64,
    },
    /// Two repeats share an id.
    #[error("{}", messages::backup_duplicate_repeat(*.0))]
    DuplicateRepeat(u64),
    /// A repeat or transaction amount of zero or less.
    #[error("{}", messages::backup_bad_amount(.item.label(), *.index))]
    BadAmount {
        /// Repeat or transaction.
        item: BackupItem,
        /// Its position (from 1).
        index: usize,
    },
    /// A repeat or transaction with the same From and To (ignoring case).
    #[error("{}", messages::backup_same_account(.item.label(), *.index))]
    SameAccount {
        /// Repeat or transaction.
        item: BackupItem,
        /// Its position (from 1).
        index: usize,
    },
    /// A budget of the built-in "Start" category.
    #[error("{}", messages::backup_start_budget(*.0))]
    StartBudget(usize),
    /// A budget whose `start_month` isn't the 1st of a month.
    #[error("{}", messages::backup_budget_month(*.0))]
    BudgetMonth(usize),
    /// A budget below zero.
    #[error("{}", messages::backup_negative_budget(*.0))]
    NegativeBudget(usize),
    /// Two budgets of one category (ignoring case) from the same month.
    #[error("{}", messages::backup_duplicate_budget(.category, crate::summary::Month::containing(*.start_month)))]
    DuplicateBudget {
        /// The category (as written the second time).
        category: String,
        /// The month.
        start_month: NaiveDate,
    },
    /// A category listed in two groups (ignoring case).
    #[error("{}", messages::backup_grouped_twice(.0))]
    GroupedTwice(String),
    /// A group budget not on the 1st of a month or below zero (its
    /// position, from 1).
    #[error("{}", messages::backup_bad_group_budget(*.0))]
    BadGroupBudget(usize),
    /// Two budgets of one group (ignoring case) from the same month.
    #[error("{}", messages::backup_duplicate_group_budget(.group, crate::summary::Month::containing(*.start_month)))]
    DuplicateGroupBudget {
        /// The group (as written the second time).
        group: String,
        /// The month.
        start_month: NaiveDate,
    },
    /// An import profile that can't be saved (blank or long name, required
    /// columns missing).
    #[error("{}", messages::backup_bad_profile(*.index, &.error.to_string()))]
    BadProfile {
        /// The profile's position (from 1).
        index: usize,
        /// What is wrong.
        error: ProfileError,
    },
    /// Two import profiles with one name (ignoring case).
    #[error("{}", messages::backup_duplicate_profile(.0))]
    DuplicateProfile(String),
    /// A repeat whose schedule can't be used (`every` of 0 or too large,
    /// or an end before its start).
    #[error("{}", messages::backup_bad_schedule(*.index, .error))]
    BadSchedule {
        /// The repeat's position (from 1).
        index: usize,
        /// What is wrong.
        error: ScheduleError,
    },
}

/// The fields checked before reading the rest, so any other JSON file is
/// "not a backup" rather than a confusing parse error.
#[derive(Deserialize)]
struct Header {
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    version: Option<u32>,
}

impl Backup {
    /// An empty backup of this build's format and version.
    #[must_use]
    pub fn new(created_at: DateTime<Utc>, settings: UserSettings) -> Self {
        Self {
            format: FORMAT.to_owned(),
            version: VERSION,
            created_at,
            settings,
            categories: Vec::new(),
            accounts: Vec::new(),
            repeats: Vec::new(),
            transactions: Vec::new(),
            reconciliations: Vec::new(),
            budgets: Vec::new(),
            category_groups: Vec::new(),
            group_budgets: Vec::new(),
            import_profiles: Vec::new(),
        }
    }

    /// Reads a backup file and [validates](Self::validate) it.
    ///
    /// # Errors
    ///
    /// [`BackupError::Unreadable`] for text that isn't JSON (or a field of
    /// the wrong type), [`BackupError::NotABackup`] for JSON without
    /// `"format": "txn-backup"`, [`BackupError::NewerVersion`], or the first
    /// rule [`validate`](Self::validate) finds broken.
    pub fn from_json(text: &str) -> Result<Self, BackupError> {
        let header: Header = serde_json::from_str(text).map_err(|error| {
            if error.is_data() {
                BackupError::NotABackup
            } else {
                BackupError::Unreadable(error.to_string())
            }
        })?;
        check_header(header.format.as_deref(), header.version)?;
        let backup: Self = serde_json::from_str(text)
            .map_err(|error| BackupError::Unreadable(error.to_string()))?;
        backup.validate()?;
        Ok(backup)
    }

    /// Writes the backup as indented JSON.
    #[must_use]
    pub fn to_json_pretty(&self) -> String {
        // Only plain data (strings, numbers, dates): serializing can't fail.
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// How many rows of each kind it holds.
    #[must_use]
    pub fn counts(&self) -> BackupCounts {
        BackupCounts {
            transactions: self.transactions.len(),
            repeats: self.repeats.len(),
            accounts: self.accounts.len(),
            categories: self.categories.len(),
            reconciliations: self.reconciliations.len(),
            budgets: self.budgets.len() + self.group_budgets.len(),
            groups: self.category_groups.len(),
        }
    }

    /// The day it was made (UTC), as shown in
    /// [`messages::confirm_restore`] and [`messages::restored`].
    #[must_use]
    pub fn created_on(&self) -> NaiveDate {
        self.created_at.date_naive()
    }

    /// Checks the backup can be restored as it is.
    ///
    /// # Errors
    ///
    /// The first broken rule: wrong `format` or a newer `version`; a blank
    /// or repeated (ignoring case) category or account name; a repeat id
    /// used twice; an amount of zero or less; the same From and To; a
    /// reference to an account, category or repeat that isn't listed
    /// ("Other" and "Start" always exist); a repeat with `every` of 0 or an
    /// end before its start; a budget of "Start", not on the 1st of a
    /// month, below zero, or a second one of a category for the same month;
    /// an import profile that can't be saved or a second one of the same name.
    pub fn validate(&self) -> Result<(), BackupError> {
        check_header(Some(&self.format), Some(self.version))?;
        let categories = unique_names(
            BackupItem::Category,
            self.categories.iter().map(|c| c.name.as_str()),
        )?;
        let accounts = unique_names(
            BackupItem::Account,
            self.accounts.iter().map(|a| a.name.as_str()),
        )?;
        let refs = Refs {
            categories,
            accounts,
        };

        let mut repeat_ids = HashSet::new();
        for (i, repeat) in self.repeats.iter().enumerate() {
            let index = i + 1;
            if !repeat_ids.insert(repeat.id) {
                return Err(BackupError::DuplicateRepeat(repeat.id));
            }
            refs.check_row(
                BackupItem::Repeat,
                index,
                repeat.amount,
                &repeat.category,
                &repeat.from,
                &repeat.to,
            )?;
            let mut schedule = repeat.schedule().validate(repeat.start_date);
            if schedule.is_ok() && i32::try_from(repeat.every).is_err() {
                schedule = Err(ScheduleError::BadPeriod);
            }
            schedule.map_err(|error| BackupError::BadSchedule { index, error })?;
        }
        for (i, txn) in self.transactions.iter().enumerate() {
            let index = i + 1;
            refs.check_row(
                BackupItem::Transaction,
                index,
                txn.amount,
                &txn.category,
                &txn.from,
                &txn.to,
            )?;
            if let Some(id) = txn.repeat
                && !repeat_ids.contains(&id)
            {
                return Err(BackupError::MissingRepeat { index, id });
            }
        }
        for (i, reconciliation) in self.reconciliations.iter().enumerate() {
            refs.account(BackupItem::Reconciliation, i + 1, &reconciliation.account)?;
        }
        let mut budget_months = HashSet::new();
        for (i, budget) in self.budgets.iter().enumerate() {
            let index = i + 1;
            if !refs.category_known(&budget.category) {
                return Err(BackupError::MissingName {
                    item: BackupItem::Budget,
                    index,
                    kind: BackupItem::Category,
                    name: budget.category.clone(),
                });
            }
            if names_match(category_or_other(&budget.category), START_CATEGORY) {
                return Err(BackupError::StartBudget(index));
            }
            if budget.start_month.day() != 1 {
                return Err(BackupError::BudgetMonth(index));
            }
            if budget.amount.is_negative() {
                return Err(BackupError::NegativeBudget(index));
            }
            if !budget_months.insert((key(category_or_other(&budget.category)), budget.start_month))
            {
                return Err(BackupError::DuplicateBudget {
                    category: budget.category.trim().to_owned(),
                    start_month: budget.start_month,
                });
            }
        }
        self.validate_groups(&refs)?;
        let mut profile_names = HashSet::new();
        for (i, profile) in self.import_profiles.iter().enumerate() {
            profile
                .validate()
                .map_err(|error| BackupError::BadProfile {
                    index: i + 1,
                    error,
                })?;
            if !profile_names.insert(key(&profile.name)) {
                return Err(BackupError::DuplicateProfile(
                    profile.name.trim().to_owned(),
                ));
            }
        }
        Ok(())
    }
}

impl Backup {
    /// The group rules of [`Backup::validate`]: unique, non-blank group
    /// names; listed categories known and in one group at most; group
    /// budgets of listed groups, on a 1st, not negative, one per month.
    fn validate_groups(&self, refs: &Refs) -> Result<(), BackupError> {
        let groups = unique_names(
            BackupItem::Group,
            self.category_groups.iter().map(|g| g.name.as_str()),
        )?;
        let mut grouped = HashSet::new();
        for (i, group) in self.category_groups.iter().enumerate() {
            for category in &group.categories {
                if !refs.category_known(category) {
                    return Err(BackupError::MissingName {
                        item: BackupItem::Group,
                        index: i + 1,
                        kind: BackupItem::Category,
                        name: category.clone(),
                    });
                }
                if !grouped.insert(key(category_or_other(category))) {
                    return Err(BackupError::GroupedTwice(category.trim().to_owned()));
                }
            }
        }
        let mut months = HashSet::new();
        for (i, budget) in self.group_budgets.iter().enumerate() {
            let index = i + 1;
            if !groups.contains(&key(&budget.group)) {
                return Err(BackupError::MissingName {
                    item: BackupItem::GroupBudget,
                    index,
                    kind: BackupItem::Group,
                    name: budget.group.clone(),
                });
            }
            if budget.start_month.day() != 1 || budget.amount.is_negative() {
                return Err(BackupError::BadGroupBudget(index));
            }
            if !months.insert((key(&budget.group), budget.start_month)) {
                return Err(BackupError::DuplicateGroupBudget {
                    group: budget.group.trim().to_owned(),
                    start_month: budget.start_month,
                });
            }
        }
        Ok(())
    }
}

/// `txn-backup-2026-12-14.json`: the file name Back up… suggests on `date`.
#[must_use]
pub fn suggested_file_name(date: NaiveDate) -> String {
    format!("txn-backup-{}.json", date.format("%Y-%m-%d"))
}

/// A trimmed category name, or "Other" when blank (as drafts are saved).
#[must_use]
pub fn category_or_other(name: &str) -> &str {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        OTHER_CATEGORY
    } else {
        trimmed
    }
}

fn check_header(format: Option<&str>, version: Option<u32>) -> Result<(), BackupError> {
    if format != Some(FORMAT) {
        return Err(BackupError::NotABackup);
    }
    match version {
        None | Some(0) => Err(BackupError::NotABackup),
        Some(version) if version > VERSION => Err(BackupError::NewerVersion(version)),
        Some(_) => Ok(()),
    }
}

/// The form names are compared in, like [`names_match`].
fn key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// The keys of `names`, refusing blank and repeated ones.
fn unique_names<'a>(
    item: BackupItem,
    names: impl Iterator<Item = &'a str>,
) -> Result<HashSet<String>, BackupError> {
    let mut seen = HashSet::new();
    for (i, name) in names.enumerate() {
        if name.trim().is_empty() {
            return Err(BackupError::BlankName { item, index: i + 1 });
        }
        if !seen.insert(key(name)) {
            return Err(BackupError::DuplicateName {
                item,
                name: name.trim().to_owned(),
            });
        }
    }
    Ok(seen)
}

/// What references are checked against.
struct Refs {
    categories: HashSet<String>,
    accounts: HashSet<String>,
}

impl Refs {
    /// Whether `name` is listed or built in ("Other" when blank).
    fn category_known(&self, name: &str) -> bool {
        let name = category_or_other(name);
        names_match(name, OTHER_CATEGORY)
            || names_match(name, START_CATEGORY)
            || self.categories.contains(&key(name))
    }

    fn account(&self, item: BackupItem, index: usize, name: &str) -> Result<(), BackupError> {
        if self.accounts.contains(&key(name)) {
            Ok(())
        } else {
            Err(BackupError::MissingName {
                item,
                index,
                kind: BackupItem::Account,
                name: name.to_owned(),
            })
        }
    }

    /// The checks shared by repeats and transactions.
    fn check_row(
        &self,
        item: BackupItem,
        index: usize,
        amount: Money,
        category: &str,
        from: &str,
        to: &str,
    ) -> Result<(), BackupError> {
        if !amount.is_positive() {
            return Err(BackupError::BadAmount { item, index });
        }
        if !self.category_known(category) {
            return Err(BackupError::MissingName {
                item,
                index,
                kind: BackupItem::Category,
                name: category.to_owned(),
            });
        }
        self.account(item, index, from)?;
        self.account(item, index, to)?;
        if names_match(from, to) {
            return Err(BackupError::SameAccount { item, index });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::date;
    use crate::settings::Theme;

    fn created() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-14T19:40:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    fn sample() -> Backup {
        Backup {
            settings: UserSettings {
                theme: Theme::Dark,
                ..UserSettings::default()
            },
            categories: vec![
                BackupCategory {
                    name: OTHER_CATEGORY.into(),
                },
                BackupCategory {
                    name: START_CATEGORY.into(),
                },
                BackupCategory {
                    name: "Housing".into(),
                },
            ],
            accounts: vec![
                BackupAccount {
                    name: "Checking".into(),
                    tracked: true,
                    low_balance_limit: Some(Money::from_cents(10_000)),
                },
                BackupAccount {
                    name: "Landlord".into(),
                    tracked: false,
                    low_balance_limit: None,
                },
            ],
            repeats: vec![BackupRepeat {
                id: 1,
                memo: "Rent".into(),
                amount: Money::from_cents(150_000),
                category: "Housing".into(),
                from: "Checking".into(),
                to: "Landlord".into(),
                start_date: date(2026, 1, 1),
                every: 1,
                unit: Interval::Month,
                until: None,
                generated_through: date(2027, 12, 1),
            }],
            transactions: vec![BackupTransaction {
                date: date(2026, 1, 1),
                memo: "Rent".into(),
                amount: Money::from_cents(150_000),
                category: "Housing".into(),
                from: "Checking".into(),
                to: "Landlord".into(),
                repeat: Some(1),
                repeat_edited: false,
                from_cleared: true,
                to_cleared: false,
            }],
            reconciliations: vec![BackupReconciliation {
                account: "Checking".into(),
                statement_date: date(2026, 1, 31),
                balance: Money::from_cents(-150_000),
                created_at: created(),
            }],
            budgets: vec![
                BackupBudget {
                    category: "Housing".into(),
                    start_month: date(2026, 1, 1),
                    amount: Money::from_cents(160_000),
                },
                BackupBudget {
                    category: "Housing".into(),
                    start_month: date(2026, 6, 1),
                    amount: Money::ZERO,
                },
            ],
            ..Backup::new(created(), UserSettings::default())
        }
    }

    fn json_with(edit: impl FnOnce(&mut serde_json::Value)) -> String {
        let mut value = serde_json::to_value(sample()).unwrap();
        edit(&mut value);
        value.to_string()
    }

    mod json {
        use super::*;

        #[test]
        fn round_trips() {
            assert_eq!(Backup::from_json(&sample().to_json_pretty()), Ok(sample()));
        }

        #[test]
        fn writes_format_version_and_cents() {
            let value: serde_json::Value =
                serde_json::from_str(&sample().to_json_pretty()).unwrap();
            assert_eq!(
                (
                    &value["format"],
                    &value["version"],
                    &value["created_at"],
                    &value["repeats"][0]["amount"],
                    &value["repeats"][0]["unit"],
                    &value["transactions"][0]["date"],
                ),
                (
                    &serde_json::json!("txn-backup"),
                    &serde_json::json!(1),
                    &serde_json::json!("2026-12-14T19:40:00Z"),
                    &serde_json::json!(150_000),
                    &serde_json::json!("month"),
                    &serde_json::json!("2026-01-01"),
                )
            );
        }

        #[test]
        fn ignores_unknown_keys() {
            let text = json_with(|v| {
                v["extra"] = serde_json::json!(true);
                v["transactions"][0]["note"] = serde_json::json!("x");
            });
            assert_eq!(Backup::from_json(&text), Ok(sample()));
        }

        #[test]
        fn file_without_budgets_reads() {
            let text = json_with(|v| {
                v.as_object_mut().unwrap().remove("budgets");
            });
            assert_eq!(Backup::from_json(&text).map(|b| b.budgets.len()), Ok(0));
        }

        #[test]
        fn writes_low_balance_limits_in_cents() {
            let value: serde_json::Value =
                serde_json::from_str(&sample().to_json_pretty()).unwrap();
            assert_eq!(
                value["accounts"][0]["low_balance_limit"],
                serde_json::json!(10_000)
            );
        }

        #[test]
        fn leaves_out_missing_low_balance_limits() {
            let value: serde_json::Value =
                serde_json::from_str(&sample().to_json_pretty()).unwrap();
            assert!(value["accounts"][1].get("low_balance_limit").is_none());
        }

        #[test]
        fn file_without_low_balance_limits_reads() {
            let text = json_with(|v| {
                v["accounts"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("low_balance_limit");
            });
            assert_eq!(
                Backup::from_json(&text).map(|b| b.accounts[0].low_balance_limit),
                Ok(None)
            );
        }

        #[test]
        fn missing_lists_are_empty() {
            let text = r#"{"format":"txn-backup","version":1,"created_at":"2026-12-14T19:40:00Z"}"#;
            assert_eq!(
                Backup::from_json(text),
                Ok(Backup::new(created(), UserSettings::default()))
            );
        }

        #[test]
        fn other_json_is_not_a_backup() {
            assert_eq!(
                Backup::from_json(r#"{"categories":[],"accounts":[]}"#),
                Err(BackupError::NotABackup)
            );
        }

        #[test]
        fn a_json_array_is_not_a_backup() {
            assert_eq!(Backup::from_json("[1, 2]"), Err(BackupError::NotABackup));
        }

        #[test]
        fn wrong_format_is_not_a_backup() {
            let text = json_with(|v| v["format"] = serde_json::json!("something-else"));
            assert_eq!(Backup::from_json(&text), Err(BackupError::NotABackup));
        }

        #[test]
        fn newer_version_is_refused() {
            let text = json_with(|v| v["version"] = serde_json::json!(2));
            assert_eq!(Backup::from_json(&text), Err(BackupError::NewerVersion(2)));
        }

        #[test]
        fn broken_json_reports_line_and_column() {
            let error =
                Backup::from_json("{\n  \"format\": \"txn-backup\",\n  oops\n}").unwrap_err();
            assert!(
                matches!(&error, BackupError::Unreadable(detail) if detail.contains("line 3 column")),
                "{error:?}"
            );
        }

        #[test]
        fn wrong_field_type_is_unreadable() {
            let text = json_with(|v| v["transactions"][0]["amount"] = serde_json::json!("lots"));
            assert!(matches!(
                Backup::from_json(&text),
                Err(BackupError::Unreadable(_))
            ));
        }

        #[test]
        fn error_text_comes_from_messages() {
            assert_eq!(
                BackupError::NotABackup.to_string(),
                messages::NOT_A_BACKUP.to_owned()
            );
        }
    }

    mod validate {
        use super::*;

        fn check(edit: impl FnOnce(&mut Backup)) -> Result<(), BackupError> {
            let mut backup = sample();
            edit(&mut backup);
            backup.validate()
        }

        #[test]
        fn accepts_the_sample() {
            assert_eq!(sample().validate(), Ok(()));
        }

        fn grouped(edit: impl FnOnce(&mut Backup)) -> Result<(), BackupError> {
            check(|b| {
                b.category_groups = vec![BackupGroup {
                    name: "Home".into(),
                    categories: vec!["Housing".into(), "other".into()],
                }];
                b.group_budgets = vec![BackupGroupBudget {
                    group: "home".into(),
                    start_month: date(2026, 1, 1),
                    amount: Money::from_cents(100),
                }];
                edit(b);
            })
        }

        #[test]
        fn accepts_groups_with_built_ins() {
            assert_eq!(grouped(|_| {}), Ok(()));
        }

        #[test]
        fn refuses_a_group_of_an_unknown_category() {
            assert!(matches!(
                grouped(|b| b.category_groups[0].categories.push("Travel".into())),
                Err(BackupError::MissingName {
                    item: BackupItem::Group,
                    ..
                })
            ));
        }

        #[test]
        fn refuses_a_category_in_two_groups() {
            let error = grouped(|b| {
                b.category_groups.push(BackupGroup {
                    name: "Bills".into(),
                    categories: vec!["HOUSING".into()],
                });
            })
            .unwrap_err();
            assert_eq!(
                error.to_string(),
                "The backup puts the category \"HOUSING\" in more than one group"
            );
        }

        #[test]
        fn refuses_two_groups_of_one_name() {
            assert!(matches!(
                grouped(|b| b.category_groups.push(BackupGroup {
                    name: "HOME".into(),
                    categories: Vec::new(),
                })),
                Err(BackupError::DuplicateName {
                    item: BackupItem::Group,
                    ..
                })
            ));
        }

        #[test]
        fn refuses_a_budget_of_an_unknown_group() {
            assert!(matches!(
                grouped(|b| b.group_budgets[0].group = "Away".into()),
                Err(BackupError::MissingName {
                    item: BackupItem::GroupBudget,
                    ..
                })
            ));
        }

        #[test]
        fn refuses_a_group_budget_off_the_first() {
            assert_eq!(
                grouped(|b| b.group_budgets[0].start_month = date(2026, 1, 2)),
                Err(BackupError::BadGroupBudget(1))
            );
        }

        #[test]
        fn refuses_a_group_budget_twice_in_a_month() {
            assert!(matches!(
                grouped(|b| {
                    let again = b.group_budgets[0].clone();
                    b.group_budgets.push(again);
                }),
                Err(BackupError::DuplicateGroupBudget { .. })
            ));
        }

        #[test]
        fn file_without_groups_reads() {
            let mut value: serde_json::Value =
                serde_json::from_str(&sample().to_json_pretty()).unwrap();
            let object = value.as_object_mut().unwrap();
            object.remove("category_groups");
            object.remove("group_budgets");
            let text = value.to_string();
            assert_eq!(
                Backup::from_json(&text).map(|b| b.category_groups.len()),
                Ok(0)
            );
        }

        #[test]
        fn refuses_a_blank_account_name() {
            assert_eq!(
                check(|b| b.accounts[1].name = "  ".into()),
                Err(BackupError::BlankName {
                    item: BackupItem::Account,
                    index: 2
                })
            );
        }

        #[test]
        fn refuses_a_category_listed_twice_ignoring_case() {
            assert_eq!(
                check(|b| b.categories.push(BackupCategory {
                    name: "housing ".into()
                })),
                Err(BackupError::DuplicateName {
                    item: BackupItem::Category,
                    name: "housing".into()
                })
            );
        }

        #[test]
        fn resolves_names_ignoring_case() {
            assert_eq!(
                check(|b| b.transactions[0].from = " CHECKING".into()),
                Ok(())
            );
        }

        #[test]
        fn refuses_an_unknown_account() {
            let error = check(|b| b.transactions[0].from = "Chekcing".into()).unwrap_err();
            assert_eq!(
                error.to_string(),
                "Transaction 1 refers to account \"Chekcing\", which isn't in the backup"
            );
        }

        #[test]
        fn refuses_an_unknown_category() {
            assert_eq!(
                check(|b| b.repeats[0].category = "Rent".into()),
                Err(BackupError::MissingName {
                    item: BackupItem::Repeat,
                    index: 1,
                    kind: BackupItem::Category,
                    name: "Rent".into()
                })
            );
        }

        #[test]
        fn built_in_categories_always_resolve() {
            assert_eq!(
                check(|b| {
                    b.categories.clear();
                    b.budgets[0].category = "other".into();
                    b.budgets.truncate(1);
                    b.repeats[0].category = "start".into();
                    b.transactions[0].category = String::new();
                }),
                Ok(())
            );
        }

        #[test]
        fn refuses_an_unknown_reconciled_account() {
            assert_eq!(
                check(|b| b.reconciliations[0].account = "Savings".into()),
                Err(BackupError::MissingName {
                    item: BackupItem::Reconciliation,
                    index: 1,
                    kind: BackupItem::Account,
                    name: "Savings".into()
                })
            );
        }

        #[test]
        fn refuses_a_zero_amount() {
            assert_eq!(
                check(|b| b.transactions[0].amount = Money::ZERO),
                Err(BackupError::BadAmount {
                    item: BackupItem::Transaction,
                    index: 1
                })
            );
        }

        #[test]
        fn refuses_the_same_from_and_to_ignoring_case() {
            assert_eq!(
                check(|b| b.repeats[0].to = "checking".into()),
                Err(BackupError::SameAccount {
                    item: BackupItem::Repeat,
                    index: 1
                })
            );
        }

        #[test]
        fn refuses_a_repeated_repeat_id() {
            assert_eq!(
                check(|b| b.repeats.push(b.repeats[0].clone())),
                Err(BackupError::DuplicateRepeat(1))
            );
        }

        #[test]
        fn refuses_an_unknown_repeat_id() {
            assert_eq!(
                check(|b| b.transactions[0].repeat = Some(9)),
                Err(BackupError::MissingRepeat { index: 1, id: 9 })
            );
        }

        #[test]
        fn refuses_every_zero() {
            assert_eq!(
                check(|b| b.repeats[0].every = 0),
                Err(BackupError::BadSchedule {
                    index: 1,
                    error: ScheduleError::BadPeriod
                })
            );
        }

        #[test]
        fn refuses_every_too_large_for_the_database() {
            assert_eq!(
                check(|b| b.repeats[0].every = u32::MAX),
                Err(BackupError::BadSchedule {
                    index: 1,
                    error: ScheduleError::BadPeriod
                })
            );
        }

        #[test]
        fn refuses_an_end_before_the_start() {
            assert_eq!(
                check(|b| b.repeats[0].until = Some(date(2025, 12, 31))),
                Err(BackupError::BadSchedule {
                    index: 1,
                    error: ScheduleError::EndBeforeStart {
                        start: date(2026, 1, 1),
                        end: date(2025, 12, 31)
                    }
                })
            );
        }

        fn profile(name: &str) -> ImportProfileDraft {
            let mut columns = crate::import::ColumnMap::default();
            columns.set(crate::import::Field::Date, Some(0));
            columns.set(crate::import::Field::Description, Some(1));
            columns.set(crate::import::Field::Amount, Some(2));
            ImportProfileDraft::new(
                name,
                crate::import::CsvOptions::default(),
                columns,
                "Checking",
            )
        }

        #[test]
        fn accepts_import_profiles() {
            assert_eq!(
                check(|b| b.import_profiles = vec![profile("Chase"), profile("Amex")]),
                Ok(())
            );
        }

        #[test]
        fn refuses_a_profile_without_a_name() {
            let error = check(|b| b.import_profiles = vec![profile("Chase"), profile(" ")]);
            assert_eq!(
                error.map_err(|e| e.to_string()),
                Err("Import profile 2 in the backup: Give the profile a name".to_owned())
            );
        }

        #[test]
        fn refuses_two_profiles_of_one_name_ignoring_case() {
            assert_eq!(
                check(|b| b.import_profiles = vec![profile("Chase"), profile("CHASE")]),
                Err(BackupError::DuplicateProfile("CHASE".into()))
            );
        }

        #[test]
        fn file_without_profiles_reads() {
            let mut value = serde_json::to_value(sample()).unwrap();
            value.as_object_mut().unwrap().remove("import_profiles");
            let read = Backup::from_json(&value.to_string()).map(|b| b.import_profiles.len());
            assert_eq!(read, Ok(0));
        }

        #[test]
        fn budgets_may_use_other() {
            assert_eq!(check(|b| b.budgets[0].category = "other".into()), Ok(()));
        }

        #[test]
        fn refuses_a_budget_of_an_unknown_category() {
            assert_eq!(
                check(|b| b.budgets[1].category = "Food".into()),
                Err(BackupError::MissingName {
                    item: BackupItem::Budget,
                    index: 2,
                    kind: BackupItem::Category,
                    name: "Food".into()
                })
            );
        }

        #[test]
        fn refuses_a_budget_of_start() {
            let error = check(|b| b.budgets[0].category = "Start".into()).unwrap_err();
            assert_eq!(
                error.to_string(),
                "Budget 1 in the backup is for \"Start\", which can't have a budget"
            );
        }

        #[test]
        fn refuses_a_budget_not_on_the_first() {
            assert_eq!(
                check(|b| b.budgets[1].start_month = date(2026, 6, 2)),
                Err(BackupError::BudgetMonth(2))
            );
        }

        #[test]
        fn refuses_a_negative_budget() {
            assert_eq!(
                check(|b| b.budgets[0].amount = Money::from_cents(-1)),
                Err(BackupError::NegativeBudget(1))
            );
        }

        #[test]
        fn refuses_two_budgets_of_a_category_for_one_month() {
            let error = check(|b| {
                b.budgets[1].start_month = date(2026, 1, 1);
                b.budgets[1].category = "HOUSING".into();
            })
            .unwrap_err();
            assert_eq!(
                error.to_string(),
                "The backup lists the budget for \"HOUSING\" from January 2026 more than once"
            );
        }

        #[test]
        fn accepts_an_end_on_the_start() {
            assert_eq!(
                check(|b| b.repeats[0].until = Some(date(2026, 1, 1))),
                Ok(())
            );
        }
    }

    #[test]
    fn counts_every_list() {
        assert_eq!(
            sample().counts(),
            BackupCounts {
                transactions: 1,
                repeats: 1,
                accounts: 2,
                categories: 3,
                reconciliations: 1,
                budgets: 2,
                groups: 0,
            }
        );
    }

    #[test]
    fn counts_of_snapshot_match_its_lists() {
        assert_eq!(
            BackupCounts::of_snapshot(&Snapshot::default()),
            BackupCounts::default()
        );
    }

    #[test]
    fn created_on_is_the_utc_day() {
        assert_eq!(sample().created_on(), date(2026, 12, 14));
    }

    #[test]
    fn suggested_file_name_has_the_iso_date() {
        assert_eq!(
            suggested_file_name(date(2026, 12, 4)),
            "txn-backup-2026-12-04.json"
        );
    }
}
