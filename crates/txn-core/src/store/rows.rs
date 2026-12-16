//! Flat query rows and their conversion into domain types.

use chrono::NaiveDate;

use crate::model::{
    Account, AccountId, Budget, BudgetId, Category, CategoryId, Reconciliation, ReconciliationId,
    Repeat, RepeatId, Transaction, TransactionId,
};
use crate::money::Money;
use crate::schedule::{Interval, Schedule};

/// Base `SELECT` for [`TransactionRow`]; extend with `concat!` to keep SQL literal.
macro_rules! transaction_select {
    () => {
        "
    SELECT t.id, t.date, t.memo, t.amount_cents, t.repeat_id, t.repeat_edited,
           t.from_cleared, t.to_cleared,
           c.id AS category_id, c.name AS category_name, c.is_protected AS category_protected,
           f.id AS from_id, f.name AS from_name, f.tracked AS from_tracked,
           o.id AS to_id, o.name AS to_name, o.tracked AS to_tracked
    FROM transactions t
    JOIN categories c ON c.id = t.category_id
    JOIN accounts f ON f.id = t.from_account_id
    JOIN accounts o ON o.id = t.to_account_id"
    };
}
pub(super) use transaction_select;

/// Base `SELECT` for [`RepeatRow`]; extend with `concat!` to keep SQL literal.
macro_rules! repeat_select {
    () => {
        "
    SELECT r.id, r.memo, r.amount_cents, r.start_date, r.every, r.unit, r.until,
           r.generated_through,
           c.id AS category_id, c.name AS category_name, c.is_protected AS category_protected,
           f.id AS from_id, f.name AS from_name, f.tracked AS from_tracked,
           o.id AS to_id, o.name AS to_name, o.tracked AS to_tracked
    FROM repeats r
    JOIN categories c ON c.id = r.category_id
    JOIN accounts f ON f.id = r.from_account_id
    JOIN accounts o ON o.id = r.to_account_id"
    };
}
pub(super) use repeat_select;

/// Base `SELECT` for [`BudgetRow`]; extend with `concat!` to keep SQL literal.
macro_rules! budget_select {
    () => {
        "
    SELECT b.id, b.start_month, b.amount_cents,
           c.id AS category_id, c.name AS category_name, c.is_protected AS category_protected
    FROM budgets b
    JOIN categories c ON c.id = b.category_id"
    };
}
pub(super) use budget_select;

#[derive(sqlx::FromRow)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "a flat query row: one field per selected column"
)]
pub(super) struct TransactionRow {
    id: i64,
    date: NaiveDate,
    memo: String,
    amount_cents: i64,
    repeat_id: Option<i64>,
    repeat_edited: bool,
    from_cleared: bool,
    to_cleared: bool,
    category_id: i64,
    category_name: String,
    category_protected: bool,
    from_id: i64,
    from_name: String,
    from_tracked: bool,
    to_id: i64,
    to_name: String,
    to_tracked: bool,
}

impl From<TransactionRow> for Transaction {
    fn from(row: TransactionRow) -> Self {
        Self {
            id: TransactionId(row.id),
            date: row.date,
            memo: row.memo,
            amount: Money::from_cents(row.amount_cents),
            category: Category {
                id: CategoryId(row.category_id),
                name: row.category_name,
                is_protected: row.category_protected,
            },
            from: Account {
                id: AccountId(row.from_id),
                name: row.from_name,
                tracked: row.from_tracked,
            },
            to: Account {
                id: AccountId(row.to_id),
                name: row.to_name,
                tracked: row.to_tracked,
            },
            repeat: row.repeat_id.map(RepeatId),
            repeat_edited: row.repeat_edited,
            from_cleared: row.from_cleared,
            to_cleared: row.to_cleared,
        }
    }
}

#[derive(sqlx::FromRow)]
pub(super) struct RepeatRow {
    id: i64,
    memo: String,
    amount_cents: i64,
    start_date: NaiveDate,
    every: i32,
    unit: String,
    until: Option<NaiveDate>,
    generated_through: NaiveDate,
    category_id: i64,
    category_name: String,
    category_protected: bool,
    from_id: i64,
    from_name: String,
    from_tracked: bool,
    to_id: i64,
    to_name: String,
    to_tracked: bool,
}

impl From<RepeatRow> for Repeat {
    fn from(row: RepeatRow) -> Self {
        Self {
            id: RepeatId(row.id),
            memo: row.memo,
            amount: Money::from_cents(row.amount_cents),
            category: Category {
                id: CategoryId(row.category_id),
                name: row.category_name,
                is_protected: row.category_protected,
            },
            from: Account {
                id: AccountId(row.from_id),
                name: row.from_name,
                tracked: row.from_tracked,
            },
            to: Account {
                id: AccountId(row.to_id),
                name: row.to_name,
                tracked: row.to_tracked,
            },
            start: row.start_date,
            rule: Schedule {
                // The schema checks `every > 0` and the unit's spelling.
                every: u32::try_from(row.every).unwrap_or(1),
                interval: Interval::from_label(&row.unit).unwrap_or(Interval::Month),
                until: row.until,
            },
            generated_through: row.generated_through,
        }
    }
}

#[derive(sqlx::FromRow)]
pub(super) struct ReconciliationRow {
    id: i64,
    account_id: i64,
    statement_date: NaiveDate,
    balance_cents: i64,
}

impl From<ReconciliationRow> for Reconciliation {
    fn from(row: ReconciliationRow) -> Self {
        Self {
            id: ReconciliationId(row.id),
            account: AccountId(row.account_id),
            statement_date: row.statement_date,
            balance: Money::from_cents(row.balance_cents),
        }
    }
}

#[derive(sqlx::FromRow)]
pub(super) struct BudgetRow {
    id: i64,
    start_month: NaiveDate,
    amount_cents: i64,
    category_id: i64,
    category_name: String,
    category_protected: bool,
}

impl From<BudgetRow> for Budget {
    fn from(row: BudgetRow) -> Self {
        Self {
            id: BudgetId(row.id),
            category: Category {
                id: CategoryId(row.category_id),
                name: row.category_name,
                is_protected: row.category_protected,
            },
            start_month: row.start_month,
            amount: Money::from_cents(row.amount_cents),
        }
    }
}
