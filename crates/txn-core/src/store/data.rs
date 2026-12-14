//! [`UserStore`]: one user's categories, accounts, bills, transactions,
//! repeats and settings.
//!
//! Every query is limited to the user's own rows, so an id belonging to
//! someone else behaves exactly like one that doesn't exist. Composite
//! foreign keys in the schema back this up: a row can never point at another
//! user's account or category.

use chrono::NaiveDate;
use serde::Deserialize;
use sqlx::types::Json;
use sqlx::{PgConnection, PgPool};

use super::rows::{
    BillRow, ReconciliationRow, RepeatRow, TransactionRow, bill_select, repeat_select,
    transaction_select,
};
use super::{Result, StoreError, duplicate_or};
use crate::accounts::{AccountMerge, AccountsRenamed};
use crate::api::{AccountUpdate, DataReset, ReconcileRequest};
use crate::bulk::BulkEdit;
use crate::import::ImportBatch;
use crate::model::{
    Account, AccountId, Bill, BillDraft, BillId, Category, CategoryId, OTHER_CATEGORY,
    Reconciliation, Repeat, RepeatDraft, RepeatId, Transaction, TransactionDraft, TransactionId,
    UserId, ValidationError, names_match, require_name,
};
use crate::money::Money;
use crate::schedule::{MAX_OCCURRENCES, ScheduleError, horizon};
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

    /// Deletes every transaction, repeat, bill, account and user category of
    /// this user in one database transaction. Their built-in "Other" and "Start"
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
        // Children first: transactions reference repeats, and transactions,
        // repeats and bills reference accounts and categories.
        let transactions = delete("DELETE FROM transactions WHERE user_id = $1").await?;
        delete("DELETE FROM repeats WHERE user_id = $1").await?;
        // Deleting the accounts would cascade to these too.
        delete("DELETE FROM reconciliations WHERE user_id = $1").await?;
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

    /// Deletes a category, moving its transactions, bills and repeats to
    /// "Other".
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
        for sql in [
            "UPDATE bills SET category_id = $3 WHERE category_id = $1 AND user_id = $2",
            "UPDATE repeats SET category_id = $3 WHERE category_id = $1 AND user_id = $2",
        ] {
            sqlx::query(sql)
                .bind(id)
                .bind(self.user)
                .bind(other.id)
                .execute(&mut *tx)
                .await?;
        }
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
    /// transactions, repeats and bills move to `into`, transactions and
    /// repeats between the two are deleted (they would go from `into` to
    /// itself), a bill between the two loses its `from` side, and `from` is
    /// deleted.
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

    /// Loads categories, accounts, bills, transactions, repeats and
    /// reconciliations in one go. It does not top up repeats; call [`UserStore::extend_repeats`]
    /// first.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn snapshot(&self) -> Result<Snapshot> {
        let (categories, accounts, bills, transactions, repeats, reconciliations) = tokio::try_join!(
            self.categories(),
            self.accounts(),
            self.bills(),
            self.transactions(),
            self.repeats(),
            self.reconciliations()
        )?;
        Ok(Snapshot {
            categories,
            accounts,
            bills,
            transactions,
            repeats,
            reconciliations,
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

    /// Replaces a transaction's fields. An occurrence of a repeat is marked
    /// edited, so editing or deleting the repeat leaves it alone. The
    /// draft's cleared marks are saved, except that a side whose account
    /// changes becomes uncleared.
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
    /// account and category names are created as usual. Every side on
    /// [`ImportBatch::cleared_account`] (ignoring case) is saved cleared.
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
        let cleared = batch
            .cleared_account
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty());
        let on_cleared = |name: &str| cleared.is_some_and(|c| names_match(c, name));
        for draft in &batch.transactions {
            let draft = TransactionDraft {
                from_cleared: draft.from_cleared || on_cleared(&draft.from_account),
                to_cleared: draft.to_cleared || on_cleared(&draft.to_account),
                ..draft.clone()
            };
            write_transaction(&mut tx, self.user, None, &draft).await?;
        }
        tx.commit().await?;
        Ok(batch.transactions.len())
    }

    /// Copies `bulk`'s set fields onto the transactions it lists, all in one
    /// database transaction. Returns how many changed. Ids of other users'
    /// transactions are ignored. A side whose account changes becomes
    /// uncleared; other cleared marks stay.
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

    // ---- reconcile --------------------------------------------------------

    /// Every reconciliation, newest statement first.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn reconciliations(&self) -> Result<Vec<Reconciliation>> {
        let rows: Vec<ReconciliationRow> = sqlx::query_as(
            "SELECT id, account_id, statement_date, balance_cents FROM reconciliations
             WHERE user_id = $1 ORDER BY statement_date DESC, id DESC",
        )
        .bind(self.user)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(Reconciliation::from).collect())
    }

    /// Reconciles `account` against a statement in one database
    /// transaction: marks `account`'s side of each listed transaction
    /// cleared, checks the account's cleared balance as of the statement
    /// date equals `request.balance`, and saves the reconciliation. Returns
    /// it and how many transactions were listed.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`] for a missing account (or another user's);
    /// [`StoreError::Validation`] with [`ValidationError::NotOnAccount`] for
    /// a transaction that isn't the user's or doesn't involve the account,
    /// or [`ValidationError::Unbalanced`] when the cleared balance doesn't
    /// match. Nothing changes then.
    pub async fn reconcile(
        &self,
        account: AccountId,
        request: &ReconcileRequest,
    ) -> Result<(Reconciliation, usize)> {
        self.account(account).await?;
        let mut ids: Vec<i64> = request.transactions.iter().map(|id| id.0).collect();
        ids.sort_unstable();
        ids.dedup();
        let mut tx = self.pool.begin().await?;
        let marked: Vec<i64> = sqlx::query_scalar(
            "UPDATE transactions SET
                 from_cleared = from_cleared OR from_account_id = $3,
                 to_cleared = to_cleared OR to_account_id = $3
             WHERE id = ANY($1) AND user_id = $2
               AND (from_account_id = $3 OR to_account_id = $3)
             RETURNING id",
        )
        .bind(&ids)
        .bind(self.user)
        .bind(account)
        .fetch_all(&mut *tx)
        .await?;
        if let Some(&missing) = ids.iter().find(|id| !marked.contains(id)) {
            return Err(ValidationError::NotOnAccount(TransactionId(missing)).into());
        }
        let cleared: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(CASE
                     WHEN to_account_id = $2 AND to_cleared THEN amount_cents
                     WHEN from_account_id = $2 AND from_cleared THEN -amount_cents
                     ELSE 0 END), 0)::BIGINT
             FROM transactions
             WHERE user_id = $1 AND date <= $3
               AND (from_account_id = $2 OR to_account_id = $2)",
        )
        .bind(self.user)
        .bind(account)
        .bind(request.statement_date)
        .fetch_one(&mut *tx)
        .await?;
        let cleared = Money::from_cents(cleared);
        if cleared != request.balance {
            return Err(ValidationError::Unbalanced {
                statement: request.balance,
                cleared,
            }
            .into());
        }
        let row: ReconciliationRow = sqlx::query_as(
            "INSERT INTO reconciliations (user_id, account_id, statement_date, balance_cents)
             VALUES ($1, $2, $3, $4)
             RETURNING id, account_id, statement_date, balance_cents",
        )
        .bind(self.user)
        .bind(account)
        .bind(request.statement_date)
        .bind(request.balance.cents())
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok((row.into(), ids.len()))
    }

    // ---- repeats ----------------------------------------------------------

    /// All repeats, alphabetical by memo ignoring case.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn repeats(&self) -> Result<Vec<Repeat>> {
        let rows: Vec<RepeatRow> = sqlx::query_as(concat!(
            repeat_select!(),
            " WHERE r.user_id = $1 ORDER BY lower(r.memo), r.id"
        ))
        .bind(self.user)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(Repeat::from).collect())
    }

    async fn repeat(&self, id: RepeatId) -> Result<Repeat> {
        let row: Option<RepeatRow> = sqlx::query_as(concat!(
            repeat_select!(),
            " WHERE r.id = $1 AND r.user_id = $2"
        ))
        .bind(id)
        .bind(self.user)
        .fetch_optional(&self.pool)
        .await?;
        row.map(Repeat::from).ok_or(StoreError::NotFound {
            kind: "repeat",
            id: id.0,
        })
    }

    /// Saves a repeat and its occurrences from its start through the earlier
    /// of its end and [`horizon`]`(today)`, in one database transaction,
    /// creating any new account or category names. Returns the repeat and
    /// how many transactions were saved.
    ///
    /// # Errors
    ///
    /// [`StoreError::Validation`] if the draft breaks a rule, including
    /// [`ScheduleError::TooMany`] occurrences at once; nothing is saved.
    pub async fn create_repeat(
        &self,
        draft: &RepeatDraft,
        today: NaiveDate,
    ) -> Result<(Repeat, usize)> {
        draft.validate()?;
        let through = horizon(today);
        let dates = draft
            .rule
            .dates_in(draft.start(), None, through)
            .map_err(ValidationError::from)?;
        let mut tx = self.pool.begin().await?;
        let id = write_repeat(&mut tx, self.user, None, draft, through).await?;
        let created = insert_occurrences(&mut tx, self.user, id, &dates).await?;
        tx.commit().await?;
        Ok((self.repeat(id).await?, created))
    }

    /// Tops up every repeat: adds the occurrences after its
    /// `generated_through` up to the earlier of its end and
    /// [`horizon`]`(today)`, then moves `generated_through` on. Running it
    /// again on the same day adds nothing. Returns how many transactions
    /// were added.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure; nothing is added then.
    pub async fn extend_repeats(&self, today: NaiveDate) -> Result<usize> {
        let through = horizon(today);
        let mut tx = self.pool.begin().await?;
        // Locking the rows makes concurrent snapshot loads wait, and then
        // see the advanced `generated_through`.
        let due: Vec<RepeatRow> = sqlx::query_as(concat!(
            repeat_select!(),
            " WHERE r.user_id = $1 AND r.generated_through < LEAST(COALESCE(r.until, $2), $2)
              FOR UPDATE OF r"
        ))
        .bind(self.user)
        .bind(through)
        .fetch_all(&mut *tx)
        .await?;
        let mut added = 0;
        for repeat in due.into_iter().map(Repeat::from) {
            let end = repeat
                .rule
                .until
                .map_or(through, |until| until.min(through));
            let mut after = repeat.generated_through;
            // In chunks, so a long absence can't build one huge insert.
            loop {
                let dates: Vec<NaiveDate> = repeat
                    .rule
                    .occurrences(repeat.start)
                    .skip_while(|date| *date <= after)
                    .take_while(|date| *date <= end)
                    .take(MAX_OCCURRENCES)
                    .collect();
                added += insert_occurrences(&mut tx, self.user, repeat.id, &dates).await?;
                match dates.last() {
                    Some(last) if dates.len() == MAX_OCCURRENCES => after = *last,
                    _ => break,
                }
            }
            sqlx::query("UPDATE repeats SET generated_through = $3 WHERE id = $1 AND user_id = $2")
                .bind(repeat.id)
                .bind(self.user)
                .bind(end)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(added)
    }

    /// Replaces a repeat's rule (its start may change too) in one database
    /// transaction. Its occurrences after `today` that weren't edited on
    /// their own are deleted and generated again through
    /// [`horizon`]`(today)`, skipping days that already have an edited
    /// occurrence. Past occurrences stay as they are. Returns the repeat
    /// and how many transactions were saved.
    ///
    /// # Errors
    ///
    /// As [`UserStore::create_repeat`], plus [`StoreError::NotFound`] for a
    /// missing repeat (or another user's).
    pub async fn update_repeat(
        &self,
        id: RepeatId,
        draft: &RepeatDraft,
        today: NaiveDate,
    ) -> Result<(Repeat, usize)> {
        draft.validate()?;
        let through = horizon(today);
        let dates = draft
            .rule
            .dates_in(draft.start(), Some(today), through)
            .map_err(ValidationError::from)?;
        let mut tx = self.pool.begin().await?;
        write_repeat(&mut tx, self.user, Some(id), draft, through).await?;
        delete_upcoming(&mut tx, self.user, id, today).await?;
        let edited: Vec<NaiveDate> = sqlx::query_scalar(
            "SELECT date FROM transactions
             WHERE user_id = $1 AND repeat_id = $2 AND date > $3 AND repeat_edited",
        )
        .bind(self.user)
        .bind(id)
        .bind(today)
        .fetch_all(&mut *tx)
        .await?;
        let dates: Vec<NaiveDate> = dates
            .into_iter()
            .filter(|date| !edited.contains(date))
            .collect();
        let created = insert_occurrences(&mut tx, self.user, id, &dates).await?;
        tx.commit().await?;
        Ok((self.repeat(id).await?, created))
    }

    /// Deletes a repeat and its occurrences after `today` that weren't
    /// edited on their own, in one database transaction. Past and edited
    /// occurrences stay as ordinary transactions. Returns how many
    /// transactions were deleted.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`] for a missing repeat (or another user's).
    pub async fn delete_repeat(&self, id: RepeatId, today: NaiveDate) -> Result<usize> {
        let mut tx = self.pool.begin().await?;
        let found: Option<RepeatId> =
            sqlx::query_scalar("SELECT id FROM repeats WHERE id = $1 AND user_id = $2 FOR UPDATE")
                .bind(id)
                .bind(self.user)
                .fetch_optional(&mut *tx)
                .await?;
        if found.is_none() {
            return Err(StoreError::NotFound {
                kind: "repeat",
                id: id.0,
            });
        }
        let removed = delete_upcoming(&mut tx, self.user, id, today).await?;
        // The foreign key sets the remaining occurrences' `repeat_id` to NULL.
        sqlx::query("DELETE FROM repeats WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(self.user)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(removed)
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

/// Moves account `from`'s transactions, repeats and bills to `into` and
/// deletes `from`, inside the caller's database transaction. Transactions
/// and repeats between the two are deleted; a bill between the two loses
/// its `from` side.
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
    // Their transactions are gone with the ones above; past ones too, as
    // they would also go from `into` to itself.
    sqlx::query(
        "DELETE FROM repeats
             WHERE user_id = $3
               AND ((from_account_id = $1 AND to_account_id = $2)
                 OR (from_account_id = $2 AND to_account_id = $1))",
    )
    .bind(from)
    .bind(into)
    .bind(user)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "UPDATE repeats SET
                 from_account_id = CASE WHEN from_account_id = $1 THEN $2 ELSE from_account_id END,
                 to_account_id = CASE WHEN to_account_id = $1 THEN $2 ELSE to_account_id END
             WHERE user_id = $3 AND (from_account_id = $1 OR to_account_id = $1)",
    )
    .bind(from)
    .bind(into)
    .bind(user)
    .execute(&mut *conn)
    .await?;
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
    // Moved sides keep their cleared marks; `from`'s reconciliations go
    // with it (the foreign key cascades).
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
             to_account_id = COALESCE($5, to_account_id),
             from_cleared = from_cleared AND COALESCE($4, from_account_id) = from_account_id,
             to_cleared = to_cleared AND COALESCE($5, to_account_id) = to_account_id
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
/// database transaction, creating new account and category names. The
/// draft's cleared marks are saved, but replacing a side's account clears
/// that side's mark.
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
        // SET expressions see the old row, so `from_account_id = $6` asks
        // whether the From account stays the same.
        "UPDATE transactions SET date = $2, memo = $3, amount_cents = $4, category_id = $5,
                from_account_id = $6, to_account_id = $7,
                from_cleared = ($8 AND from_account_id = $6),
                to_cleared = ($9 AND to_account_id = $7),
                repeat_edited = (repeat_id IS NOT NULL)
         WHERE user_id = $1 AND id = $10 RETURNING id"
    } else {
        "INSERT INTO transactions
             (user_id, date, memo, amount_cents, category_id, from_account_id, to_account_id,
              from_cleared, to_cleared)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING id"
    };
    let query = sqlx::query_scalar(sql)
        .bind(user)
        .bind(draft.date)
        .bind(draft.memo.trim())
        .bind(draft.amount.cents())
        .bind(category)
        .bind(from)
        .bind(to)
        .bind(draft.from_cleared)
        .bind(draft.to_cleared);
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

/// Inserts (`id` is `None`) or replaces a repeat's row inside the caller's
/// database transaction, creating new account and category names, with
/// `generated_through` set as given. Its transactions are left alone.
async fn write_repeat(
    conn: &mut PgConnection,
    user: UserId,
    id: Option<RepeatId>,
    draft: &RepeatDraft,
    generated_through: NaiveDate,
) -> Result<RepeatId> {
    let txn = &draft.transaction;
    let every = i32::try_from(draft.rule.every)
        .map_err(|_| ValidationError::from(ScheduleError::BadPeriod))?;
    let from = account_id(&mut *conn, user, txn.from_account.trim()).await?;
    let to = account_id(&mut *conn, user, txn.to_account.trim()).await?;
    let category = category_id(&mut *conn, user, txn.category_name()).await?;
    let sql = if id.is_some() {
        "UPDATE repeats SET memo = $2, amount_cents = $3, category_id = $4,
                from_account_id = $5, to_account_id = $6, start_date = $7, every = $8,
                unit = $9, until = $10, generated_through = $11
         WHERE user_id = $1 AND id = $12 RETURNING id"
    } else {
        "INSERT INTO repeats
             (user_id, memo, amount_cents, category_id, from_account_id, to_account_id,
              start_date, every, unit, until, generated_through)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) RETURNING id"
    };
    let query = sqlx::query_scalar(sql)
        .bind(user)
        .bind(txn.memo.trim())
        .bind(txn.amount.cents())
        .bind(category)
        .bind(from)
        .bind(to)
        .bind(draft.start())
        .bind(every)
        .bind(draft.rule.interval.key())
        .bind(draft.rule.until)
        .bind(generated_through);
    let query = match id {
        Some(id) => query.bind(id),
        None => query,
    };
    let saved: Option<RepeatId> = query.fetch_optional(&mut *conn).await?;
    saved.ok_or(StoreError::NotFound {
        kind: "repeat",
        id: id.map_or(0, |i| i.0),
    })
}

