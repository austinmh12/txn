//! Automatic backups ([`crate::auto_backup`]): the server's daily copy of
//! each user's data, newest [`AUTO_BACKUPS_KEPT`] kept, in the
//! `automatic_backups` table.

use chrono::{DateTime, SubsecRound, Utc};
use sqlx::types::Json;

use super::data::read_backup;
use super::{Result, Store, StoreError, UserStore};
use crate::auto_backup::{AUTO_BACKUPS_KEPT, AutoBackup, AutoBackupId, day_start, is_due};
use crate::backup::{Backup, BackupCounts};
use crate::model::UserId;

/// A listed backup row: id, when, counts.
type AutoBackupRow = (AutoBackupId, DateTime<Utc>, Json<BackupCounts>);

/// What one [`Store::take_automatic_backups`] run did.
#[derive(Debug, Default)]
pub struct AutoBackupRun {
    /// How many backups were taken.
    pub taken: usize,
    /// Users whose backup failed, with the error (the others still ran).
    pub failed: Vec<(UserId, StoreError)>,
}

impl Store {
    /// Takes an automatic backup for every user who is due one at `now`
    /// (none yet from `now`'s UTC day, see [`is_due`]), one user at a
    /// time. A failure for one user is recorded in
    /// [`AutoBackupRun::failed`] and the others still run.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] if the due users can't be listed.
    pub async fn take_automatic_backups(&self, now: DateTime<Utc>) -> Result<AutoBackupRun> {
        let due: Vec<UserId> = sqlx::query_scalar(
            "SELECT u.id FROM users u
             WHERE NOT EXISTS (
                 SELECT 1 FROM automatic_backups b
                 WHERE b.user_id = u.id AND b.created_at >= $1
             )
             ORDER BY u.id",
        )
        .bind(day_start(now))
        .fetch_all(self.pool())
        .await?;
        let mut run = AutoBackupRun::default();
        for user in due {
            match self.for_user(user).take_automatic_backup(now).await {
                Ok(Some(_)) => run.taken += 1,
                Ok(None) => {}
                Err(error) => run.failed.push((user, error)),
            }
        }
        Ok(run)
    }
}

impl UserStore {
    /// Takes this user's automatic backup for `now`'s UTC day, unless they
    /// already have one (then `None`): reads their data while holding the
    /// lock on their row (so no half-finished change is copied), saves it
    /// with `created_at` = `now` (whole seconds) and deletes their backups
    /// beyond the newest [`AUTO_BACKUPS_KEPT`]. The data version doesn't
    /// move: nothing the apps load changes.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure; nothing is saved then.
    pub async fn take_automatic_backup(&self, now: DateTime<Utc>) -> Result<Option<AutoBackup>> {
        let mut tx = self.begin_write().await?;
        let latest: Option<DateTime<Utc>> =
            sqlx::query_scalar("SELECT max(created_at) FROM automatic_backups WHERE user_id = $1")
                .bind(self.user_id())
                .fetch_one(&mut *tx)
                .await?;
        if !is_due(latest, now) {
            return Ok(None);
        }
        let mut backup = read_backup(&mut tx, self.user_id()).await?;
        backup.created_at = now.trunc_subsecs(0);
        let counts = backup.counts();
        let id: AutoBackupId = sqlx::query_scalar(
            "INSERT INTO automatic_backups (user_id, created_at, counts, backup)
             VALUES ($1, $2, $3, $4) RETURNING id",
        )
        .bind(self.user_id())
        .bind(backup.created_at)
        .bind(Json(counts))
        .bind(Json(&backup))
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "DELETE FROM automatic_backups WHERE user_id = $1 AND id NOT IN (
                 SELECT id FROM automatic_backups WHERE user_id = $1
                 ORDER BY created_at DESC, id DESC LIMIT $2
             )",
        )
        .bind(self.user_id())
        .bind(i64::try_from(AUTO_BACKUPS_KEPT).unwrap_or(i64::MAX))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(AutoBackup {
            id,
            created_at: backup.created_at,
            counts,
        }))
    }

    /// The user's automatic backups, newest first (at most
    /// [`AUTO_BACKUPS_KEPT`]), without their data.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn automatic_backups(&self) -> Result<Vec<AutoBackup>> {
        let rows: Vec<AutoBackupRow> = sqlx::query_as(
            "SELECT id, created_at, counts FROM automatic_backups
             WHERE user_id = $1 ORDER BY created_at DESC, id DESC",
        )
        .bind(self.user_id())
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .map(|(id, created_at, Json(counts))| AutoBackup {
                id,
                created_at,
                counts,
            })
            .collect())
    }

    /// Automatic backup `id` as a [`Backup`] (what Download saves and
    /// Restore sends back with `POST /api/restore`).
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`] (kind "automatic backup") for a missing one
    /// or another user's, or [`StoreError::Database`].
    pub async fn automatic_backup(&self, id: AutoBackupId) -> Result<Backup> {
        let backup: Option<Json<Backup>> = sqlx::query_scalar(
            "SELECT backup FROM automatic_backups WHERE id = $1 AND user_id = $2",
        )
        .bind(id)
        .bind(self.user_id())
        .fetch_optional(self.pool())
        .await?;
        backup
            .map(|Json(backup)| backup)
            .ok_or(StoreError::NotFound {
                kind: "automatic backup",
                id: id.0,
            })
    }
}
