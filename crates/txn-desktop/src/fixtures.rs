//! Builders shared by the crate's unit tests.

use chrono::NaiveDate;
use txn_core::schedule::{Interval, Schedule};
use txn_core::{
    Account, AccountId, Category, CategoryId, Money, OTHER_CATEGORY, Repeat, RepeatId,
    START_CATEGORY, Transaction, TransactionId,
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
