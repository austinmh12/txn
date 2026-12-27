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
    BudgetRow, ReconciliationRow, RepeatRow, TransactionRow, budget_select, repeat_select,
    transaction_select,
};
use super::{Result, StoreError, duplicate_or};
use crate::accounts::{AccountMerge, AccountsRenamed};
use crate::api::{
    AccountUpdate, BudgetChange, DataReset, LowBalanceChange, ReconcileRequest, RestoreSummary,
    SettingsResponse, Versions,
};
use crate::backup::{
    Backup, BackupAccount, BackupBudget, BackupCategory, BackupReconciliation, BackupRepeat,
    BackupTransaction, category_or_other,
};
use crate::budgets::BudgetError;
use crate::bulk::{BulkEdit, BulkScope};
use crate::import::ImportBatch;
use crate::import_profiles::{ImportProfile, ImportProfileDraft, ProfileSaved};
use crate::messages;
use crate::model::{
    Account, AccountId, Budget, BudgetId, Category, CategoryId, ImportProfileId, LowBalanceLimit,
    OTHER_CATEGORY, Reconciliation, Repeat, RepeatDraft, RepeatId, START_CATEGORY, Transaction,
    TransactionDraft, TransactionId, UserId, ValidationError, names_match, require_name,
};
use crate::money::Money;
use crate::schedule::{MAX_OCCURRENCES, ScheduleError, horizon};
use crate::settings::{TRACK_NEW_ACCOUNTS_KEY, UserSettings};
use crate::snapshot::Snapshot;
use crate::suggest::{AcceptSuggestion, SuggestionKey};
use crate::summary::Month;
use crate::undo::{UNDO_POINTS_KEPT, UndoId, UndoKind, UndoPoint, UndoSummary};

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

    /// The connection pool (for the store's other modules).
    pub(super) fn pool(&self) -> &PgPool {
        &self.pool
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

    /// The user's settings (as [`settings`](Self::settings)) with the
    /// settings version they were read at, in one query: the body of
    /// `GET /api/settings`.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn settings_with_version(&self) -> Result<SettingsResponse> {
        let (version, saved): (i64, Option<Json<serde_json::Value>>) = sqlx::query_as(
            "SELECT u.settings_version, s.settings
             FROM users u LEFT JOIN user_settings s ON s.user_id = u.id
             WHERE u.id = $1",
        )
        .bind(self.user)
        .fetch_one(&self.pool)
        .await?;
        Ok(SettingsResponse {
            settings: settings_or_default(saved),
            settings_version: version_of(version),
        })
    }

    /// Saves the user's settings, replacing any saved before, and adds one
    /// to their settings version in the same statement. The pie size is
    /// clamped into range first.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn save_settings(&self, settings: &UserSettings) -> Result<()> {
        write_settings(&self.pool, self.user, settings).await
    }

    // ---- reset ------------------------------------------------------------

    /// Deletes every transaction, repeat, account and user category of
    /// this user in one database transaction, and their dismissed repeat
    /// suggestions. Their built-in "Other" and "Start"
    /// categories are kept; other users are untouched. Their undo points go
    /// too (they no longer apply).
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure; nothing is deleted then.
    pub async fn reset_all(&self) -> Result<DataReset> {
        let mut tx = self.begin_write().await?;
        let reset = delete_all(&mut tx, self.user).await?;
        sqlx::query("DELETE FROM repeat_suggestion_dismissals WHERE user_id = $1")
            .bind(self.user)
            .execute(&mut *tx)
            .await?;
        delete_undo_points(&mut tx, self.user).await?;
        bump_version(&mut tx, self.user).await?;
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
        let backup = read_backup(&mut tx, self.user).await?;
        tx.commit().await?;
        Ok(backup)
    }

    /// Replaces all this user's data and settings with `backup`, in one
    /// database transaction: deletes everything [`reset_all`](Self::reset_all)
    /// deletes (undo points included), saves the settings, then the
    /// categories (names matching the built-in "Other" and "Start", ignoring
    /// case, are the user's own built-ins), accounts, repeats, transactions
    /// and reconciliations, and replaces the import profiles. Repeats are not topped up here
    /// (`generated_through` is restored; the next snapshot load tops them
    /// up). Other users are untouched. Both the data and the settings
    /// version move.
    ///
    /// # Errors
    ///
    /// [`StoreError::Validation`] with [`ValidationError::Backup`] if the
    /// backup breaks a rule, or [`StoreError::Database`]; nothing changes
    /// then.
    pub async fn restore(&self, backup: &Backup) -> Result<RestoreSummary> {
        backup.validate().map_err(ValidationError::from)?;
        let mut tx = self.begin_write().await?;
        let deleted = restore_data(&mut tx, self.user, backup).await?;
        write_settings(&mut *tx, self.user, &backup.settings).await?;
        restore_import_profiles(&mut tx, self.user, backup).await?;
        delete_undo_points(&mut tx, self.user).await?;
        bump_version(&mut tx, self.user).await?;
        tx.commit().await?;
        Ok(RestoreSummary {
            deleted,
            restored: backup.counts(),
        })
    }

    // ---- undo -------------------------------------------------------------

    /// How many changes have been made to this user's data: every write
    /// method except settings and [`extend_repeats`](Self::extend_repeats)
    /// adds one.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn data_version(&self) -> Result<u64> {
        read_data_version(&self.pool, self.user).await
    }

    /// The user's change counters, read from their `users` row in one
    /// query: what apps poll (`GET /api/version`). `data` is
    /// [`data_version`](Self::data_version); `settings` moves with every
    /// [`save_settings`](Self::save_settings) and [`restore`](Self::restore).
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn versions(&self) -> Result<Versions> {
        let (data, settings): (i64, i64) =
            sqlx::query_as("SELECT data_version, settings_version FROM users WHERE id = $1")
                .bind(self.user)
                .fetch_one(&self.pool)
                .await?;
        Ok(Versions {
            data: version_of(data),
            settings: version_of(settings),
        })
    }

    /// The user's restore points, newest first (at most
    /// [`UNDO_POINTS_KEPT`]).
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn undo_points(&self) -> Result<Vec<UndoPoint>> {
        let rows: Vec<UndoRow> = sqlx::query_as(
            "SELECT p.id, p.kind, p.label, p.created_at, u.data_version - p.data_version
             FROM undo_points p JOIN users u ON u.id = p.user_id
             WHERE p.user_id = $1 ORDER BY p.id DESC",
        )
        .bind(self.user)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(undo_point).collect())
    }

    /// Undoes restore point `id` in one database transaction: puts the
    /// user's data back as it was before that change (undoing every change
    /// made since too), keeping their current settings, then deletes that
    /// point and every newer one. Older points stay.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`] for a missing point (or another user's), or
    /// [`StoreError::Database`]; nothing changes then.
    pub async fn undo(&self, id: UndoId) -> Result<UndoSummary> {
        let mut tx = self.begin_write().await?;
        let row: Option<UndoBackupRow> = sqlx::query_as(
            "SELECT p.kind, p.label, p.created_at, u.data_version - p.data_version, p.backup
             FROM undo_points p JOIN users u ON u.id = p.user_id
             WHERE p.id = $1 AND p.user_id = $2",
        )
        .bind(id)
        .bind(self.user)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((kind, label, created_at, since, Json(backup))) = row else {
            return Err(StoreError::NotFound {
                kind: "undo point",
                id: id.0,
            });
        };
        backup.validate().map_err(ValidationError::from)?;
        restore_data(&mut tx, self.user, &backup).await?;
        sqlx::query("DELETE FROM undo_points WHERE user_id = $1 AND id >= $2")
            .bind(self.user)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        bump_version(&mut tx, self.user).await?;
        tx.commit().await?;
        Ok(UndoSummary {
            point: undo_point((id, kind, label, created_at, since)),
            restored: backup.counts(),
        })
    }

    /// Starts a write: a database transaction holding the lock on the
    /// user's row. Every write takes it first, so one user's writes run one
    /// at a time (no deadlock between the version bump and row locks), and
    /// a restore point read inside it sees no half-finished change.
    pub(super) async fn begin_write(&self) -> Result<sqlx::Transaction<'static, sqlx::Postgres>> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT 1 FROM users WHERE id = $1 FOR UPDATE")
            .bind(self.user)
            .execute(&mut *tx)
            .await?;
        Ok(tx)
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
        let mut tx = self.begin_write().await?;
        let category = sqlx::query_as(
            "INSERT INTO categories (user_id, name) VALUES ($1, $2)
             RETURNING id, name, is_protected",
        )
        .bind(self.user)
        .bind(name)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| duplicate_or(e, "category", name))?;
        bump_version(&mut tx, self.user).await?;
        tx.commit().await?;
        Ok(category)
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
        let mut tx = self.begin_write().await?;
        let category = sqlx::query_as(
            "UPDATE categories SET name = $3 WHERE id = $1 AND user_id = $2
             RETURNING id, name, is_protected",
        )
        .bind(id)
        .bind(self.user)
        .bind(name)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| duplicate_or(e, "category", name))?;
        bump_version(&mut tx, self.user).await?;
        tx.commit().await?;
        Ok(category)
    }

    /// Deletes a category, moving its transactions and repeats to "Other",
    /// in one database transaction that also takes a restore point.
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
        let mut tx = self.begin_write().await?;
        let before = read_backup(&mut tx, self.user).await?;
        let name: String =
            sqlx::query_scalar("SELECT name FROM categories WHERE id = $1 AND user_id = $2")
                .bind(id)
                .bind(self.user)
                .fetch_one(&mut *tx)
                .await?;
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
        let label = messages::undo_label_delete_category(&name);
        record_undo(
            &mut tx,
            self.user,
            UndoKind::DeleteCategory,
            &label,
            &before,
        )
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

    // ---- budgets ----------------------------------------------------------

    /// Every budget entry, by category name ignoring case, then oldest
    /// month first.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn budgets(&self) -> Result<Vec<Budget>> {
        let rows: Vec<BudgetRow> = sqlx::query_as(concat!(
            budget_select!(),
            " WHERE b.user_id = $1 ORDER BY lower(c.name), c.id, b.start_month"
        ))
        .bind(self.user)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(Budget::from).collect())
    }

    /// Changes one entry of the category's monthly budget
    /// (`PUT /categories/{id}/budget`). `from_month` may be any day of the
    /// month; the entry starts on its 1st. `Some(amount)` saves the entry for
    /// that month (replacing one already there; 0 means no budget from that
    /// month on) and returns it; `None` deletes the entry for exactly that
    /// month and returns `None`. Bumps the data version; takes no restore
    /// point.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`] for a missing category (or another user's),
    /// or when removing an entry that doesn't exist;
    /// [`StoreError::Validation`] with [`BudgetError::StartCategory`] for
    /// "Start" or [`BudgetError::Negative`] for an amount below zero.
    pub async fn set_budget(
        &self,
        category: CategoryId,
        change: &BudgetChange,
    ) -> Result<Option<Budget>> {
        if change.amount.is_some_and(Money::is_negative) {
            return Err(ValidationError::Budget(BudgetError::Negative).into());
        }
        let month = Month::containing(change.from_month).first_day();
        let mut tx = self.begin_write().await?;
        let found: Option<Category> = sqlx::query_as(
            "SELECT id, name, is_protected FROM categories WHERE id = $1 AND user_id = $2",
        )
        .bind(category)
        .bind(self.user)
        .fetch_optional(&mut *tx)
        .await?;
        let found = found.ok_or(StoreError::NotFound {
            kind: "category",
            id: category.0,
        })?;
        if found.is_start() {
            return Err(ValidationError::Budget(BudgetError::StartCategory).into());
        }
        let saved = if let Some(amount) = change.amount {
            let (id, cents): (i64, i64) = sqlx::query_as(
                "INSERT INTO budgets (user_id, category_id, start_month, amount_cents)
                 VALUES ($1, $2, $3, $4)
                 ON CONFLICT (user_id, category_id, start_month)
                     DO UPDATE SET amount_cents = EXCLUDED.amount_cents
                 RETURNING id, amount_cents",
            )
            .bind(self.user)
            .bind(category)
            .bind(month)
            .bind(amount.cents())
            .fetch_one(&mut *tx)
            .await?;
            Some(Budget {
                id: BudgetId(id),
                category: found,
                start_month: month,
                amount: Money::from_cents(cents),
            })
        } else {
            let deleted = sqlx::query(
                "DELETE FROM budgets WHERE user_id = $1 AND category_id = $2 AND start_month = $3",
            )
            .bind(self.user)
            .bind(category)
            .bind(month)
            .execute(&mut *tx)
            .await?
            .rows_affected();
            if deleted == 0 {
                return Err(StoreError::NotFound {
                    kind: "budget",
                    id: category.0,
                });
            }
            None
        };
        bump_version(&mut tx, self.user).await?;
        tx.commit().await?;
        Ok(saved)
    }

    // ---- import profiles --------------------------------------------------

    /// Every import profile, by name ignoring case.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn import_profiles(&self) -> Result<Vec<ImportProfile>> {
        read_import_profiles(&self.pool, self.user).await
    }

    /// Saves an import profile (`PUT /import-profiles`). A profile with the
    /// same name ignoring case is replaced (its id kept, the name's case
    /// updated); `replaced` says so. Bumps the data version so other apps
    /// pick it up; takes no restore point.
    ///
    /// # Errors
    ///
    /// [`StoreError::Validation`] with [`ValidationError::ImportProfile`]
    /// when the draft can't be saved, or [`StoreError::Database`].
    pub async fn save_import_profile(&self, draft: &ImportProfileDraft) -> Result<ProfileSaved> {
        draft.validate().map_err(ValidationError::from)?;
        let draft = ImportProfileDraft::new(
            &draft.name,
            draft.options,
            draft.columns,
            &draft.default_account,
        );
        let mut tx = self.begin_write().await?;
        let (id, replaced): (ImportProfileId, bool) = sqlx::query_as(
            "INSERT INTO import_profiles (user_id, name, options, columns, default_account)
             VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (user_id, (lower(name))) DO UPDATE SET
                 name = EXCLUDED.name, options = EXCLUDED.options,
                 columns = EXCLUDED.columns, default_account = EXCLUDED.default_account
             RETURNING id, (xmax <> 0)",
        )
        .bind(self.user)
        .bind(&draft.name)
        .bind(Json(draft.options))
        .bind(Json(draft.columns))
        .bind(&draft.default_account)
        .fetch_one(&mut *tx)
        .await?;
        bump_version(&mut tx, self.user).await?;
        tx.commit().await?;
        Ok(ProfileSaved {
            profile: ImportProfile {
                id,
                name: draft.name,
                options: draft.options,
                columns: draft.columns,
                default_account: draft.default_account,
            },
            replaced,
        })
    }

    /// Deletes an import profile and returns it. Bumps the data version;
    /// takes no restore point.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`] (kind "import profile") for a missing
    /// profile or another user's, or [`StoreError::Database`].
    pub async fn delete_import_profile(&self, id: ImportProfileId) -> Result<ImportProfile> {
        let mut tx = self.begin_write().await?;
        let row: Option<ProfileRow> = sqlx::query_as(
            "DELETE FROM import_profiles WHERE id = $1 AND user_id = $2
             RETURNING id, name, options, columns, default_account",
        )
        .bind(id)
        .bind(self.user)
        .fetch_optional(&mut *tx)
        .await?;
        let profile = row.map(import_profile).ok_or(StoreError::NotFound {
            kind: "import profile",
            id: id.0,
        })?;
        bump_version(&mut tx, self.user).await?;
        tx.commit().await?;
        Ok(profile)
    }

    // ---- low-balance limits -----------------------------------------------

    /// Every low-balance limit, by account name ignoring case.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn low_balance_limits(&self) -> Result<Vec<LowBalanceLimit>> {
        let rows: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT l.account_id, l.limit_cents
             FROM low_balance_limits l JOIN accounts a ON a.id = l.account_id
             WHERE l.user_id = $1 ORDER BY lower(a.name), a.id",
        )
        .bind(self.user)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(account, cents)| LowBalanceLimit {
                account: AccountId(account),
                limit: Money::from_cents(cents),
            })
            .collect())
    }

    /// Sets (`Some`, replacing any) or removes (`None`; fine when there is
    /// none) the account's low-balance limit
    /// (`PUT /accounts/{id}/low-balance`). Untracked accounts may have one;
    /// they just never warn. Bumps the data version; takes no restore point.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`] for a missing account (or another user's).
    pub async fn set_low_balance_limit(
        &self,
        account: AccountId,
        change: &LowBalanceChange,
    ) -> Result<Option<LowBalanceLimit>> {
        let mut tx = self.begin_write().await?;
        let found: Option<i64> =
            sqlx::query_scalar("SELECT id FROM accounts WHERE id = $1 AND user_id = $2")
                .bind(account)
                .bind(self.user)
                .fetch_optional(&mut *tx)
                .await?;
        if found.is_none() {
            return Err(StoreError::NotFound {
                kind: "account",
                id: account.0,
            });
        }
        if let Some(limit) = change.limit {
            sqlx::query(
                "INSERT INTO low_balance_limits (user_id, account_id, limit_cents)
                 VALUES ($1, $2, $3)
                 ON CONFLICT (user_id, account_id)
                     DO UPDATE SET limit_cents = EXCLUDED.limit_cents",
            )
            .bind(self.user)
            .bind(account)
            .bind(limit.cents())
            .execute(&mut *tx)
            .await?;
        } else {
            sqlx::query("DELETE FROM low_balance_limits WHERE user_id = $1 AND account_id = $2")
                .bind(self.user)
                .bind(account)
                .execute(&mut *tx)
                .await?;
        }
        bump_version(&mut tx, self.user).await?;
        tx.commit().await?;
        Ok(change.limit.map(|limit| LowBalanceLimit { account, limit }))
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
        let mut tx = self.begin_write().await?;
        let account: Option<Account> = sqlx::query_as(
            "UPDATE accounts SET name = COALESCE($3, name), tracked = COALESCE($4, tracked)
             WHERE id = $1 AND user_id = $2 RETURNING id, name, tracked",
        )
        .bind(id)
        .bind(self.user)
        .bind(name)
        .bind(update.tracked)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| duplicate_or(e, "account", name.unwrap_or_default()))?;
        let account = account.ok_or(StoreError::NotFound {
            kind: "account",
            id: id.0,
        })?;
        bump_version(&mut tx, self.user).await?;
        tx.commit().await?;
        Ok(account)
    }

    /// Marks every account in `ids` tracked or untracked. Returns how many
    /// accounts changed. Ids of other users' accounts are ignored.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn set_accounts_tracked(&self, ids: &[AccountId], tracked: bool) -> Result<u64> {
        let ids: Vec<i64> = ids.iter().map(|id| id.0).collect();
        let mut tx = self.begin_write().await?;
        let changed = sqlx::query(
            "UPDATE accounts SET tracked = $3
             WHERE id = ANY($1) AND user_id = $2 AND tracked <> $3",
        )
        .bind(&ids)
        .bind(self.user)
        .bind(tracked)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        bump_version(&mut tx, self.user).await?;
        tx.commit().await?;
        Ok(changed)
    }

    /// Merges account `from` into `into` in one database transaction:
    /// transactions and repeats move to `into`, transactions and repeats
    /// between the two are deleted (they would go from `into` to itself), and
    /// `from` is deleted. Takes a restore point.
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
        let old = self.account(from).await?;
        let account = self.account(into).await?;
        let mut tx = self.begin_write().await?;
        let before = read_backup(&mut tx, self.user).await?;
        let (moved, deleted) = merge_into(&mut tx, self.user, from, into).await?;
        let label = messages::undo_label_merge(&old.name, &account.name);
        record_undo(&mut tx, self.user, UndoKind::MergeAccounts, &label, &before).await?;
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
    /// merged into it as by [`UserStore::merge_accounts`]. Takes a restore
    /// point.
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
        let mut tx = self.begin_write().await?;
        let before = read_backup(&mut tx, self.user).await?;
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
        let label = messages::undo_label_rename_accounts(ids.len(), name);
        record_undo(
            &mut tx,
            self.user,
            UndoKind::RenameAccounts,
            &label,
            &before,
        )
        .await?;
        tx.commit().await?;
        Ok(AccountsRenamed {
            account,
            merged,
            moved,
            deleted,
        })
    }

    /// Loads categories, accounts, transactions, repeats,
    /// reconciliations, budgets, import profiles and low-balance limits in one go. It does not
    /// top up repeats;
    /// call [`UserStore::extend_repeats`] first. The data version is read
    /// first, so a change saved while loading moves the version past it
    /// and the next poll reloads again.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn snapshot(&self) -> Result<Snapshot> {
        let data_version = read_data_version(&self.pool, self.user).await?;
        let (
            categories,
            accounts,
            transactions,
            repeats,
            reconciliations,
            budgets,
            import_profiles,
            limits,
            dismissed_suggestions,
            category_groups,
            group_budgets,
        ) = tokio::try_join!(
            self.categories(),
            self.accounts(),
            self.transactions(),
            self.repeats(),
            self.reconciliations(),
            self.budgets(),
            self.import_profiles(),
            self.low_balance_limits(),
            self.dismissed_suggestions(),
            self.category_groups(),
            self.group_budgets()
        )?;
        Ok(Snapshot {
            categories,
            accounts,
            transactions,
            repeats,
            reconciliations,
            budgets,
            category_groups,
            group_budgets,
            import_profiles,
            low_balance_limits: limits,
            dismissed_suggestions,
            data_version,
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
        let mut tx = self.begin_write().await?;
        let deleted = sqlx::query("DELETE FROM transactions WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(self.user)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        if deleted == 0 {
            return Err(StoreError::NotFound {
                kind: "transaction",
                id: id.0,
            });
        }
        bump_version(&mut tx, self.user).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Saves every transaction of an import in one database transaction:
    /// either all are saved or none. New names in
    /// [`ImportBatch::untracked_accounts`] are created untracked; other new
    /// account and category names are created as usual. Every side on
    /// [`ImportBatch::cleared_account`] (ignoring case) is saved cleared.
    /// Saved transactions in [`ImportBatch::replaces`] (kept transfers) are
    /// deleted first. A non-empty import takes a restore point, labelled with
    /// [`ImportBatch::file_name`] when given.
    ///
    /// # Errors
    ///
    /// [`StoreError::Validation`] if any draft breaks a rule (nothing is
    /// saved), [`StoreError::NotFound`] if a transaction to replace is gone
    /// or another user's (nothing is saved), or [`StoreError::Database`].
    pub async fn import_transactions(&self, batch: &ImportBatch) -> Result<usize> {
        for draft in &batch.transactions {
            draft.validate()?;
        }
        let mut tx = self.begin_write().await?;
        let before = if batch.transactions.is_empty() && batch.replaces.is_empty() {
            None
        } else {
            Some(read_backup(&mut tx, self.user).await?)
        };
        for &id in &batch.replaces {
            let deleted = sqlx::query("DELETE FROM transactions WHERE id = $1 AND user_id = $2")
                .bind(id)
                .bind(self.user)
                .execute(&mut *tx)
                .await?
                .rows_affected();
            if deleted == 0 {
                return Err(StoreError::NotFound {
                    kind: "transaction",
                    id: id.0,
                });
            }
        }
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
        match before {
            Some(before) => {
                let label = messages::undo_label_import(
                    batch.transactions.len(),
                    batch.file_name.as_deref(),
                );
                record_undo(&mut tx, self.user, UndoKind::Import, &label, &before).await?;
            }
            None => {
                bump_version(&mut tx, self.user).await?;
            }
        }
        tx.commit().await?;
        Ok(batch.transactions.len())
    }

    /// Copies `bulk`'s set fields onto the transactions it lists, all in one
    /// database transaction. Returns how many changed. Ids of other users'
    /// transactions are ignored. A side whose account changes becomes
    /// uncleared; other cleared marks stay. When it lists any, it takes a
    /// restore point (Rename descriptions when it sets the description).
    ///
    /// # Errors
    ///
    /// [`StoreError::Validation`] if a copied account would leave a
    /// transaction with the same From and To, or [`StoreError::Database`].
    pub async fn bulk_edit(&self, bulk: &BulkEdit) -> Result<u64> {
        let mut tx = self.begin_write().await?;
        if bulk.ids.is_empty() {
            bump_version(&mut tx, self.user).await?;
            tx.commit().await?;
            return Ok(0);
        }
        let before = read_backup(&mut tx, self.user).await?;
        let changed = write_bulk_edit(&mut tx, self.user, bulk, None).await?;
        let count = usize::try_from(changed).unwrap_or(usize::MAX);
        let (kind, label) = match bulk.memo.as_deref() {
            Some(memo) => (
                UndoKind::RenameDescriptions,
                messages::undo_label_rename_descriptions(count, memo),
            ),
            None => (
                UndoKind::EditMatching,
                messages::undo_label_bulk_edit(count),
            ),
        };
        record_undo(&mut tx, self.user, kind, &label, &before).await?;
        tx.commit().await?;
        Ok(changed)
    }

    /// Replaces a transaction's fields and copies `bulk`'s fields onto the
    /// transactions it lists, all in one database transaction: if anything
    /// fails, nothing changes. With [`BulkScope::All`] the amount is never
    /// copied; with [`BulkScope::ThisAndLater`] only listed transactions
    /// dated on or after `draft.date` (the edited transaction's date as
    /// saved) change, amount included. When `bulk` lists any, it takes a
    /// restore point.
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
        scope: BulkScope,
    ) -> Result<(Transaction, u64)> {
        draft.validate()?;
        let mut tx = self.begin_write().await?;
        if bulk.ids.is_empty() {
            let saved = write_transaction(&mut tx, self.user, Some(id), draft).await?;
            bump_version(&mut tx, self.user).await?;
            tx.commit().await?;
            return Ok((self.transaction(saved).await?, 0));
        }
        let memo: Option<String> =
            sqlx::query_scalar("SELECT memo FROM transactions WHERE id = $1 AND user_id = $2")
                .bind(id)
                .bind(self.user)
                .fetch_optional(&mut *tx)
                .await?;
        let Some(memo) = memo else {
            return Err(StoreError::NotFound {
                kind: "transaction",
                id: id.0,
            });
        };
        let before = read_backup(&mut tx, self.user).await?;
        let saved = write_transaction(&mut tx, self.user, Some(id), draft).await?;
        let scoped;
        let (bulk, since) = match scope {
            BulkScope::All if bulk.amount.is_some() => {
                scoped = BulkEdit {
                    amount: None,
                    ..bulk.clone()
                };
                (&scoped, None)
            }
            BulkScope::All => (bulk, None),
            BulkScope::ThisAndLater => (bulk, Some(draft.date)),
        };
        let matching = write_bulk_edit(&mut tx, self.user, bulk, since).await?;
        let count = usize::try_from(matching)
            .unwrap_or(usize::MAX)
            .saturating_add(1);
        let label = messages::undo_label_edit_matching(count, &memo);
        record_undo(&mut tx, self.user, UndoKind::EditMatching, &label, &before).await?;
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
        let mut tx = self.begin_write().await?;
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
        bump_version(&mut tx, self.user).await?;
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
        let mut tx = self.begin_write().await?;
        let id = write_repeat(&mut tx, self.user, None, draft, through).await?;
        let created = insert_occurrences(&mut tx, self.user, id, &dates).await?;
        bump_version(&mut tx, self.user).await?;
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
    /// occurrence. Past occurrences stay as they are. Takes a restore point.
    /// Returns the repeat and how many transactions were saved.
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
        let mut tx = self.begin_write().await?;
        let before = read_backup(&mut tx, self.user).await?;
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
        let label = messages::undo_label_edit_repeat(&draft.transaction.memo);
        record_undo(&mut tx, self.user, UndoKind::EditRepeat, &label, &before).await?;
        tx.commit().await?;
        Ok((self.repeat(id).await?, created))
    }

    /// Deletes a repeat and its occurrences after `today` that weren't
    /// edited on their own, in one database transaction. Past and edited
    /// occurrences stay as ordinary transactions. Takes a restore point.
    /// Returns how many transactions were deleted.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`] for a missing repeat (or another user's).
    pub async fn delete_repeat(&self, id: RepeatId, today: NaiveDate) -> Result<usize> {
        let mut tx = self.begin_write().await?;
        let memo: Option<String> = sqlx::query_scalar(
            "SELECT memo FROM repeats WHERE id = $1 AND user_id = $2 FOR UPDATE",
        )
        .bind(id)
        .bind(self.user)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(memo) = memo else {
            return Err(StoreError::NotFound {
                kind: "repeat",
                id: id.0,
            });
        };
        let before = read_backup(&mut tx, self.user).await?;
        let removed = delete_upcoming(&mut tx, self.user, id, today).await?;
        // The foreign key sets the remaining occurrences' `repeat_id` to NULL.
        sqlx::query("DELETE FROM repeats WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(self.user)
            .execute(&mut *tx)
            .await?;
        let label = messages::undo_label_delete_repeat(&memo);
        record_undo(&mut tx, self.user, UndoKind::DeleteRepeat, &label, &before).await?;
        tx.commit().await?;
        Ok(removed)
    }

    // ---- repeat suggestions -----------------------------------------------

    /// The repeat suggestions the user dismissed, by description then amount.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn dismissed_suggestions(&self) -> Result<Vec<SuggestionKey>> {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT memo_key, amount_cents FROM repeat_suggestion_dismissals
             WHERE user_id = $1 ORDER BY memo_key, amount_cents",
        )
        .bind(self.user)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(memo, cents)| SuggestionKey {
                memo,
                amount: Money::from_cents(cents),
            })
            .collect())
    }

    /// Remembers that `key`'s description and amount is not a repeat, so it
    /// is not suggested again (fine when it already was dismissed). The
    /// description is keyed trimmed and in lower case. Bumps the data
    /// version; takes no restore point.
    ///
    /// # Errors
    ///
    /// [`StoreError::Validation`] for a blank description.
    pub async fn dismiss_suggestion(&self, key: &SuggestionKey) -> Result<SuggestionKey> {
        let memo = require_name(&key.memo, "Description")?;
        let key = SuggestionKey::new(memo, key.amount);
        let mut tx = self.begin_write().await?;
        sqlx::query(
            "INSERT INTO repeat_suggestion_dismissals (user_id, memo_key, amount_cents)
             VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
        )
        .bind(self.user)
        .bind(&key.memo)
        .bind(key.amount.cents())
        .execute(&mut *tx)
        .await?;
        bump_version(&mut tx, self.user).await?;
        tx.commit().await?;
        Ok(key)
    }

    /// Turns a suggestion into a repeat, in one database transaction: saves
    /// the repeat, attaches `accept.transactions` to it as its past
    /// occurrences (left as they are; any dated after `today` are marked
    /// edited so editing the repeat keeps them), then saves its occurrences
    /// after the latest attached one through the earlier of its end and
    /// [`horizon`]`(today)`. Returns the repeat, how many transactions were
    /// attached and how many were saved.
    ///
    /// # Errors
    ///
    /// As [`UserStore::create_repeat`]; [`StoreError::Validation`] with
    /// [`ValidationError::Blank`] when no transactions are given;
    /// [`StoreError::NotFound`] for a transaction that is missing, another
    /// user's or already part of a repeat. Nothing is saved then.
    pub async fn accept_suggestion(
        &self,
        accept: &AcceptSuggestion,
        today: NaiveDate,
    ) -> Result<(Repeat, usize, usize)> {
        let draft = &accept.repeat;
        draft.validate()?;
        let ids: Vec<i64> = accept.transactions.iter().map(|id| id.0).collect();
        if ids.is_empty() {
            return Err(ValidationError::Blank("A past transaction".to_owned()).into());
        }
        let mut tx = self.begin_write().await?;
        let found: Vec<(i64, NaiveDate)> = sqlx::query_as(
            "SELECT id, date FROM transactions
             WHERE user_id = $1 AND id = ANY($2) AND repeat_id IS NULL FOR UPDATE",
        )
        .bind(self.user)
        .bind(&ids)
        .fetch_all(&mut *tx)
        .await?;
        if let Some(missing) = ids
            .iter()
            .find(|id| !found.iter().any(|(found, _)| found == *id))
        {
            return Err(StoreError::NotFound {
                kind: "transaction",
                id: *missing,
            });
        }
        let latest = found
            .iter()
            .map(|(_, date)| *date)
            .max()
            .unwrap_or_else(|| draft.start());
        let through = horizon(today);
        let dates = draft
            .rule
            .dates_in(draft.start(), Some(latest.max(draft.start())), through)
            .map_err(ValidationError::from)?;
        let id = write_repeat(&mut tx, self.user, None, draft, through).await?;
        let attached = sqlx::query(
            "UPDATE transactions SET repeat_id = $3, repeat_edited = date > $4
             WHERE user_id = $1 AND id = ANY($2)",
        )
        .bind(self.user)
        .bind(&ids)
        .bind(id)
        .bind(today)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        let created = insert_occurrences(&mut tx, self.user, id, &dates).await?;
        bump_version(&mut tx, self.user).await?;
        tx.commit().await?;
        Ok((
            self.repeat(id).await?,
            usize::try_from(attached).unwrap_or(usize::MAX),
            created,
        ))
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
        let mut tx = self.begin_write().await?;
        let saved = write_transaction(&mut tx, self.user, id, draft).await?;
        bump_version(&mut tx, self.user).await?;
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

/// Adds one to the user's data version inside the caller's database
/// transaction, returning the new version. Every write except settings and
/// topping up repeats calls it once.
pub(super) async fn bump_version(conn: &mut PgConnection, user: UserId) -> Result<i64> {
    let version = sqlx::query_scalar(
        "UPDATE users SET data_version = data_version + 1 WHERE id = $1 RETURNING data_version",
    )
    .bind(user)
    .fetch_one(conn)
    .await?;
    Ok(version)
}

/// Bumps the version and saves `before` (the data read by [`read_backup`]
/// at the start of the same database transaction, before the change) as a
/// restore point of `kind` labelled `label`, then deletes the user's points
/// beyond the newest [`UNDO_POINTS_KEPT`]. If the caller's transaction
/// fails later, the point goes with it.
async fn record_undo(
    conn: &mut PgConnection,
    user: UserId,
    kind: UndoKind,
    label: &str,
    before: &Backup,
) -> Result<()> {
    let version = bump_version(&mut *conn, user).await?;
    sqlx::query(
        "INSERT INTO undo_points (user_id, kind, label, data_version, backup)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(user)
    .bind(kind.key())
    .bind(label)
    .bind(version)
    .bind(Json(before))
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "DELETE FROM undo_points WHERE user_id = $1 AND id NOT IN (
             SELECT id FROM undo_points WHERE user_id = $1 ORDER BY id DESC LIMIT $2
         )",
    )
    .bind(user)
    .bind(i64::try_from(UNDO_POINTS_KEPT).unwrap_or(i64::MAX))
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Deletes all the user's restore points (after Restore or Delete all
/// data, when they no longer apply).
async fn delete_undo_points(conn: &mut PgConnection, user: UserId) -> Result<()> {
    sqlx::query("DELETE FROM undo_points WHERE user_id = $1")
        .bind(user)
        .execute(conn)
        .await?;
    Ok(())
}

/// A restore point row: id, kind key, label, when, changes since.
type UndoRow = (UndoId, String, String, DateTime<Utc>, i64);

/// A restore point to undo: kind key, label, when, changes since, backup.
type UndoBackupRow = (String, String, DateTime<Utc>, i64, Json<Backup>);

fn undo_point((id, kind, label, created_at, since): UndoRow) -> UndoPoint {
    UndoPoint {
        id,
        kind: UndoKind::from_key(&kind),
        label,
        created_at,
        changes_since: u64::try_from(since).unwrap_or_default(),
    }
}

/// Everything of `user`'s as a [`Backup`] (see [`UserStore::backup`]),
/// read inside the caller's database transaction: a read-only one for a
/// backup file, or a write that is about to take a restore point.
pub(super) async fn read_backup(conn: &mut PgConnection, user: UserId) -> Result<Backup> {
    let settings = read_settings(&mut *conn, user).await?;
    let categories: Vec<Category> = sqlx::query_as(
        "SELECT id, name, is_protected FROM categories WHERE user_id = $1
         ORDER BY lower(name), id",
    )
    .bind(user)
    .fetch_all(&mut *conn)
    .await?;
    let accounts: Vec<(String, bool, Option<i64>)> = sqlx::query_as(
        "SELECT a.name, a.tracked, l.limit_cents
         FROM accounts a
         LEFT JOIN low_balance_limits l ON l.user_id = a.user_id AND l.account_id = a.id
         WHERE a.user_id = $1 ORDER BY lower(a.name), a.id",
    )
    .bind(user)
    .fetch_all(&mut *conn)
    .await?;
    let repeats: Vec<RepeatRow> = sqlx::query_as(concat!(
        repeat_select!(),
        " WHERE r.user_id = $1 ORDER BY r.id"
    ))
    .bind(user)
    .fetch_all(&mut *conn)
    .await?;
    let transactions: Vec<TransactionRow> = sqlx::query_as(concat!(
        transaction_select!(),
        " WHERE t.user_id = $1 ORDER BY t.date, t.id"
    ))
    .bind(user)
    .fetch_all(&mut *conn)
    .await?;
    let budgets: Vec<(String, NaiveDate, i64)> = sqlx::query_as(
        "SELECT c.name, b.start_month, b.amount_cents
         FROM budgets b JOIN categories c ON c.id = b.category_id
         WHERE b.user_id = $1 ORDER BY lower(c.name), c.id, b.start_month",
    )
    .bind(user)
    .fetch_all(&mut *conn)
    .await?;
    let reconciliations: Vec<(String, NaiveDate, i64, DateTime<Utc>)> = sqlx::query_as(
        "SELECT a.name, r.statement_date, r.balance_cents, r.created_at
         FROM reconciliations r JOIN accounts a ON a.id = r.account_id
         WHERE r.user_id = $1 ORDER BY r.statement_date, r.id",
    )
    .bind(user)
    .fetch_all(&mut *conn)
    .await?;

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
        .map(|(name, tracked, limit)| BackupAccount {
            name,
            tracked,
            low_balance_limit: limit.map(Money::from_cents),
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
    backup.budgets = budgets
        .into_iter()
        .map(|(category, start_month, amount)| BackupBudget {
            category,
            start_month,
            amount: Money::from_cents(amount),
        })
        .collect();
    super::groups::read_backup_groups(conn, user, &mut backup).await?;
    backup.import_profiles = read_profile_drafts(conn, user).await?;
    Ok(backup)
}

/// `user`'s import profiles as backup drafts.
async fn read_profile_drafts(
    conn: &mut PgConnection,
    user: UserId,
) -> Result<Vec<ImportProfileDraft>> {
    let profiles = read_import_profiles(&mut *conn, user).await?;
    Ok(profiles.iter().map(ImportProfile::draft).collect())
}

/// An `import_profiles` row: id, name, options, columns, default account.
type ProfileRow = (
    ImportProfileId,
    String,
    Json<serde_json::Value>,
    Json<serde_json::Value>,
    String,
);

/// A profile from its row; options and columns that can't be read fall back
/// to their defaults.
fn import_profile(
    (id, name, Json(options), Json(columns), default_account): ProfileRow,
) -> ImportProfile {
    ImportProfile {
        id,
        name,
        options: serde_json::from_value(options).unwrap_or_default(),
        columns: serde_json::from_value(columns).unwrap_or_default(),
        default_account,
    }
}

/// `user`'s import profiles, by name ignoring case.
async fn read_import_profiles<'e>(
    executor: impl PgExecutor<'e>,
    user: UserId,
) -> Result<Vec<ImportProfile>> {
    let rows: Vec<ProfileRow> = sqlx::query_as(
        "SELECT id, name, options, columns, default_account FROM import_profiles
         WHERE user_id = $1 ORDER BY lower(name), id",
    )
    .bind(user)
    .fetch_all(executor)
    .await?;
    Ok(rows.into_iter().map(import_profile).collect())
}

/// Replaces `user`'s import profiles with the (validated) backup's. Like
/// settings, profiles are restored by [`UserStore::restore`] only: undo and
/// Delete all data leave them alone.
async fn restore_import_profiles(
    conn: &mut PgConnection,
    user: UserId,
    backup: &Backup,
) -> Result<()> {
    sqlx::query("DELETE FROM import_profiles WHERE user_id = $1")
        .bind(user)
        .execute(&mut *conn)
        .await?;
    for profile in &backup.import_profiles {
        let profile = ImportProfileDraft::new(
            &profile.name,
            profile.options,
            profile.columns,
            &profile.default_account,
        );
        sqlx::query(
            "INSERT INTO import_profiles (user_id, name, options, columns, default_account)
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(user)
        .bind(&profile.name)
        .bind(Json(profile.options))
        .bind(Json(profile.columns))
        .bind(&profile.default_account)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Replaces `user`'s data (not their settings) with a validated `backup`
/// inside the caller's database transaction: deletes everything
/// [`delete_all`] deletes, then inserts the categories, accounts, repeats,
/// transactions, reconciliations, budgets and category groups. Returns what
/// was deleted.
async fn restore_data(conn: &mut PgConnection, user: UserId, backup: &Backup) -> Result<DataReset> {
    let deleted = delete_all(conn, user).await?;
    let categories = restore_categories(conn, user, backup).await?;
    let accounts = restore_accounts(conn, user, backup).await?;
    let repeats = restore_repeats(conn, user, backup, &categories, &accounts).await?;
    restore_transactions(conn, user, backup, &categories, &accounts, &repeats).await?;
    restore_reconciliations(conn, user, backup, &accounts).await?;
    restore_budgets(conn, user, backup, &categories).await?;
    super::groups::restore_groups(conn, user, backup, &categories).await?;
    Ok(deleted)
}

/// The user's data version (see [`UserStore::data_version`]).
async fn read_data_version<'e>(conn: impl PgExecutor<'e>, user: UserId) -> Result<u64> {
    let version: i64 = sqlx::query_scalar("SELECT data_version FROM users WHERE id = $1")
        .bind(user)
        .fetch_one(conn)
        .await?;
    Ok(version_of(version))
}

/// A stored version counter as `u64` (they start at 0 and only grow).
fn version_of(stored: i64) -> u64 {
    u64::try_from(stored).unwrap_or_default()
}

/// The user's saved settings, the defaults when none are saved, and per
/// field when a saved one can't be read.
async fn read_settings<'e>(conn: impl PgExecutor<'e>, user: UserId) -> Result<UserSettings> {
    let saved: Option<Json<serde_json::Value>> =
        sqlx::query_scalar("SELECT settings FROM user_settings WHERE user_id = $1")
            .bind(user)
            .fetch_optional(conn)
            .await?;
    Ok(settings_or_default(saved))
}

/// Stored settings JSON as [`UserSettings`]: the defaults when there is
/// none or it isn't an object, and per field when a value can't be read.
fn settings_or_default(saved: Option<Json<serde_json::Value>>) -> UserSettings {
    saved
        .and_then(|Json(value)| UserSettings::deserialize(value).ok())
        .unwrap_or_default()
}

/// Saves the user's settings (clamped), replacing any saved before, and
/// adds one to their settings version in the same statement.
async fn write_settings<'e>(
    conn: impl PgExecutor<'e>,
    user: UserId,
    settings: &UserSettings,
) -> Result<()> {
    sqlx::query(
        "WITH bump AS (
             UPDATE users SET settings_version = settings_version + 1 WHERE id = $1
         )
         INSERT INTO user_settings (user_id, settings) VALUES ($1, $2)
         ON CONFLICT (user_id) DO UPDATE SET settings = EXCLUDED.settings",
    )
    .bind(user)
    .bind(Json(settings.clone().clamped()))
    .execute(conn)
    .await?;
    Ok(())
}

/// Deletes every transaction, repeat, reconciliation, budget, account and
/// user category of `user` inside the caller's database transaction,
/// keeping the built-in categories. Returns what was removed.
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
    // Budgets of the built-ins would survive deleting the categories.
    delete("DELETE FROM budgets WHERE user_id = $1").await?;
    // Groups take their members (built-ins too) and budgets with them.
    delete("DELETE FROM category_groups WHERE user_id = $1").await?;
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
pub(super) type IdsByName = HashMap<String, i64>;

/// The key names are looked up by, like [`names_match`].
pub(super) fn name_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Looks up a name the backup was validated to contain.
pub(super) fn lookup(ids: &IdsByName, name: &str) -> Result<i64> {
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
    let ids: IdsByName = rows
        .into_iter()
        .map(|(id, name)| (name_key(&name), id))
        .collect();
    let (limit_ids, limits): (Vec<i64>, Vec<i64>) = backup
        .accounts
        .iter()
        .filter_map(|a| Some((a, a.low_balance_limit?)))
        .map(|(a, limit)| Ok((lookup(&ids, a.name.trim())?, limit.cents())))
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .unzip();
    sqlx::query(
        "INSERT INTO low_balance_limits (user_id, account_id, limit_cents)
         SELECT $1, l.account_id, l.limit_cents
         FROM unnest($2::int8[], $3::int8[]) AS l(account_id, limit_cents)",
    )
    .bind(user)
    .bind(&limit_ids)
    .bind(&limits)
    .execute(&mut *conn)
    .await?;
    Ok(ids)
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

/// Inserts the backup's budgets (validated: categories resolve, never
/// "Start", months on the 1st, amounts ≥ 0, no repeats).
async fn restore_budgets(
    conn: &mut PgConnection,
    user: UserId,
    backup: &Backup,
    categories: &IdsByName,
) -> Result<()> {
    let rows = &backup.budgets;
    let category_ids = rows
        .iter()
        .map(|b| lookup(categories, category_or_other(&b.category)))
        .collect::<Result<Vec<_>>>()?;
    let months: Vec<NaiveDate> = rows.iter().map(|b| b.start_month).collect();
    let amounts: Vec<i64> = rows.iter().map(|b| b.amount.cents()).collect();
    sqlx::query(
        "INSERT INTO budgets (user_id, category_id, start_month, amount_cents)
         SELECT $1, b.category_id, b.start_month, b.amount_cents
         FROM unnest($2::int8[], $3::date[], $4::int8[])
             WITH ORDINALITY AS b(category_id, start_month, amount_cents, n)
         ORDER BY b.n",
    )
    .bind(user)
    .bind(&category_ids)
    .bind(&months)
    .bind(&amounts)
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
    // `into` takes over `from`'s low-balance limit only when it has none.
    sqlx::query(
        "INSERT INTO low_balance_limits (user_id, account_id, limit_cents)
         SELECT user_id, $3, limit_cents FROM low_balance_limits
         WHERE user_id = $1 AND account_id = $2
         ON CONFLICT (user_id, account_id) DO NOTHING",
    )
    .bind(user)
    .bind(from)
    .bind(into)
    .execute(&mut *conn)
    .await?;
    // Moved sides keep their cleared marks; `from`'s reconciliations and
    // low-balance limit go with it (the foreign keys cascade).
    sqlx::query("DELETE FROM accounts WHERE id = $1 AND user_id = $2")
        .bind(from)
        .bind(user)
        .execute(&mut *conn)
        .await?;
    Ok((moved, deleted))
}

/// Copies `bulk`'s set fields onto its transactions inside the caller's
/// database transaction, creating new account and category names. With
/// `since`, only listed transactions dated on or after it change. Returns
/// how many transactions changed.
async fn write_bulk_edit(
    conn: &mut PgConnection,
    user: UserId,
    bulk: &BulkEdit,
    since: Option<NaiveDate>,
) -> Result<u64> {
    if bulk.ids.is_empty() {
        return Ok(0);
    }
    if bulk.amount.is_some_and(|amount| amount.cents() <= 0) {
        return Err(ValidationError::NonPositiveAmount.into());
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
             WHERE id = ANY($1) AND user_id = $4 AND ($5::date IS NULL OR date >= $5)
               AND COALESCE($2, from_account_id) = COALESCE($3, to_account_id)
         )",
    )
    .bind(&ids)
    .bind(from)
    .bind(to)
    .bind(user)
    .bind(since)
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
             amount_cents = COALESCE($8, amount_cents),
             from_cleared = from_cleared AND COALESCE($4, from_account_id) = from_account_id,
             to_cleared = to_cleared AND COALESCE($5, to_account_id) = to_account_id
         WHERE id = ANY($1) AND user_id = $6 AND ($7::date IS NULL OR date >= $7)",
    )
    .bind(&ids)
    .bind(bulk.memo.as_deref().map(str::trim))
    .bind(category)
    .bind(from)
    .bind(to)
    .bind(user)
    .bind(since)
    .bind(bulk.amount.map(Money::cents))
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
/// creating it if needed, tracked as the user's
/// [`UserSettings::track_new_accounts`] says. Runs inside the caller's
/// transaction so a failed save leaves no stray accounts behind.
async fn account_id(conn: &mut PgConnection, user: UserId, name: &str) -> Result<AccountId> {
    // The setting is read in the same statement, so a save of thousands of
    // rows costs no extra round trips. Only a stored JSON `false` turns
    // tracking off, matching how `UserSettings` reads the field.
    let id = sqlx::query_scalar(
        "WITH inserted AS (
             INSERT INTO accounts (user_id, name, tracked)
             VALUES ($1, $2, NOT EXISTS (
                 SELECT 1 FROM user_settings
                 WHERE user_id = $1 AND settings -> $3 = 'false'::jsonb
             ))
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
    .bind(TRACK_NEW_ACCOUNTS_KEY)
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
