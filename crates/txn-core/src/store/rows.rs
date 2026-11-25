//! Flat query rows and their conversion into domain types.

use chrono::NaiveDate;

use crate::model::{
    Account, AccountId, Bill, BillId, Category, CategoryId, Transaction, TransactionId,
};
use crate::money::Money;

/// Base `SELECT` for [`TransactionRow`]; extend with `concat!` to keep SQL literal.
macro_rules! transaction_select {
    () => {
        "
    SELECT t.id, t.date, t.memo, t.amount_cents,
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

/// Base `SELECT` for [`BillRow`]; extend with `concat!` to keep SQL literal.
macro_rules! bill_select {
    () => {
        "
    SELECT b.id, b.memo, b.amount_cents,
           c.id AS category_id, c.name AS category_name, c.is_protected AS category_protected,
           f.id AS from_id, f.name AS from_name, f.tracked AS from_tracked,
           o.id AS to_id, o.name AS to_name, o.tracked AS to_tracked
    FROM bills b
    JOIN categories c ON c.id = b.category_id
    LEFT JOIN accounts f ON f.id = b.from_account_id
    LEFT JOIN accounts o ON o.id = b.to_account_id"
    };
}
pub(super) use bill_select;

#[derive(sqlx::FromRow)]
pub(super) struct TransactionRow {
    id: i64,
    date: NaiveDate,
    memo: String,
    amount_cents: i64,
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
        }
    }
}

#[derive(sqlx::FromRow)]
pub(super) struct BillRow {
    id: i64,
    memo: String,
    amount_cents: i64,
    category_id: i64,
    category_name: String,
    category_protected: bool,
    from_id: Option<i64>,
    from_name: Option<String>,
    from_tracked: Option<bool>,
    to_id: Option<i64>,
    to_name: Option<String>,
    to_tracked: Option<bool>,
}

fn optional_account(
    id: Option<i64>,
    name: Option<String>,
    tracked: Option<bool>,
) -> Option<Account> {
    Some(Account {
        id: AccountId(id?),
        name: name?,
        tracked: tracked?,
    })
}

impl From<BillRow> for Bill {
    fn from(row: BillRow) -> Self {
        Self {
            id: BillId(row.id),
            memo: row.memo,
            amount: Money::from_cents(row.amount_cents),
            category: Category {
                id: CategoryId(row.category_id),
                name: row.category_name,
                is_protected: row.category_protected,
            },
            from: optional_account(row.from_id, row.from_name, row.from_tracked),
            to: optional_account(row.to_id, row.to_name, row.to_tracked),
        }
    }
}
