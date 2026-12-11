//! [`UserStore`]: one user's categories, accounts, bills, transactions and
//! settings.
//!
//! Every query is limited to the user's own rows, so an id belonging to
//! someone else behaves exactly like one that doesn't exist. Composite
//! foreign keys in the schema back this up: a row can never point at another
//! user's account or category.

use serde::Deserialize;
use sqlx::types::Json;
use sqlx::{PgConnection, PgPool};

use super::rows::{BillRow, TransactionRow, bill_select, transaction_select};
use super::{Result, StoreError, duplicate_or};
use crate::accounts::{AccountMerge, AccountsRenamed};
use crate::api::{AccountUpdate, DataReset};
use crate::bulk::BulkEdit;
use crate::import::ImportBatch;
use crate::model::{
    Account, AccountId, Bill, BillDraft, BillId, Category, CategoryId, OTHER_CATEGORY, Transaction,
    TransactionDraft, TransactionId, UserId, ValidationError, require_name,
};
use crate::settings::UserSettings;
use crate::snapshot::Snapshot;

/// The data of one user. Cheap to clone; made by
/// [`Store::for_user`](super::Store::for_user).
#[derive(Debug, Clone)]
pub struct UserStore {
    pool: PgPool,
    user: UserId,
}

impl UserStore {
    pub(super) fn new(pool: PgPool, user: UserId) -> Self {
        Self { pool, user }
    }

    /// Whose data this is.
    #[must_use]
    pub fn user_id(&self) -> UserId {
        self.user
    }

    // ---- settings ---------------------------------------------------------

