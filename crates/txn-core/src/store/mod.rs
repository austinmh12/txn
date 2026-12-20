//! Postgres persistence (enabled by the `db` feature).
//!
//! [`Store`] is a cheap-to-clone handle around a connection pool. It runs
//! and checks migrations and manages users and sessions. Everything else
//! (categories, accounts, transactions, repeats, settings) belongs to one user
//! and goes through [`UserStore`], from [`Store::for_user`].

mod auto_backups;
mod data;
mod error;
mod groups;
mod rows;
mod secrets;
mod sessions;
mod two_factor;

use std::time::Duration;

use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

pub use self::auto_backups::AutoBackupRun;
pub use self::data::UserStore;
pub use self::error::StoreError;
pub use self::secrets::SessionToken;
#[cfg(feature = "testing")]
pub(crate) use self::two_factor::two_factor_code_at;
pub use self::two_factor::{SecretKey, SecretKeyError, Verified};
use crate::model::{DeviceId, User, UserId, require_name};
use crate::signin::validate_new_password;

/// Days a session stays valid without being used.
pub const SESSION_IDLE_DAYS: i32 = 30;

/// How long connecting waits for a free connection before giving up.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Postgres's `undefined_table` error code.
const UNDEFINED_TABLE: &str = "42P01";

/// Database handle used by the server, the admin tool and tests.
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

    /// Connects to `database_url`. Does not run or check migrations; see
    /// [`Store::migrate`] and [`Store::check_migrations`].
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] if the connection fails.
    pub async fn connect(database_url: &str) -> Result<Self> {
        let pool = PgPoolOptions::new()
            .max_connections(10)
            .acquire_timeout(CONNECT_TIMEOUT)
            .connect(database_url)
            .await?;
        Ok(Self::new(pool))
    }

    /// Closes every connection. Clones of this store stop working.
    pub async fn close(&self) {
        self.pool.close().await;
    }

    /// Applies pending migrations (needs a role that may create tables).
    ///
    /// # Errors
    ///
    /// [`StoreError::Migration`] if a migration fails.
    pub async fn migrate(&self) -> Result<()> {
        sqlx::migrate!().run(&self.pool).await?;
        Ok(())
    }

    /// Checks that every migration built into this crate has been applied,
    /// unchanged. Extra migrations from a newer build are allowed.
    ///
    /// # Errors
    ///
    /// [`StoreError::SchemaOutOfDate`] when one is missing or differs (or
    /// nothing was ever migrated), otherwise [`StoreError::Database`].
    pub async fn check_migrations(&self) -> Result<()> {
        let applied: Vec<(i64, Vec<u8>)> =
            match sqlx::query_as("SELECT version, checksum FROM _sqlx_migrations WHERE success")
                .fetch_all(&self.pool)
                .await
            {
                Ok(applied) => applied,
                Err(sqlx::Error::Database(db)) if db.code().as_deref() == Some(UNDEFINED_TABLE) => {
                    return Err(StoreError::SchemaOutOfDate);
                }
                Err(error) => return Err(error.into()),
            };
        let migrator = sqlx::migrate!();
        let up_to_date = migrator
            .iter()
            .filter(|migration| !migration.migration_type.is_down_migration())
            .all(|migration| {
                applied.iter().any(|(version, checksum)| {
                    *version == migration.version && checksum[..] == migration.checksum[..]
                })
            });
        if up_to_date {
            Ok(())
        } else {
            Err(StoreError::SchemaOutOfDate)
        }
    }

    /// The underlying connection pool.
    #[must_use]
    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// The data of user `user`. Cheap: it shares this store's pool. The id
    /// is not checked; a missing user simply has no data.
    #[must_use]
    pub fn for_user(&self, user: UserId) -> UserStore {
        UserStore::new(self.pool.clone(), user)
    }

    // ---- users ------------------------------------------------------------

    /// Creates a user with their own "Other" and "Start" categories.
    ///
    /// # Errors
    ///
    /// [`StoreError::Validation`] for a blank username,
    /// [`StoreError::Password`] for a password that's too short, or
    /// [`StoreError::Duplicate`] when the name is taken (ignoring case).
    pub async fn create_user(&self, username: &str, password: &str) -> Result<User> {
        let username = require_name(username, "username")?;
        validate_new_password(password, password)?;
        let hash = secrets::hash_password(password).await?;
        sqlx::query_as(
            "INSERT INTO users (username, password_hash) VALUES ($1, $2)
             RETURNING id, username",
        )
        .bind(username)
        .bind(hash)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| duplicate_or(e, "user", username))
    }

    /// Every user, alphabetical ignoring case.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn users(&self) -> Result<Vec<User>> {
        let users = sqlx::query_as("SELECT id, username FROM users ORDER BY lower(username), id")
            .fetch_all(&self.pool)
            .await?;
        Ok(users)
    }

    /// The user with `id`.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`] if there is no such user.
    pub async fn user(&self, id: UserId) -> Result<User> {
        sqlx::query_as("SELECT id, username FROM users WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or(StoreError::NotFound {
                kind: "user",
                id: id.0,
            })
    }

    /// Sets `username`'s password (admin), signs them out everywhere and
    /// forgets their remembered devices.
    ///
    /// # Errors
    ///
    /// [`StoreError::Password`] for a password that's too short, or
    /// [`StoreError::UserNotFound`].
    pub async fn set_password(&self, username: &str, password: &str) -> Result<()> {
        validate_new_password(password, password)?;
        let hash = secrets::hash_password(password).await?;
        let mut tx = self.pool.begin().await?;
        let user: Option<UserId> = sqlx::query_scalar(
            "UPDATE users SET password_hash = $2 WHERE lower(username) = lower($1) RETURNING id",
        )
        .bind(username.trim())
        .bind(hash)
        .fetch_optional(&mut *tx)
        .await?;
        let user = user.ok_or_else(|| user_not_found(username))?;
        sqlx::query("DELETE FROM sessions WHERE user_id = $1")
            .bind(user)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM remembered_devices WHERE user_id = $1")
            .bind(user)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Deletes `username` with all their data, settings and sessions.
    ///
    /// # Errors
    ///
    /// [`StoreError::UserNotFound`].
    pub async fn delete_user(&self, username: &str) -> Result<()> {
        let deleted = sqlx::query("DELETE FROM users WHERE lower(username) = lower($1)")
            .bind(username.trim())
            .execute(&self.pool)
            .await?
            .rows_affected();
        if deleted == 0 {
            return Err(user_not_found(username));
        }
        Ok(())
    }

    /// Checks a sign-in. The username is matched ignoring case. When it
    /// doesn't exist, a dummy hash is still checked so the answer takes
    /// about as long as for a wrong password.
    ///
    /// # Errors
    ///
    /// [`StoreError::BadLogin`] for an unknown user or wrong password.
    pub async fn authenticate(&self, username: &str, password: &str) -> Result<User> {
        let found: Option<(UserId, String, String)> = sqlx::query_as(
            "SELECT id, username, password_hash FROM users WHERE lower(username) = lower($1)",
        )
        .bind(username.trim())
        .fetch_optional(&self.pool)
        .await?;
        let Some((id, username, hash)) = found else {
            secrets::verify_dummy(password).await?;
            return Err(StoreError::BadLogin);
        };
        if secrets::verify_password(password, &hash).await? {
            Ok(User { id, username })
        } else {
            Err(StoreError::BadLogin)
        }
    }

    /// Changes a signed-in user's own password and forgets their remembered
    /// devices. Sessions are left alone (see [`Store::delete_other_sessions`]).
    ///
    /// # Errors
    ///
    /// [`StoreError::Password`] for a new password that's too short,
    /// [`StoreError::BadLogin`] when `current` is wrong, or
    /// [`StoreError::NotFound`] for a missing user.
    pub async fn change_password(&self, id: UserId, current: &str, new: &str) -> Result<()> {
        validate_new_password(new, new)?;
        let hash: String = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or(StoreError::NotFound {
                kind: "user",
                id: id.0,
            })?;
        if !secrets::verify_password(current, &hash).await? {
            return Err(StoreError::BadLogin);
        }
        let hash = secrets::hash_password(new).await?;
        let mut tx = self.pool.begin().await?;
        sqlx::query("UPDATE users SET password_hash = $2 WHERE id = $1")
            .bind(id)
            .bind(hash)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM remembered_devices WHERE user_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    // ---- sessions ---------------------------------------------------------

    /// Starts a session for `user`. Only the token's SHA-256 is stored.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] (e.g. no such user) or
    /// [`StoreError::Crypto`] if no random bytes are available.
    pub async fn create_session(&self, user: UserId) -> Result<SessionToken> {
        self.create_session_on(user, None).await
    }

    /// Starts a session for `user` on remembered device `device` (signed in
    /// with its token, or just remembered), so
    /// [`UserStore::two_factor_status`] can mark it as the current device.
    ///
    /// # Errors
    ///
    /// As [`Store::create_session`].
    pub async fn create_session_on(
        &self,
        user: UserId,
        device: Option<DeviceId>,
    ) -> Result<SessionToken> {
        self.create_session_with(user, device, None).await
    }

    /// Starts a session for `user` on remembered device `device` (if any),
    /// labelled `label` (what it signed in from, e.g. `"Firefox on
    /// Windows"`) for the signed-in devices list
    /// ([`UserStore::signed_in_devices`]).
    ///
    /// # Errors
    ///
    /// As [`Store::create_session`].
    pub async fn create_session_with(
        &self,
        user: UserId,
        device: Option<DeviceId>,
        label: Option<&str>,
    ) -> Result<SessionToken> {
        let token = SessionToken::generate()?;
        sqlx::query(
            "INSERT INTO sessions (token_hash, user_id, device_id, label) VALUES ($1, $2, $3, $4)",
        )
        .bind(secrets::token_hash(token.as_str()))
        .bind(user)
        .bind(device)
        .bind(label)
        .execute(&self.pool)
        .await?;
        Ok(token)
    }

    /// The user signed in with `token`, if the session exists and was used
    /// within the last [`SESSION_IDLE_DAYS`] days. Marks it used (at most
    /// once a minute, to spare the database).
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn session_user(&self, token: &str) -> Result<Option<User>> {
        let user = sqlx::query_as(
            "WITH live AS (
                 SELECT token_hash, user_id, last_used_at FROM sessions
                 WHERE token_hash = $1 AND last_used_at > now() - make_interval(days => $2)
             ), touched AS (
                 UPDATE sessions s SET last_used_at = now()
                 FROM live
                 WHERE s.token_hash = live.token_hash
                   AND live.last_used_at < now() - interval '1 minute'
             )
             SELECT u.id, u.username FROM live JOIN users u ON u.id = live.user_id",
        )
        .bind(secrets::token_hash(token))
        .bind(SESSION_IDLE_DAYS)
        .fetch_optional(&self.pool)
        .await?;
        Ok(user)
    }

    /// Ends the session of `token` (Sign out). An unknown token is ignored.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn delete_session(&self, token: &str) -> Result<()> {
        sqlx::query("DELETE FROM sessions WHERE token_hash = $1")
            .bind(secrets::token_hash(token))
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Ends every session of `user` except the one of `keep` (after a
    /// password change, or "Sign out other devices"). Returns how many were ended.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn delete_other_sessions(&self, user: UserId, keep: &str) -> Result<u64> {
        let deleted = sqlx::query("DELETE FROM sessions WHERE user_id = $1 AND token_hash <> $2")
            .bind(user)
            .bind(secrets::token_hash(keep))
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(deleted)
    }

    /// Deletes sessions unused for [`SESSION_IDLE_DAYS`] days, and expired or
    /// used-up two-factor challenges and expired remembered devices. Returns
    /// how many sessions were deleted.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn delete_expired_sessions(&self) -> Result<u64> {
        let deleted = sqlx::query(
            "DELETE FROM sessions WHERE last_used_at <= now() - make_interval(days => $1)",
        )
        .bind(SESSION_IDLE_DAYS)
        .execute(&self.pool)
        .await?
        .rows_affected();
        self.delete_expired_two_factor().await?;
        Ok(deleted)
    }
}

fn user_not_found(username: &str) -> StoreError {
    StoreError::UserNotFound {
        username: username.trim().to_owned(),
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
