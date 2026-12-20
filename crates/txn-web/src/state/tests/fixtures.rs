//! Builders shared by the state tests.

use chrono::NaiveDate;
use txn_core::schedule::{Interval, Schedule};
use txn_core::{
    Account, AccountId, Budget, BudgetId, Category, CategoryId, Money, OTHER_CATEGORY, Repeat,
    RepeatId, START_CATEGORY, Snapshot, Transaction, TransactionId,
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

pub fn checking() -> Account {
    account(1, "Empower Checking", true)
}

pub fn card() -> Account {
    account(2, "Chase Credit Card", true)
}

pub fn grid() -> Account {
    account(3, "Nat Grid", false)
}

pub fn txn(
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

/// A monthly repeat with no end, from Empower Checking to Nat Grid.
pub fn rent_repeat() -> Repeat {
    Repeat {
        id: RepeatId(3),
        memo: "Rent".into(),
        amount: Money::from_cents(120_000),
        category: category(1, OTHER_CATEGORY),
        from: checking(),
        to: grid(),
        start: date(2026, 11, 1),
        rule: Schedule {
            every: 1,
            interval: Interval::Month,
            until: None,
        },
        generated_through: date(2027, 11, 1),
    }
}

pub fn data() -> Snapshot {
    Snapshot {
        categories: vec![category(5, "Subscription"), category(1, OTHER_CATEGORY)],
        accounts: vec![card(), checking(), grid()],
        transactions: vec![
            txn(
                1,
                date(2026, 11, 20),
                "Paycheck",
                100_000,
                &grid(),
                &checking(),
            ),
            txn(
                2,
                date(2026, 11, 24),
                "Nat Grid",
                20_082,
                &checking(),
                &grid(),
            ),
            txn(3, date(2026, 11, 24), "Gas", 4_000, &card(), &grid()),
            txn(4, date(2026, 11, 30), "Rent", 50_000, &checking(), &grid()),
            txn(
                5,
                date(2026, 11, 26),
                "Spotify",
                2_199,
                &checking(),
                &grid(),
            ),
        ],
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

/// A budget entry of `cents` for `category` from the month starting `start`.
pub fn budget(id: i64, category: &Category, start: NaiveDate, cents: i64) -> Budget {
    Budget {
        id: BudgetId(id),
        category: category.clone(),
        start_month: start,
        amount: Money::from_cents(cents),
    }
}

/// Parses a request body for comparison with `serde_json::json!`.
pub fn body_json(body: Option<&str>) -> serde_json::Value {
    serde_json::from_str(body.unwrap()).unwrap()
}
