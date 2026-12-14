//! [`UserStore`]: one user's categories, accounts, transactions, repeats,
//! reconciliations and settings.
//!
//! Every query is limited to the user's own rows, so an id belonging to
//! someone else behaves exactly like one that doesn't exist. Composite
//! foreign keys in the schema back this up: a row can never point at another
//! user's account or category.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, SubsecRound, Utc};
use serde::Deserialize;
use sqlx::types::Json;
use sqlx::{PgConnection, PgExecutor, PgPool};

use super::rows::{
    ReconciliationRow, RepeatRow, TransactionRow, repeat_select, transaction_select,
};
use super::{Result, StoreError, duplicate_or};
use crate::accounts::{AccountMerge, AccountsRenamed};
use crate::api::{AccountUpdate, DataReset, ReconcileRequest, RestoreSummary};
use crate::backup::{
    Backup, BackupAccount, BackupCategory, BackupReconciliation, BackupRepeat, BackupTransaction,
    category_or_other,
};
use crate::bulk::BulkEdit;
use crate::import::ImportBatch;
use crate::model::{
    Account, AccountId, Category, CategoryId, OTHER_CATEGORY, Reconciliation, Repeat, RepeatDraft,
    RepeatId, START_CATEGORY, Transaction, TransactionDraft, TransactionId, UserId,
    ValidationError, names_match, require_name,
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
        read_settings(&self.pool, self.user).await
    }

    /// Saves the user's settings, replacing any saved before. The sync
    /// interval is clamped into range first.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn save_settings(&self, settings: &UserSettings) -> Result<()> {
        write_settings(&self.pool, self.user, settings).await
    }

    // ---- reset ------------------------------------------------------------

    /// Deletes every transaction, repeat, account and user category of
    /// this user in one database transaction. Their built-in "Other" and "Start"
    /// categories are kept; other users are untouched.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure; nothing is deleted then.
    pub async fn reset_all(&self) -> Result<DataReset> {
        let mut tx = self.pool.begin().await?;
        let reset = delete_all(&mut tx, self.user).await?;
        tx.commit().await?;
        Ok(reset)
    }

    // ---- backup and restore -----------------------------------------------

    /// Everything of this user's as a [`Backup`]: settings, categories and
    /// accounts (alphabetical ignoring case), repeats (numbered 1, 2, 3… in
    /// the order they were made), transactions (oldest first) and
    /// reconciliations (oldest statement first), read in one read-only
    /// `REPEATABLE READ` transaction so the parts agree. `created_at` is
    /// now (UTC, whole seconds).
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn backup(&self) -> Result<Backup> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await?;
        let settings = read_settings(&mut *tx, self.user).await?;
        let categories: Vec<Category> = sqlx::query_as(
            "SELECT id, name, is_protected FROM categories WHERE user_id = $1
             ORDER BY lower(name), id",
        )
        .bind(self.user)
        .fetch_all(&mut *tx)
        .await?;
        let accounts: Vec<Account> = sqlx::query_as(
            "SELECT id, name, tracked FROM accounts WHERE user_id = $1 ORDER BY lower(name), id",
        )
        .bind(self.user)
        .fetch_all(&mut *tx)
        .await?;
        let repeats: Vec<RepeatRow> = sqlx::query_as(concat!(
            repeat_select!(),
            " WHERE r.user_id = $1 ORDER BY r.id"
        ))
        .bind(self.user)
        .fetch_all(&mut *tx)
        .await?;
        let transactions: Vec<TransactionRow> = sqlx::query_as(concat!(
            transaction_select!(),
            " WHERE t.user_id = $1 ORDER BY t.date, t.id"
        ))
        .bind(self.user)
        .fetch_all(&mut *tx)
        .await?;
        let reconciliations: Vec<(String, NaiveDate, i64, DateTime<Utc>)> = sqlx::query_as(
            "SELECT a.name, r.statement_date, r.balance_cents, r.created_at
             FROM reconciliations r JOIN accounts a ON a.id = r.account_id
             WHERE r.user_id = $1 ORDER BY r.statement_date, r.id",
        )
        .bind(self.user)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;

        let repeats: Vec<Repeat> = repeats.into_iter().map(Repeat::from).collect();
        let file_id = |id: RepeatId| {
            repeats
                .iter()
                .position(|r| r.id == id)
                .and_then(|i| u64::try_from(i + 1).ok())
        };
        let mut backup = Backup::new(Utc::now().trunc_subsecs(0), settings);
        backup.categories = categories
            .into_iter()
            .map(|c| BackupCategory { name: c.name })
            .collect();
        backup.accounts = accounts
            .into_iter()
            .map(|a| BackupAccount {
                name: a.name,
                tracked: a.tracked,
            })
            .collect();
        backup.transactions = transactions
            .into_iter()
            .map(|row| {
                let txn = Transaction::from(row);
                let repeat = txn.repeat.and_then(file_id);
                backup_transaction(txn, repeat)
            })
            .collect();
        backup.repeats = repeats.into_iter().zip(1..).map(backup_repeat).collect();
        backup.reconciliations = reconciliations
            .into_iter()
            .map(
                |(account, statement_date, balance, created_at)| BackupReconciliation {
                    account,
                    statement_date,
                    balance: Money::from_cents(balance),
                    created_at,
                },
            )
            .collect();
        Ok(backup)
    }

    /// Replaces all this user's data and settings with `backup`, in one
    /// database transaction: deletes everything [`reset_all`](Self::reset_all)
    /// deletes, saves the settings, then the categories (names matching the
    /// built-in "Other" and "Start", ignoring case, are the user's own
    /// built-ins), accounts, repeats, transactions and reconciliations.
    /// Repeats are not topped up here (`generated_through` is restored; the
    /// next snapshot load tops them up). Other users are untouched.
    ///
    /// # Errors
    ///
    /// [`StoreError::Validation`] with [`ValidationError::Backup`] if the
    /// backup breaks a rule, or [`StoreError::Database`]; nothing changes
    /// then.
    pub async fn restore(&self, backup: &Backup) -> Result<RestoreSummary> {
        backup.validate().map_err(ValidationError::from)?;
        let mut tx = self.pool.begin().await?;
        let deleted = delete_all(&mut tx, self.user).await?;
        write_settings(&mut *tx, self.user, &backup.settings).await?;
        let categories = restore_categories(&mut tx, self.user, backup).await?;
        let accounts = restore_accounts(&mut tx, self.user, backup).await?;
        let repeats = restore_repeats(&mut tx, self.user, backup, &categories, &accounts).await?;
        restore_transactions(&mut tx, self.user, backup, &categories, &accounts, &repeats).await?;
        restore_reconciliations(&mut tx, self.user, backup, &accounts).await?;
        tx.commit().await?;
        Ok(RestoreSummary {
            deleted,
            restored: backup.counts(),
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

    /// Deletes a category, moving its transactions and repeats to "Other".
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
        sqlx::query("UPDATE repeats SET category_id = $3 WHERE category_id = $1 AND user_id = $2")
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
    /// transactions and repeats move to `into`, transactions and repeats
    /// between the two are deleted (they would go from `into` to itself), and
    /// `from` is deleted.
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

    /// Loads categories, accounts, transactions, repeats and
    /// reconciliations in one go. It does not top up repeats; call [`UserStore::extend_repeats`]
    /// first.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn snapshot(&self) -> Result<Snapshot> {
        let (categories, accounts, transactions, repeats, reconciliations) = tokio::try_join!(
            self.categories(),
            self.accounts(),
            self.transactions(),
            self.repeats(),
            self.reconciliations()
        )?;
        Ok(Snapshot {
            categories,
            accounts,
            transactions,
            repeats,
            reconciliations,
        })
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

/// `txn` as written in a backup, with its repeat's file-local id.
fn backup_transaction(txn: Transaction, repeat: Option<u64>) -> BackupTransaction {
    BackupTransaction {
        date: txn.date,
        memo: txn.memo,
        amount: txn.amount,
        category: txn.category.name,
        from: txn.from.name,
        to: txn.to.name,
        repeat,
        repeat_edited: txn.repeat_edited,
        from_cleared: txn.from_cleared,
        to_cleared: txn.to_cleared,
    }
}

/// `repeat` as written in a backup, with file-local id `id`.
fn backup_repeat((repeat, id): (Repeat, u64)) -> BackupRepeat {
    BackupRepeat {
        id,
        memo: repeat.memo,
        amount: repeat.amount,
        category: repeat.category.name,
        from: repeat.from.name,
        to: repeat.to.name,
        start_date: repeat.start,
        every: repeat.rule.every,
        unit: repeat.rule.interval,
        until: repeat.rule.until,
        generated_through: repeat.generated_through,
    }
}

/// The user's saved settings, the defaults when none are saved, and per
/// field when a saved one can't be read.
async fn read_settings<'e>(conn: impl PgExecutor<'e>, user: UserId) -> Result<UserSettings> {
    let saved: Option<Json<serde_json::Value>> =
        sqlx::query_scalar("SELECT settings FROM user_settings WHERE user_id = $1")
            .bind(user)
            .fetch_optional(conn)
            .await?;
    Ok(saved
        .and_then(|Json(value)| UserSettings::deserialize(value).ok())
        .unwrap_or_default())
}

/// Saves the user's settings (clamped), replacing any saved before.
async fn write_settings<'e>(
    conn: impl PgExecutor<'e>,
    user: UserId,
    settings: &UserSettings,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO user_settings (user_id, settings) VALUES ($1, $2)
         ON CONFLICT (user_id) DO UPDATE SET settings = EXCLUDED.settings",
    )
    .bind(user)
    .bind(Json(settings.clamped()))
    .execute(conn)
    .await?;
    Ok(())
}

