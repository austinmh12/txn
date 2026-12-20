//! Builders shared by the crate's unit tests.

use chrono::NaiveDate;
use txn_core::schedule::{Interval, Schedule};
use txn_core::{
    Account, AccountId, Budget, BudgetId, Category, CategoryId, Money, OTHER_CATEGORY, Repeat,
    RepeatId, START_CATEGORY, Transaction, TransactionId,
};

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

/// A budget entry of `cents` a month for `category` from `start` (a 1st).
pub fn budget(id: i64, category: &Category, start: NaiveDate, cents: i64) -> Budget {
    Budget {
        id: BudgetId(id),
        category: category.clone(),
        start_month: start,
        amount: Money::from_cents(cents),
    }
}

pub fn account(id: i64, name: &str, tracked: bool) -> Account {
    Account {
        id: AccountId(id),
        name: name.to_owned(),
        tracked,
    }
}

pub fn txn(id: i64, date: NaiveDate, cents: i64, from: &Account, to: &Account) -> Transaction {
    Transaction {
        id: TransactionId(id),
        date,
        memo: format!("txn {id}"),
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

/// A monthly rent repeat, started 12/1/2026, with no end.
pub fn rent_repeat() -> Repeat {
    Repeat {
        id: RepeatId(3),
        memo: "Rent".into(),
        amount: Money::from_cents(120_000),
        category: category(1, OTHER_CATEGORY),
        from: account(1, "Empower Checking", true),
        to: account(4, "Landlord", false),
        start: date(2026, 12, 1),
        rule: Schedule {
            every: 1,
            interval: Interval::Month,
            until: None,
        },
        generated_through: date(2027, 12, 1),
    }
}

/// A valid, empty backup made on 2026-12-14.
pub fn sample_backup() -> txn_core::Backup {
    use chrono::{TimeZone as _, Utc};
    use txn_core::backup::{BackupCategory, FORMAT, VERSION};
    use txn_core::{OTHER_CATEGORY, START_CATEGORY, UserSettings};

    txn_core::Backup {
        format: FORMAT.to_owned(),
        version: VERSION,
        created_at: Utc.with_ymd_and_hms(2026, 12, 14, 12, 0, 0).unwrap(),
        settings: UserSettings::default(),
        categories: vec![
            BackupCategory {
                name: OTHER_CATEGORY.to_owned(),
            },
            BackupCategory {
                name: START_CATEGORY.to_owned(),
            },
        ],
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