/// Inserts one occurrence of repeat `id` on each of `dates`, copying the
/// repeat's memo, amount, category and accounts, inside the caller's
/// database transaction. Returns how many were inserted.
async fn insert_occurrences(
    conn: &mut PgConnection,
    user: UserId,
    id: RepeatId,
    dates: &[NaiveDate],
) -> Result<usize> {
    if dates.is_empty() {
        return Ok(0);
    }
    let inserted = sqlx::query(
        "INSERT INTO transactions
             (user_id, date, memo, amount_cents, category_id, from_account_id, to_account_id,
              repeat_id)
         SELECT r.user_id, d.date, r.memo, r.amount_cents, r.category_id, r.from_account_id,
                r.to_account_id, r.id
         FROM repeats r CROSS JOIN unnest($3::date[]) AS d(date)
         WHERE r.id = $1 AND r.user_id = $2",
    )
    .bind(id)
    .bind(user)
    .bind(dates)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    Ok(usize::try_from(inserted).unwrap_or(usize::MAX))
}

/// Deletes repeat `id`'s occurrences after `today` that weren't edited on
/// their own, inside the caller's database transaction. Returns how many.
async fn delete_upcoming(
    conn: &mut PgConnection,
    user: UserId,
    id: RepeatId,
    today: NaiveDate,
) -> Result<usize> {
    let deleted = sqlx::query(
        "DELETE FROM transactions
         WHERE user_id = $1 AND repeat_id = $2 AND date > $3 AND NOT repeat_edited",
    )
    .bind(user)
    .bind(id)
    .bind(today)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    Ok(usize::try_from(deleted).unwrap_or(usize::MAX))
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