/// Deletes every transaction, repeat, reconciliation, account and user
/// category of `user` inside the caller's database transaction, keeping the
/// built-in categories. Returns what was removed.
async fn delete_all(conn: &mut PgConnection, user: UserId) -> Result<DataReset> {
    let mut delete = async |sql: &'static str| -> Result<u64> {
        Ok(sqlx::query(sql)
            .bind(user)
            .execute(&mut *conn)
            .await?
            .rows_affected())
    };
    // Children first: transactions reference repeats, and transactions
    // and repeats reference accounts and categories.
    let transactions = delete("DELETE FROM transactions WHERE user_id = $1").await?;
    delete("DELETE FROM repeats WHERE user_id = $1").await?;
    // Deleting the accounts would cascade to these too.
    delete("DELETE FROM reconciliations WHERE user_id = $1").await?;
    let accounts = delete("DELETE FROM accounts WHERE user_id = $1").await?;
    // The protect trigger would reject the built-ins, so skip them.
    let categories =
        delete("DELETE FROM categories WHERE user_id = $1 AND NOT is_protected").await?;
    Ok(DataReset {
        transactions,
        accounts,
        categories,
    })
}

/// Database ids by name key (trimmed, lower case), as restored.
type IdsByName = HashMap<String, i64>;

/// The key names are looked up by, like [`names_match`].
fn name_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Looks up a name the backup was validated to contain.
fn lookup(ids: &IdsByName, name: &str) -> Result<i64> {
    ids.get(&name_key(name)).copied().ok_or_else(|| {
        StoreError::Validation(ValidationError::Blank(format!("\"{}\"", name.trim())))
    })
}

