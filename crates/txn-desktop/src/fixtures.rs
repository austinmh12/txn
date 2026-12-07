//! Builders shared by the crate's unit tests.

use chrono::NaiveDate;
use txn_core::{
    Account, AccountId, Bill, BillId, Category, CategoryId, Money, OTHER_CATEGORY, START_CATEGORY,
    Transaction, TransactionId,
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
    }
}

pub fn spotify_bill() -> Bill {
    Bill {
        id: BillId(7),
        memo: "Spotify".into(),
        amount: Money::from_cents(2199),
        category: category(5, "Subscription"),
        from: Some(account(1, "Empower Checking", true)),
        to: Some(account(9, "Spotify", false)),
    }
}
