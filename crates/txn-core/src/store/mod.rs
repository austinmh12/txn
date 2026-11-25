//! Postgres persistence (enabled by the `db` feature).
//!
//! [`Store`] is a cheap-to-clone handle around a connection pool. Account and
//! category names on drafts are resolved case-insensitively and created on
//! first use.

mod error;
mod rows;

use sqlx::postgres::PgPoolOptions;
use sqlx::{PgConnection, PgPool};

pub use self::error::StoreError;
use self::rows::{BillRow, TransactionRow, bill_select, transaction_select};
use crate::api::AccountUpdate;
use crate::import::ImportBatch;
use crate::model::{
    Account, AccountId, Bill, BillDraft, BillId, Category, CategoryId, Transaction,
    TransactionDraft, TransactionId, require_name,
};
use crate::snapshot::Snapshot;

/// Database handle used by every interface.
#[derive(Debug, Clone)]
pub struct Store {
    pool: PgPool,
}

type Result<T> = std::result::Result<T, StoreError>;

impl Store {
    /// Wraps an existing pool. Does not run migrations.
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Connects to `database_url` and applies pending migrations.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] if the connection fails, or
    /// [`StoreError::Migration`] if a migration fails.
    pub async fn connect(database_url: &str) -> Result<Self> {
        let pool = PgPoolOptions::new()
            .max_connections(5)
            .connect(database_url)
            .await?;
        let store = Self::new(pool);
        store.migrate().await?;
        Ok(store)
    }

    /// Applies pending migrations.
    ///
    /// # Errors
    ///
    /// [`StoreError::Migration`] if a migration fails.
    pub async fn migrate(&self) -> Result<()> {
        sqlx::migrate!().run(&self.pool).await?;
        Ok(())
    }

    /// The underlying connection pool.
    #[must_use]
    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    // ---- categories -------------------------------------------------------

    /// All categories, alphabetical ignoring case.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn categories(&self) -> Result<Vec<Category>> {
        let categories = sqlx::query_as(
            "SELECT id, name, is_protected FROM categories ORDER BY lower(name), id",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(categories)
    }

    /// The protected "Other" category.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure or if migrations have not run.
    pub async fn other_category(&self) -> Result<Category> {
        let other = sqlx::query_as(
            "SELECT id, name, is_protected FROM categories WHERE is_protected ORDER BY id LIMIT 1",
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(other)
    }

    /// Creates a category.
    ///
    /// # Errors
    ///
    /// [`StoreError::Validation`] for a blank name, [`StoreError::Duplicate`]
    /// if the name exists (ignoring case).
    pub async fn create_category(&self, name: &str) -> Result<Category> {
        let name = require_name(name, "name")?;
        sqlx::query_as("INSERT INTO categories (name) VALUES ($1) RETURNING id, name, is_protected")
            .bind(name)
            .fetch_one(&self.pool)
            .await
            .map_err(|e| duplicate_or(e, "category", name))
    }

    /// Renames a category.
    ///
    /// # Errors
    ///
    /// [`StoreError::ProtectedCategory`] for "Other", [`StoreError::NotFound`],
    /// [`StoreError::Validation`] or [`StoreError::Duplicate`].
    pub async fn rename_category(&self, id: CategoryId, name: &str) -> Result<Category> {
        let name = require_name(name, "name")?;
        self.ensure_editable_category(id).await?;
        sqlx::query_as(
            "UPDATE categories SET name = $2 WHERE id = $1 RETURNING id, name, is_protected",
        )
        .bind(id)
        .bind(name)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| duplicate_or(e, "category", name))
    }

    /// Deletes a category, moving its transactions and bills to "Other".
    ///
    /// Returns how many transactions were moved.
    ///
    /// # Errors
    ///
    /// [`StoreError::ProtectedCategory`] for "Other" or [`StoreError::NotFound`].
    pub async fn delete_category(&self, id: CategoryId) -> Result<u64> {
        self.ensure_editable_category(id).await?;
        let other = self.other_category().await?;
        let mut tx = self.pool.begin().await?;
        let moved = sqlx::query("UPDATE transactions SET category_id = $2 WHERE category_id = $1")
            .bind(id)
            .bind(other.id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        sqlx::query("UPDATE bills SET category_id = $2 WHERE category_id = $1")
            .bind(id)
            .bind(other.id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM categories WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(moved)
    }

    async fn ensure_editable_category(&self, id: CategoryId) -> Result<()> {
        let protected: Option<bool> =
            sqlx::query_scalar("SELECT is_protected FROM categories WHERE id = $1")
                .bind(id)
                .fetch_optional(&self.pool)
                .await?;
        match protected {
            None => Err(StoreError::NotFound {
                kind: "category",
                id: id.0,
            }),
            Some(true) => Err(StoreError::ProtectedCategory),
            Some(false) => Ok(()),
        }
    }

    // ---- accounts ---------------------------------------------------------

    /// All accounts, alphabetical ignoring case.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn accounts(&self) -> Result<Vec<Account>> {
        let accounts =
            sqlx::query_as("SELECT id, name, tracked FROM accounts ORDER BY lower(name), id")
                .fetch_all(&self.pool)
                .await?;
        Ok(accounts)
    }

    /// The account with `id`.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`] if the account does not exist.
    pub async fn account(&self, id: AccountId) -> Result<Account> {
        sqlx::query_as("SELECT id, name, tracked FROM accounts WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or(StoreError::NotFound {
                kind: "account",
                id: id.0,
            })
    }

    /// Applies a partial update (name and/or tracked flag) atomically.
    /// With nothing set, returns the account unchanged.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`], [`StoreError::Validation`] for a blank name,
    /// or [`StoreError::Duplicate`].
    pub async fn update_account(&self, id: AccountId, update: &AccountUpdate) -> Result<Account> {
        let name = update
            .name
            .as_deref()
            .map(|name| require_name(name, "name"))
            .transpose()?;
        // A single UPDATE keeps rename + tracked atomic; NULL leaves a column as is.
        let account: Option<Account> = sqlx::query_as(
            "UPDATE accounts SET name = COALESCE($2, name), tracked = COALESCE($3, tracked)
             WHERE id = $1 RETURNING id, name, tracked",
        )
        .bind(id)
        .bind(name)
        .bind(update.tracked)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| duplicate_or(e, "account", name.unwrap_or_default()))?;
        account.ok_or(StoreError::NotFound {
            kind: "account",
            id: id.0,
        })
    }

    /// Loads categories, accounts, bills and transactions in one go.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn snapshot(&self) -> Result<Snapshot> {
        let (categories, accounts, bills, transactions) = tokio::try_join!(
            self.categories(),
            self.accounts(),
            self.bills(),
            self.transactions()
        )?;
        Ok(Snapshot {
            categories,
            accounts,
            bills,
            transactions,
        })
    }

    // ---- bills ------------------------------------------------------------

    /// All bills, alphabetical by memo ignoring case.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn bills(&self) -> Result<Vec<Bill>> {
        let rows: Vec<BillRow> =
            sqlx::query_as(concat!(bill_select!(), " ORDER BY lower(b.memo), b.id"))
                .fetch_all(&self.pool)
                .await?;
        Ok(rows.into_iter().map(Bill::from).collect())
    }

    /// Creates a bill, creating any new account or category names.
    ///
    /// # Errors
    ///
    /// [`StoreError::Validation`] or [`StoreError::Duplicate`] for a repeated
    /// memo.
    pub async fn create_bill(&self, draft: &BillDraft) -> Result<Bill> {
        self.save_bill(None, draft).await
    }

    /// Replaces a bill's fields.
    ///
    /// # Errors
    ///
    /// As [`Store::create_bill`], plus [`StoreError::NotFound`] for a missing bill.
    pub async fn update_bill(&self, id: BillId, draft: &BillDraft) -> Result<Bill> {
        self.save_bill(Some(id), draft).await
    }

    /// Deletes a bill.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`] if the bill does not exist.
    pub async fn delete_bill(&self, id: BillId) -> Result<()> {
        let deleted = sqlx::query("DELETE FROM bills WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?
            .rows_affected();
        if deleted == 0 {
            return Err(StoreError::NotFound {
                kind: "bill",
                id: id.0,
            });
        }
        Ok(())
    }

    async fn save_bill(&self, id: Option<BillId>, draft: &BillDraft) -> Result<Bill> {
        draft.validate()?;
        let memo = draft.memo.trim();
        let mut tx = self.pool.begin().await?;
        let from = optional_account_id(&mut tx, draft.from_name()).await?;
        let to = optional_account_id(&mut tx, draft.to_name()).await?;
        let category = category_id(&mut tx, draft.category_name()).await?;
        let sql = if id.is_some() {
            "UPDATE bills SET memo = $1, amount_cents = $2, category_id = $3,
                    from_account_id = $4, to_account_id = $5
             WHERE id = $6 RETURNING id"
        } else {
            "INSERT INTO bills (memo, amount_cents, category_id, from_account_id, to_account_id)
             VALUES ($1, $2, $3, $4, $5) RETURNING id"
        };
        let query = sqlx::query_scalar(sql)
            .bind(memo)
            .bind(draft.amount.cents())
            .bind(category)
            .bind(from)
            .bind(to);
        let query = match id {
            Some(id) => query.bind(id),
            None => query,
        };
        let saved: Option<BillId> = query
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| duplicate_or(e, "bill", memo))?;
        let saved = saved.ok_or(StoreError::NotFound {
            kind: "bill",
            id: id.map_or(0, |i| i.0),
        })?;
        tx.commit().await?;

        let row: BillRow = sqlx::query_as(concat!(bill_select!(), " WHERE b.id = $1"))
            .bind(saved)
            .fetch_one(&self.pool)
            .await?;
        Ok(row.into())
    }

    // ---- transactions -----------------------------------------------------

    /// All transactions, newest date first (then newest id).
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn transactions(&self) -> Result<Vec<Transaction>> {
        let rows: Vec<TransactionRow> = sqlx::query_as(concat!(
            transaction_select!(),
            " ORDER BY t.date DESC, t.id DESC"
        ))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(Transaction::from).collect())
    }

    /// Saves a transaction, creating any new account or category names.
    ///
    /// # Errors
    ///
    /// [`StoreError::Validation`] if the draft breaks a rule.
    pub async fn create_transaction(&self, draft: &TransactionDraft) -> Result<Transaction> {
        self.save_transaction(None, draft).await
    }

    /// Replaces a transaction's fields.
    ///
    /// # Errors
    ///
    /// As [`Store::create_transaction`], plus [`StoreError::NotFound`] for a
    /// missing transaction.
    pub async fn update_transaction(
        &self,
        id: TransactionId,
        draft: &TransactionDraft,
    ) -> Result<Transaction> {
        self.save_transaction(Some(id), draft).await
    }

    /// Deletes a transaction.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`] if the transaction does not exist.
    pub async fn delete_transaction(&self, id: TransactionId) -> Result<()> {
        let deleted = sqlx::query("DELETE FROM transactions WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?
            .rows_affected();
        if deleted == 0 {
            return Err(StoreError::NotFound {
                kind: "transaction",
                id: id.0,
            });
        }
        Ok(())
    }

    /// Saves every transaction of an import in one database transaction:
    /// either all are saved or none. New names in
    /// [`ImportBatch::untracked_accounts`] are created untracked; other new
    /// account and category names are created as usual.
    ///
    /// # Errors
    ///
    /// [`StoreError::Validation`] if any draft breaks a rule (nothing is
    /// saved), or [`StoreError::Database`].
    pub async fn import_transactions(&self, batch: &ImportBatch) -> Result<usize> {
        for draft in &batch.transactions {
            draft.validate()?;
        }
        let mut tx = self.pool.begin().await?;
        for name in &batch.untracked_accounts {
            sqlx::query(
                "INSERT INTO accounts (name, tracked) VALUES ($1, FALSE)
                 ON CONFLICT ((lower(name))) DO NOTHING",
            )
            .bind(name.trim())
            .execute(&mut *tx)
            .await?;
        }
        for draft in &batch.transactions {
            let from = account_id(&mut tx, draft.from_account.trim()).await?;
            let to = account_id(&mut tx, draft.to_account.trim()).await?;
            let category = category_id(&mut tx, draft.category_name()).await?;
            sqlx::query(
                "INSERT INTO transactions
                     (date, memo, amount_cents, category_id, from_account_id, to_account_id)
                 VALUES ($1, $2, $3, $4, $5, $6)",
            )
            .bind(draft.date)
            .bind(draft.memo.trim())
            .bind(draft.amount.cents())
            .bind(category)
            .bind(from)
            .bind(to)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(batch.transactions.len())
    }

    async fn save_transaction(
        &self,
        id: Option<TransactionId>,
        draft: &TransactionDraft,
    ) -> Result<Transaction> {
        draft.validate()?;
        let mut tx = self.pool.begin().await?;
        let from = account_id(&mut tx, draft.from_account.trim()).await?;
        let to = account_id(&mut tx, draft.to_account.trim()).await?;
        let category = category_id(&mut tx, draft.category_name()).await?;
        let sql = if id.is_some() {
            "UPDATE transactions SET date = $1, memo = $2, amount_cents = $3, category_id = $4,
                    from_account_id = $5, to_account_id = $6
             WHERE id = $7 RETURNING id"
        } else {
            "INSERT INTO transactions
                 (date, memo, amount_cents, category_id, from_account_id, to_account_id)
             VALUES ($1, $2, $3, $4, $5, $6) RETURNING id"
        };
        let query = sqlx::query_scalar(sql)
            .bind(draft.date)
            .bind(draft.memo.trim())
            .bind(draft.amount.cents())
            .bind(category)
            .bind(from)
            .bind(to);
        let query = match id {
            Some(id) => query.bind(id),
            None => query,
        };
        let saved: Option<TransactionId> = query.fetch_optional(&mut *tx).await?;
        let saved = saved.ok_or(StoreError::NotFound {
            kind: "transaction",
            id: id.map_or(0, |i| i.0),
        })?;
        tx.commit().await?;

        let row: TransactionRow =
            sqlx::query_as(concat!(transaction_select!(), " WHERE t.id = $1"))
                .bind(saved)
                .fetch_one(&self.pool)
                .await?;
        Ok(row.into())
    }
}

/// Returns the id of the account called `name` (ignoring case), creating it
/// if needed. Runs inside the caller's transaction so a failed save leaves
/// no stray accounts behind.
async fn account_id(conn: &mut PgConnection, name: &str) -> Result<AccountId> {
    let id = sqlx::query_scalar(
        "WITH inserted AS (
             INSERT INTO accounts (name) VALUES ($1)
             ON CONFLICT ((lower(name))) DO NOTHING
             RETURNING id
         )
         SELECT id FROM inserted
         UNION ALL
         SELECT id FROM accounts WHERE lower(name) = lower($1)
         LIMIT 1",
    )
    .bind(name)
    .fetch_one(conn)
    .await?;
    Ok(id)
}