/// Inserts the backup's categories other than the built-ins, returning the
/// ids of all the user's categories by name.
async fn restore_categories(
    conn: &mut PgConnection,
    user: UserId,
    backup: &Backup,
) -> Result<IdsByName> {
    let names: Vec<&str> = backup
        .categories
        .iter()
        .map(|c| c.name.trim())
        .filter(|name| !names_match(name, OTHER_CATEGORY) && !names_match(name, START_CATEGORY))
        .collect();
    sqlx::query("INSERT INTO categories (user_id, name) SELECT $1, unnest($2::text[])")
        .bind(user)
        .bind(&names)
        .execute(&mut *conn)
        .await?;
    let rows: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, name FROM categories WHERE user_id = $1")
            .bind(user)
            .fetch_all(&mut *conn)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name)| (name_key(&name), id))
        .collect())
}

/// Inserts the backup's accounts, returning their ids by name.
async fn restore_accounts(
    conn: &mut PgConnection,
    user: UserId,
    backup: &Backup,
) -> Result<IdsByName> {
    let names: Vec<&str> = backup.accounts.iter().map(|a| a.name.trim()).collect();
    let tracked: Vec<bool> = backup.accounts.iter().map(|a| a.tracked).collect();
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "INSERT INTO accounts (user_id, name, tracked)
         SELECT $1, n.name, n.tracked FROM unnest($2::text[], $3::bool[]) AS n(name, tracked)
         RETURNING id, name",
    )
    .bind(user)
    .bind(&names)
    .bind(&tracked)
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name)| (name_key(&name), id))
        .collect())
}

/// Inserts the backup's repeats in file order, returning their database ids
/// by file-local id.
async fn restore_repeats(
    conn: &mut PgConnection,
    user: UserId,
    backup: &Backup,
    categories: &IdsByName,
    accounts: &IdsByName,
) -> Result<HashMap<u64, i64>> {
    let mut ids = HashMap::with_capacity(backup.repeats.len());
    for repeat in &backup.repeats {
        let every = i32::try_from(repeat.every)
            .map_err(|_| ValidationError::from(ScheduleError::BadPeriod))?;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO repeats
                 (user_id, memo, amount_cents, category_id, from_account_id, to_account_id,
                  start_date, every, unit, until, generated_through)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) RETURNING id",
        )
        .bind(user)
        .bind(repeat.memo.trim())
        .bind(repeat.amount.cents())
        .bind(lookup(categories, category_or_other(&repeat.category))?)
        .bind(lookup(accounts, &repeat.from)?)
        .bind(lookup(accounts, &repeat.to)?)
        .bind(repeat.start_date)
        .bind(every)
        .bind(repeat.unit.key())
        .bind(repeat.until)
        .bind(repeat.generated_through)
        .fetch_one(&mut *conn)
        .await?;
        ids.insert(repeat.id, id);
    }
    Ok(ids)
}

