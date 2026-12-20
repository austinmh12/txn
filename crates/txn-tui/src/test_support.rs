//! Fixtures shared by the unit tests.

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use txn_core::schedule::{Interval, Schedule};
use txn_core::{
    Account, AccountId, Budget, BudgetId, Category, CategoryId, Money, OTHER_CATEGORY, Repeat,
    RepeatId, START_CATEGORY, Snapshot, Transaction, TransactionId,
};

pub fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

/// "Today" in every test.
pub fn today() -> NaiveDate {
    date(2026, 11, 24)
}

pub fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

pub fn ch(c: char) -> KeyEvent {
    key(KeyCode::Char(c))
}

pub fn ctrl(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
}

pub fn alt(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT)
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
        category: category(2, "Groceries"),
        from: from.clone(),
        to: to.clone(),
        repeat: None,
        repeat_edited: false,
        from_cleared: false,
        to_cleared: false,
    }
}

/// Categories: Groceries(2), Other(1, protected), Subscription(3) in
/// alphabetical order as the store returns them.
pub fn categories() -> Vec<Category> {
    vec![
        category(2, "Groceries"),
        category(1, OTHER_CATEGORY),
        category(3, "Subscription"),
    ]
}

/// Accounts: Ally Savings(2), Empower Checking(1), Nat Grid(3, untracked).
pub fn accounts() -> Vec<Account> {
    vec![
        account(2, "Ally Savings", true),
        account(1, "Empower Checking", true),
        account(3, "Nat Grid", false),
    ]
}

/// A monthly repeat "Rent" of $500 from Empower Checking to Nat Grid, from
/// 12/1/2026 with no end.
pub fn rent_repeat() -> Repeat {
    Repeat {
        id: RepeatId(4),
        memo: "Rent".into(),
        amount: Money::from_cents(50_000),
        category: category(3, "Subscription"),
        from: account(1, "Empower Checking", true),
        to: account(3, "Nat Grid", false),
        start: date(2026, 12, 1),
        rule: Schedule {
            every: 1,
            interval: Interval::Month,
            until: None,
        },
        generated_through: date(2027, 11, 1),
    }
}

/// A small data set: one repeat and three transactions (one yesterday, one
/// today, one next week).
pub fn data() -> Snapshot {
    let checking = account(1, "Empower Checking", true);
    let savings = account(2, "Ally Savings", true);
    let grid = account(3, "Nat Grid", false);
    Snapshot {
        categories: categories(),
        accounts: accounts(),
        repeats: vec![rent_repeat()],
        transactions: vec![
            transaction(3, date(2026, 12, 1), "Rent", 50_000, &checking, &grid),
            transaction(2, today(), "Nat Grid", 20_082, &checking, &grid),
            transaction(
                1,
                date(2026, 11, 23),
                "Paycheck",
                100_000,
                &savings,
                &checking,
            ),
        ],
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

/// [`data`] with "Groceries" in a group "Food" (id 7).
pub fn with_food_group() -> Snapshot {
    let mut data = data();
    data.category_groups = vec![txn_core::CategoryGroup {
        id: txn_core::CategoryGroupId(7),
        name: "Food".into(),
        categories: vec![txn_core::CategoryId(2)],
    }];
    data
}

/// A budget entry: `cents` a month for `category` from the first of
/// `year`-`month`.
pub fn budget(id: i64, category: &Category, year: i32, month: u32, cents: i64) -> Budget {
    Budget {
        id: BudgetId(id),
        category: category.clone(),
        start_month: date(year, month, 1),
        amount: Money::from_cents(cents),
    }
}

/// [`data`] plus "Netflix" ($15.49 from Empower Checking to Nat Grid) paid
/// on the 5th of September, October and November 2026: one repeat
/// suggestion.
pub fn with_suggestion() -> Snapshot {
    let mut data = data();
    let checking = account(1, "Empower Checking", true);
    let grid = account(3, "Nat Grid", false);
    for (id, month) in [(20, 9), (21, 10), (22, 11)] {
        data.transactions.push(transaction(
            id,
            date(2026, month, 5),
            "Netflix",
            1_549,
            &checking,
            &grid,
        ));
    }
    data
}

/// [`with_suggestion`] plus "Gym" ($40.00) on the 2nd of the same months:
/// two suggestions, Gym first.
pub fn with_suggestions() -> Snapshot {
    let mut data = with_suggestion();
    let checking = account(1, "Empower Checking", true);
    let grid = account(3, "Nat Grid", false);
    for (id, month) in [(30, 9), (31, 10), (32, 11)] {
        data.transactions.push(transaction(
            id,
            date(2026, month, 2),
            "Gym",
            4_000,
            &checking,
            &grid,
        ));
    }
    data
}