/// Returns the id of the category called `name` (ignoring case), creating it
/// if needed, inside the caller's transaction like [`account_id`].
async fn category_id(conn: &mut PgConnection, name: &str) -> Result<CategoryId> {
    let id = sqlx::query_scalar(
        "WITH inserted AS (
             INSERT INTO categories (name) VALUES ($1)
             ON CONFLICT ((lower(name))) DO NOTHING
             RETURNING id
         )
         SELECT id FROM inserted
         UNION ALL
         SELECT id FROM categories WHERE lower(name) = lower($1)
         LIMIT 1",
    )
    .bind(name)
    .fetch_one(conn)
    .await?;
    Ok(id)
}

async fn optional_account_id(
    conn: &mut PgConnection,
    name: Option<&str>,
) -> Result<Option<AccountId>> {
    match name {
        Some(name) => Ok(Some(account_id(conn, name).await?)),
        None => Ok(None),
    }
}

/// Maps a unique-constraint violation to [`StoreError::Duplicate`].
fn duplicate_or(err: sqlx::Error, kind: &'static str, name: &str) -> StoreError {
    match &err {
        sqlx::Error::Database(db) if db.is_unique_violation() => StoreError::Duplicate {
            kind,
            name: name.to_owned(),
        },
        _ => err.into(),
    }
}