/// Rows per multi-row insert when restoring transactions.
const RESTORE_CHUNK: usize = 5_000;

/// Inserts the backup's transactions in file order, in chunks of
/// [`RESTORE_CHUNK`] rows per statement.
async fn restore_transactions(
    conn: &mut PgConnection,
    user: UserId,
    backup: &Backup,
    categories: &IdsByName,
    accounts: &IdsByName,
    repeats: &HashMap<u64, i64>,
) -> Result<()> {
    for chunk in backup.transactions.chunks(RESTORE_CHUNK) {
        let mut dates = Vec::with_capacity(chunk.len());
        let mut memos = Vec::with_capacity(chunk.len());
        let mut amounts = Vec::with_capacity(chunk.len());
        let mut category_ids = Vec::with_capacity(chunk.len());
        let mut from_ids = Vec::with_capacity(chunk.len());
        let mut to_ids = Vec::with_capacity(chunk.len());
        let mut repeat_ids = Vec::with_capacity(chunk.len());
        let mut edited = Vec::with_capacity(chunk.len());
        let mut from_cleared = Vec::with_capacity(chunk.len());
        let mut to_cleared = Vec::with_capacity(chunk.len());
        for txn in chunk {
            dates.push(txn.date);
            memos.push(txn.memo.trim());
            amounts.push(txn.amount.cents());
            category_ids.push(lookup(categories, category_or_other(&txn.category))?);
            from_ids.push(lookup(accounts, &txn.from)?);
            to_ids.push(lookup(accounts, &txn.to)?);
            repeat_ids.push(txn.repeat.and_then(|id| repeats.get(&id).copied()));
            edited.push(txn.repeat_edited);
            from_cleared.push(txn.from_cleared);
            to_cleared.push(txn.to_cleared);
        }
        sqlx::query(
            "INSERT INTO transactions
                 (user_id, date, memo, amount_cents, category_id, from_account_id, to_account_id,
                  repeat_id, repeat_edited, from_cleared, to_cleared)
             SELECT $1, t.date, t.memo, t.amount_cents, t.category_id, t.from_account_id,
                    t.to_account_id, t.repeat_id, t.repeat_edited, t.from_cleared, t.to_cleared
             FROM unnest($2::date[], $3::text[], $4::int8[], $5::int8[],
                                        $6::int8[], $7::int8[], $8::int8[], $9::bool[],
                                        $10::bool[], $11::bool[])
                 WITH ORDINALITY AS t(date, memo, amount_cents, category_id, from_account_id,
                                      to_account_id, repeat_id, repeat_edited, from_cleared,
                                      to_cleared, n)
             ORDER BY t.n",
        )
        .bind(user)
        .bind(&dates)
        .bind(&memos)
        .bind(&amounts)
        .bind(&category_ids)
        .bind(&from_ids)
        .bind(&to_ids)
        .bind(&repeat_ids)
        .bind(&edited)
        .bind(&from_cleared)
        .bind(&to_cleared)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Inserts the backup's reconciliations, keeping when each was made.
async fn restore_reconciliations(
    conn: &mut PgConnection,
    user: UserId,
    backup: &Backup,
    accounts: &IdsByName,
) -> Result<()> {
    let rows = &backup.reconciliations;
    let account_ids = rows
        .iter()
        .map(|r| lookup(accounts, &r.account))
        .collect::<Result<Vec<_>>>()?;
    let dates: Vec<NaiveDate> = rows.iter().map(|r| r.statement_date).collect();
    let balances: Vec<i64> = rows.iter().map(|r| r.balance.cents()).collect();
    let created: Vec<DateTime<Utc>> = rows.iter().map(|r| r.created_at).collect();
    sqlx::query(
        "INSERT INTO reconciliations (user_id, account_id, statement_date, balance_cents,
                                      created_at)
         SELECT $1, r.account_id, r.statement_date, r.balance_cents, r.created_at
         FROM unnest($2::int8[], $3::date[], $4::int8[], $5::timestamptz[])
             WITH ORDINALITY AS r(account_id, statement_date, balance_cents, created_at, n)
         ORDER BY r.n",
    )
    .bind(user)
    .bind(&account_ids)
    .bind(&dates)
    .bind(&balances)
    .bind(&created)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Moves account `from`'s transactions and repeats to `into` and deletes
/// `from`, inside the caller's database transaction. Transactions and
/// repeats between the two are deleted.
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