    /// The user's settings: the defaults when none are saved, and per field
    /// when a saved one can't be read.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn settings(&self) -> Result<UserSettings> {
        let saved: Option<Json<serde_json::Value>> =
            sqlx::query_scalar("SELECT settings FROM user_settings WHERE user_id = $1")
                .bind(self.user)
                .fetch_optional(&self.pool)
                .await?;
        Ok(saved
            .and_then(|Json(value)| UserSettings::deserialize(value).ok())
            .unwrap_or_default())
    }

    /// Saves the user's settings, replacing any saved before. The sync
    /// interval is clamped into range first.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn save_settings(&self, settings: &UserSettings) -> Result<()> {
        sqlx::query(
            "INSERT INTO user_settings (user_id, settings) VALUES ($1, $2)
             ON CONFLICT (user_id) DO UPDATE SET settings = EXCLUDED.settings",
        )
        .bind(self.user)
        .bind(Json(settings.clamped()))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    // ---- reset ------------------------------------------------------------

    /// Deletes every transaction, bill, account and user category of this
    /// user in one database transaction. Their built-in "Other" and "Start"
    /// categories are kept; other users are untouched.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure; nothing is deleted then.
    pub async fn reset_all(&self) -> Result<DataReset> {
        let mut tx = self.pool.begin().await?;
        let mut delete = async |sql: &'static str| -> Result<u64> {
            Ok(sqlx::query(sql)
                .bind(self.user)
                .execute(&mut *tx)
                .await?
                .rows_affected())
        };
        // Children first: transactions and bills reference accounts and
        // categories.
        let transactions = delete("DELETE FROM transactions WHERE user_id = $1").await?;
        let bills = delete("DELETE FROM bills WHERE user_id = $1").await?;
        let accounts = delete("DELETE FROM accounts WHERE user_id = $1").await?;
        // The protect trigger would reject the built-ins, so skip them.
        let categories =
            delete("DELETE FROM categories WHERE user_id = $1 AND NOT is_protected").await?;
        tx.commit().await?;
        Ok(DataReset {
            transactions,
            bills,
            accounts,
            categories,
        })
    }

    // ---- categories -------------------------------------------------------

    /// All categories, alphabetical ignoring case.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn categories(&self) -> Result<Vec<Category>> {
        let categories = sqlx::query_as(
            "SELECT id, name, is_protected FROM categories WHERE user_id = $1
             ORDER BY lower(name), id",
        )
        .bind(self.user)
        .fetch_all(&self.pool)
        .await?;
        Ok(categories)
    }

    /// The protected "Other" category.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure or if the user is missing.
    pub async fn other_category(&self) -> Result<Category> {
        let other = sqlx::query_as(
            "SELECT id, name, is_protected FROM categories
             WHERE user_id = $1 AND is_protected AND name = $2",
        )
        .bind(self.user)
        .bind(OTHER_CATEGORY)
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
        sqlx::query_as(
            "INSERT INTO categories (user_id, name) VALUES ($1, $2)
             RETURNING id, name, is_protected",
        )
        .bind(self.user)
        .bind(name)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| duplicate_or(e, "category", name))
    }

    /// Renames a category.
    ///
    /// # Errors
    ///
    /// [`StoreError::ProtectedCategory`] for "Other" or "Start", [`StoreError::NotFound`],
    /// [`StoreError::Validation`] or [`StoreError::Duplicate`].
    pub async fn rename_category(&self, id: CategoryId, name: &str) -> Result<Category> {
        let name = require_name(name, "name")?;
        self.ensure_editable_category(id).await?;
        sqlx::query_as(
            "UPDATE categories SET name = $3 WHERE id = $1 AND user_id = $2
             RETURNING id, name, is_protected",
        )
        .bind(id)
        .bind(self.user)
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
    /// [`StoreError::ProtectedCategory`] for "Other" or "Start", or
    /// [`StoreError::NotFound`].
    pub async fn delete_category(&self, id: CategoryId) -> Result<u64> {
        self.ensure_editable_category(id).await?;
        let other = self.other_category().await?;
        let mut tx = self.pool.begin().await?;
        let moved = sqlx::query(
            "UPDATE transactions SET category_id = $3 WHERE category_id = $1 AND user_id = $2",
        )
        .bind(id)
        .bind(self.user)
        .bind(other.id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        sqlx::query("UPDATE bills SET category_id = $3 WHERE category_id = $1 AND user_id = $2")
            .bind(id)
            .bind(self.user)
            .bind(other.id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM categories WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(self.user)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(moved)
    }

    async fn ensure_editable_category(&self, id: CategoryId) -> Result<()> {
        let protected: Option<bool> = sqlx::query_scalar(
            "SELECT is_protected FROM categories WHERE id = $1 AND user_id = $2",
        )
        .bind(id)
        .bind(self.user)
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
        let accounts = sqlx::query_as(
            "SELECT id, name, tracked FROM accounts WHERE user_id = $1 ORDER BY lower(name), id",
        )
        .bind(self.user)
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
        sqlx::query_as("SELECT id, name, tracked FROM accounts WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(self.user)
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
            "UPDATE accounts SET name = COALESCE($3, name), tracked = COALESCE($4, tracked)
             WHERE id = $1 AND user_id = $2 RETURNING id, name, tracked",
        )
        .bind(id)
        .bind(self.user)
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

    /// Marks every account in `ids` tracked or untracked. Returns how many
    /// accounts changed. Ids of other users' accounts are ignored.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn set_accounts_tracked(&self, ids: &[AccountId], tracked: bool) -> Result<u64> {
        let ids: Vec<i64> = ids.iter().map(|id| id.0).collect();
        let changed = sqlx::query(
            "UPDATE accounts SET tracked = $3
             WHERE id = ANY($1) AND user_id = $2 AND tracked <> $3",
        )
        .bind(&ids)
        .bind(self.user)
        .bind(tracked)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(changed)
    }

    /// Merges account `from` into `into` in one database transaction:
    /// transactions and bills move to `into`, transactions between the two
    /// are deleted (they would go from `into` to itself), a bill between the
    /// two loses its `from` side, and `from` is deleted.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`] if either account is missing,
    /// [`StoreError::Validation`] when merging an account into itself, or
    /// [`StoreError::Database`].
    pub async fn merge_accounts(&self, from: AccountId, into: AccountId) -> Result<AccountMerge> {
        if from == into {
            return Err(ValidationError::SameAccount.into());
        }
        self.account(from).await?;
        let account = self.account(into).await?;
        let mut tx = self.pool.begin().await?;
        let (moved, deleted) = merge_into(&mut tx, self.user, from, into).await?;
        tx.commit().await?;
        Ok(AccountMerge {
            account,
            moved,
            deleted,
        })
    }

    /// Renames the accounts in `ids` to `name` in one database transaction.
    /// They become one account: the account already called `name` (ignoring
    /// case) if there is one, otherwise the first in `ids`; the others are
    /// merged into it as by [`UserStore::merge_accounts`].
    ///
    /// # Errors
    ///
    /// [`StoreError::Validation`] for a blank name or no ids,
    /// [`StoreError::NotFound`] if an account is missing, or
    /// [`StoreError::Database`].
    pub async fn rename_accounts(&self, ids: &[AccountId], name: &str) -> Result<AccountsRenamed> {
        let name = require_name(name, "name")?;
        let Some(&first) = ids.first() else {
            return Err(ValidationError::Blank("accounts".to_owned()).into());
        };
        for &id in ids {
            self.account(id).await?;
        }
        let mut tx = self.pool.begin().await?;
        let existing: Option<AccountId> = sqlx::query_scalar(
            "SELECT id FROM accounts WHERE user_id = $1 AND lower(name) = lower($2)",
        )
        .bind(self.user)
        .bind(name)
        .fetch_optional(&mut *tx)
        .await?;
        let target = existing.unwrap_or(first);
        let (mut merged, mut moved, mut deleted) = (0, 0, 0);
        for &id in ids.iter().filter(|id| **id != target) {
            let (m, d) = merge_into(&mut tx, self.user, id, target).await?;
            merged += 1;
            moved += m;
            deleted += d;
        }
        let account: Account = sqlx::query_as(
            "UPDATE accounts SET name = $3 WHERE id = $1 AND user_id = $2
             RETURNING id, name, tracked",
        )
        .bind(target)
        .bind(self.user)
        .bind(name)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| duplicate_or(e, "account", name))?;
        tx.commit().await?;
        Ok(AccountsRenamed {
            account,
            merged,
            moved,
            deleted,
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
        let rows: Vec<BillRow> = sqlx::query_as(concat!(
            bill_select!(),
            " WHERE b.user_id = $1 ORDER BY lower(b.memo), b.id"
        ))
        .bind(self.user)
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
    /// As [`UserStore::create_bill`], plus [`StoreError::NotFound`] for a missing bill.
    pub async fn update_bill(&self, id: BillId, draft: &BillDraft) -> Result<Bill> {
        self.save_bill(Some(id), draft).await
    }

    /// Deletes a bill.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`] if the bill does not exist.
    pub async fn delete_bill(&self, id: BillId) -> Result<()> {
        let deleted = sqlx::query("DELETE FROM bills WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(self.user)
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
        let from = optional_account_id(&mut tx, self.user, draft.from_name()).await?;
        let to = optional_account_id(&mut tx, self.user, draft.to_name()).await?;
        let category = category_id(&mut tx, self.user, draft.category_name()).await?;
        let sql = if id.is_some() {
            "UPDATE bills SET memo = $2, amount_cents = $3, category_id = $4,
                    from_account_id = $5, to_account_id = $6
             WHERE user_id = $1 AND id = $7 RETURNING id"
        } else {
            "INSERT INTO bills
                 (user_id, memo, amount_cents, category_id, from_account_id, to_account_id)
             VALUES ($1, $2, $3, $4, $5, $6) RETURNING id"
        };
        let query = sqlx::query_scalar(sql)
            .bind(self.user)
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
            " WHERE t.user_id = $1 ORDER BY t.date DESC, t.id DESC"
        ))
        .bind(self.user)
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
    /// As [`UserStore::create_transaction`], plus [`StoreError::NotFound`] for a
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
        let deleted = sqlx::query("DELETE FROM transactions WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(self.user)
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
                "INSERT INTO accounts (user_id, name, tracked) VALUES ($1, $2, FALSE)
                 ON CONFLICT (user_id, (lower(name))) DO NOTHING",
            )
            .bind(self.user)
            .bind(name.trim())
            .execute(&mut *tx)
            .await?;
        }
        for draft in &batch.transactions {
            write_transaction(&mut tx, self.user, None, draft).await?;
        }
        tx.commit().await?;
        Ok(batch.transactions.len())
    }

    /// Saves several new transactions (a repeating entry) in one database
    /// transaction: either all are saved or none.
    ///
    /// # Errors
    ///
    /// [`StoreError::Validation`] if any draft breaks a rule (nothing is
    /// saved), or [`StoreError::Database`].
    pub async fn create_transactions(&self, drafts: &[TransactionDraft]) -> Result<usize> {
        for draft in drafts {
            draft.validate()?;
        }
        let mut tx = self.pool.begin().await?;
        for draft in drafts {
            write_transaction(&mut tx, self.user, None, draft).await?;
        }
        tx.commit().await?;
        Ok(drafts.len())
    }

    /// Copies `bulk`'s set fields onto the transactions it lists, all in one
    /// database transaction. Returns how many changed. Ids of other users'
    /// transactions are ignored.
    ///
    /// # Errors
    ///
    /// [`StoreError::Validation`] if a copied account would leave a
    /// transaction with the same From and To, or [`StoreError::Database`].
    pub async fn bulk_edit(&self, bulk: &BulkEdit) -> Result<u64> {
        let mut tx = self.pool.begin().await?;
        let changed = write_bulk_edit(&mut tx, self.user, bulk).await?;
        tx.commit().await?;
        Ok(changed)
    }

    /// Replaces a transaction's fields and copies `bulk`'s fields onto the
    /// transactions it lists, all in one database transaction: if anything
    /// fails, nothing changes.
    ///
    /// Returns the updated transaction and how many others were changed.
    ///
    /// # Errors
    ///
    /// As [`UserStore::update_transaction`], plus [`StoreError::Validation`] if a
    /// copied account would leave a transaction with the same From and To.
    pub async fn update_transaction_with_matching(
        &self,
        id: TransactionId,
        draft: &TransactionDraft,
        bulk: &BulkEdit,
    ) -> Result<(Transaction, u64)> {
        draft.validate()?;
        let mut tx = self.pool.begin().await?;
        let saved = write_transaction(&mut tx, self.user, Some(id), draft).await?;
        let matching = write_bulk_edit(&mut tx, self.user, bulk).await?;
        tx.commit().await?;
        Ok((self.transaction(saved).await?, matching))
    }

    async fn transaction(&self, id: TransactionId) -> Result<Transaction> {
        let row: TransactionRow =
            sqlx::query_as(concat!(transaction_select!(), " WHERE t.id = $1"))
                .bind(id)
                .fetch_one(&self.pool)
                .await?;
        Ok(row.into())
    }

    async fn save_transaction(
        &self,
        id: Option<TransactionId>,
        draft: &TransactionDraft,
    ) -> Result<Transaction> {
        draft.validate()?;
        let mut tx = self.pool.begin().await?;
        let saved = write_transaction(&mut tx, self.user, id, draft).await?;
        tx.commit().await?;
        self.transaction(saved).await
    }
}

/// Moves account `from`'s transactions and bills to `into` and deletes
/// `from`, inside the caller's database transaction. Transactions between
/// the two are deleted; a bill between the two loses its `from` side.
/// Returns how many transactions moved and how many were deleted.
async fn merge_into(
    conn: &mut PgConnection,
    user: UserId,
    from: AccountId,
    into: AccountId,
) -> Result<(u64, u64)> {
    let deleted = sqlx::query(
        "DELETE FROM transactions
             WHERE user_id = $3
               AND ((from_account_id = $1 AND to_account_id = $2)
                 OR (from_account_id = $2 AND to_account_id = $1))",
    )
    .bind(from)
    .bind(into)
    .bind(user)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    let moved = sqlx::query(
        "UPDATE transactions SET
                 from_account_id = CASE WHEN from_account_id = $1 THEN $2 ELSE from_account_id END,
                 to_account_id = CASE WHEN to_account_id = $1 THEN $2 ELSE to_account_id END
             WHERE user_id = $3 AND (from_account_id = $1 OR to_account_id = $1)",
    )
    .bind(from)
    .bind(into)
    .bind(user)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    sqlx::query(
        "UPDATE bills SET
                 from_account_id = CASE
                     WHEN from_account_id = $1 AND to_account_id = $2 THEN NULL
                     WHEN from_account_id = $1 THEN $2
                     ELSE from_account_id END,
                 to_account_id = CASE
                     WHEN to_account_id = $1 AND from_account_id = $2 THEN NULL
                     WHEN to_account_id = $1 THEN $2
                     ELSE to_account_id END
             WHERE user_id = $3 AND (from_account_id = $1 OR to_account_id = $1)",
    )
    .bind(from)
    .bind(into)
    .bind(user)
    .execute(&mut *conn)
    .await?;
    sqlx::query("DELETE FROM accounts WHERE id = $1 AND user_id = $2")
        .bind(from)
        .bind(user)
        .execute(&mut *conn)
        .await?;
    Ok((moved, deleted))
}

/// Copies `bulk`'s set fields onto its transactions inside the caller's
/// database transaction, creating new account and category names. Returns
/// how many transactions changed.
async fn write_bulk_edit(conn: &mut PgConnection, user: UserId, bulk: &BulkEdit) -> Result<u64> {
    if bulk.ids.is_empty() {
        return Ok(0);
    }
    let from = match bulk.from_account.as_deref() {
        Some(name) => Some(account_id(conn, user, require_name(name, "from account")?).await?),
        None => None,
    };
    let to = match bulk.to_account.as_deref() {
        Some(name) => Some(account_id(conn, user, require_name(name, "to account")?).await?),
        None => None,
    };
    let category = match bulk.category.as_deref() {
        Some(name) => Some(category_id(conn, user, name.trim()).await?),
        None => None,
    };
    let ids: Vec<i64> = bulk.ids.iter().map(|id| id.0).collect();
    let same_account: bool = sqlx::query_scalar(
        "SELECT EXISTS (
             SELECT 1 FROM transactions
             WHERE id = ANY($1) AND user_id = $4
               AND COALESCE($2, from_account_id) = COALESCE($3, to_account_id)
         )",
    )
    .bind(&ids)
    .bind(from)
    .bind(to)
    .bind(user)
    .fetch_one(&mut *conn)
    .await?;
    if same_account {
        return Err(ValidationError::SameAccount.into());
    }
    let changed = sqlx::query(
        "UPDATE transactions SET
             memo = COALESCE($2, memo),
             category_id = COALESCE($3, category_id),
             from_account_id = COALESCE($4, from_account_id),
             to_account_id = COALESCE($5, to_account_id)
         WHERE id = ANY($1) AND user_id = $6",
    )
    .bind(&ids)
    .bind(bulk.memo.as_deref().map(str::trim))
    .bind(category)
    .bind(from)
    .bind(to)
    .bind(user)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    Ok(changed)
}

/// Inserts (`id` is `None`) or replaces a transaction inside the caller's
/// database transaction, creating new account and category names.
async fn write_transaction(
    conn: &mut PgConnection,
    user: UserId,
    id: Option<TransactionId>,
    draft: &TransactionDraft,
) -> Result<TransactionId> {
    let from = account_id(&mut *conn, user, draft.from_account.trim()).await?;
    let to = account_id(&mut *conn, user, draft.to_account.trim()).await?;
    let category = category_id(&mut *conn, user, draft.category_name()).await?;
    let sql = if id.is_some() {
        "UPDATE transactions SET date = $2, memo = $3, amount_cents = $4, category_id = $5,
                from_account_id = $6, to_account_id = $7
         WHERE user_id = $1 AND id = $8 RETURNING id"
    } else {
        "INSERT INTO transactions
             (user_id, date, memo, amount_cents, category_id, from_account_id, to_account_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id"
    };
    let query = sqlx::query_scalar(sql)
        .bind(user)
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
    let saved: Option<TransactionId> = query.fetch_optional(&mut *conn).await?;
    saved.ok_or(StoreError::NotFound {
        kind: "transaction",
        id: id.map_or(0, |i| i.0),
    })
}

/// Returns the id of the user's account called `name` (ignoring case),
/// creating it if needed. Runs inside the caller's transaction so a failed
/// save leaves no stray accounts behind.
async fn account_id(conn: &mut PgConnection, user: UserId, name: &str) -> Result<AccountId> {
    let id = sqlx::query_scalar(
        "WITH inserted AS (
             INSERT INTO accounts (user_id, name) VALUES ($1, $2)
             ON CONFLICT (user_id, (lower(name))) DO NOTHING
             RETURNING id
         )
         SELECT id FROM inserted
         UNION ALL
         SELECT id FROM accounts WHERE user_id = $1 AND lower(name) = lower($2)
         LIMIT 1",
    )
    .bind(user)
    .bind(name)
    .fetch_one(conn)
    .await?;
    Ok(id)
}

/// Returns the id of the user's category called `name` (ignoring case),
/// creating it if needed, inside the caller's transaction like
/// [`account_id`].
async fn category_id(conn: &mut PgConnection, user: UserId, name: &str) -> Result<CategoryId> {
    let id = sqlx::query_scalar(
        "WITH inserted AS (
             INSERT INTO categories (user_id, name) VALUES ($1, $2)
             ON CONFLICT (user_id, (lower(name))) DO NOTHING
             RETURNING id
         )
         SELECT id FROM inserted
         UNION ALL
         SELECT id FROM categories WHERE user_id = $1 AND lower(name) = lower($2)
         LIMIT 1",
    )
    .bind(user)
    .bind(name)
    .fetch_one(conn)
    .await?;
    Ok(id)
}

async fn optional_account_id(
    conn: &mut PgConnection,
    user: UserId,
    name: Option<&str>,
) -> Result<Option<AccountId>> {
    match name {
        Some(name) => Ok(Some(account_id(conn, user, name).await?)),
        None => Ok(None),
    }
}
