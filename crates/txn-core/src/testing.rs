//! Throwaway Postgres databases for integration tests (feature `testing`).
//!
//! Every [`TestDb`] is a fresh, migrated database created on the local test
//! server ([`TEST_DATABASE_URL`]) and dropped again when the `TestDb` is
//! dropped, even if the test panics. The real `transactions` database is
//! never touched.
//!
//! ```no_run
//! # async fn demo() {
//! let db = txn_core::testing::TestDb::new().await;
//! let (alice, store) = db.user("alice").await;
//! let categories = store.categories().await.unwrap();
//! # }
//! ```

#![expect(
    clippy::expect_used,
    reason = "test-only harness: setup failures should abort the test loudly"
)]

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Utc};
use sqlx::migrate::MigrateDatabase;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection, PgPool, Postgres};
use tokio::sync::OnceCell;

use crate::store::SecretKey;
use crate::{Store, User, UserId, UserStore};

/// The test server, user and password, without a database.
pub const TEST_SERVER_URL: &str = "postgres://postgres:postgres@localhost:5432";

/// The test server's admin database, used only to create and drop the
/// per-test databases (created if missing).
pub const TEST_DATABASE_URL: &str = "postgres://postgres:postgres@localhost:5432/transactionsTest";

/// Password of every user made by [`TestDb::user`].
pub const TEST_PASSWORD: &str = "password123";

/// Prefix of every per-test database name, so leftovers are easy to spot.
pub const DB_PREFIX: &str = "txn_test_";

/// A fixed `TXN_SECRET_KEY` for tests (32 bytes of `0x2a`, base64).
pub const TEST_SECRET_KEY: &str = "KioqKioqKioqKioqKioqKioqKioqKioqKioqKioqKio=";

/// [`TEST_SECRET_KEY`] parsed.
///
/// # Panics
///
/// Never: the constant is valid.
#[must_use]
pub fn test_secret_key() -> SecretKey {
    SecretKey::from_base64(TEST_SECRET_KEY).expect("TEST_SECRET_KEY is valid")
}

/// The authenticator code for `secret` (base32, as
/// [`TwoFactorSetup::secret`](crate::api::TwoFactorSetup::secret)) at `now`.
#[must_use]
pub fn totp_code(secret: &str, now: DateTime<Utc>) -> String {
    crate::store::two_factor_code_at(secret, now)
}

/// When [`TestDb::enable_two_factor`] confirms the key: long ago, so codes
/// for the real clock are never a reused step.
///
/// # Panics
///
/// Never: the time is valid.
#[must_use]
pub fn two_factor_setup_time() -> DateTime<Utc> {
    DateTime::from_timestamp(1_767_225_600, 0).expect("valid time") // 2026-01-01
}

/// A user's two-factor sign-in as set up by [`TestDb::enable_two_factor`].
#[derive(Debug, Clone)]
pub struct TwoFactorFixture {
    /// The key in base32 (feed it to [`totp_code`]).
    pub secret: String,
    /// The 10 recovery codes, formatted `abcd-efgh-jk`.
    pub recovery_codes: Vec<String>,
}

static COUNTER: AtomicU32 = AtomicU32::new(0);
static ADMIN_DB_READY: OnceCell<()> = OnceCell::const_new();

/// A migrated, empty database that is dropped with this value.
#[derive(Debug)]
pub struct TestDb {
    pool: PgPool,
    admin: PgConnectOptions,
    name: String,
}

impl TestDb {
    /// Creates and migrates a new database on the test server.
    ///
    /// # Panics
    ///
    /// If the test server cannot be reached.
    pub async fn new() -> Self {
        let db = Self::unmigrated().await;
        db.store().migrate().await.expect("migrations failed");
        db
    }

    /// Creates a new, empty database on the test server without running
    /// migrations (for testing [`Store::check_migrations`]).
    ///
    /// # Panics
    ///
    /// If the test server cannot be reached.
    pub async fn unmigrated() -> Self {
        ensure_admin_database().await;
        let admin = admin_options();
        let name = unique_name();
        let mut conn = PgConnection::connect_with(&admin)
            .await
            .expect("cannot connect to the transactionsTest database");
        // `name` is generated above from digits and a fixed prefix.
        conn.execute(AssertSqlSafe(format!("CREATE DATABASE \"{name}\"")))
            .await
            .expect("cannot create test database");
        let _ = conn.close().await;

        let pool = PgPoolOptions::new()
            .max_connections(5)
            .connect_with(admin.clone().database(&name))
            .await
            .expect("cannot connect to test database");
        Self { pool, admin, name }
    }

    /// A pool connected to this database.
    #[must_use]
    pub fn pool(&self) -> PgPool {
        self.pool.clone()
    }

    /// A [`Store`] over this database.
    #[must_use]
    pub fn store(&self) -> Store {
        Store::new(self.pool())
    }

    /// Creates user `name` with password [`TEST_PASSWORD`] and returns them
    /// with their [`UserStore`].
    ///
    /// # Panics
    ///
    /// If the user can't be created (e.g. the name is taken).
    pub async fn user(&self, name: &str) -> (User, UserStore) {
        let store = self.store();
        let user = store
            .create_user(name, TEST_PASSWORD)
            .await
            .expect("cannot create test user");
        let data = store.for_user(user.id);
        (user, data)
    }

    /// Turns two-factor sign-in on for `user` with [`test_secret_key`],
    /// confirmed at [`two_factor_setup_time`].
    ///
    /// # Panics
    ///
    /// If setting it up fails.
    pub async fn enable_two_factor(&self, user: UserId) -> TwoFactorFixture {
        let key = test_secret_key();
        let store = self.store().for_user(user);
        let setup = store
            .start_two_factor_setup(Some(&key))
            .await
            .expect("cannot start two-factor setup");
        let now = two_factor_setup_time();
        let codes = store
            .enable_two_factor(Some(&key), &totp_code(&setup.secret, now), now)
            .await
            .expect("cannot enable two-factor sign-in");
        TwoFactorFixture {
            secret: setup.secret,
            recovery_codes: codes.recovery_codes,
        }
    }

    /// Name of the database, e.g. `txn_test_1234_1700000000_0`.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        drop_database(&self.admin, std::mem::take(&mut self.name));
    }
}

async fn ensure_admin_database() {
    ADMIN_DB_READY
        .get_or_init(|| async {
            if !Postgres::database_exists(TEST_DATABASE_URL)
                .await
                .expect("cannot reach the test Postgres server on localhost:5432")
            {
                Postgres::create_database(TEST_DATABASE_URL)
                    .await
                    .expect("cannot create the transactionsTest database");
            }
        })
        .await;
}

fn admin_options() -> PgConnectOptions {
    PgConnectOptions::from_str(TEST_DATABASE_URL).expect("TEST_DATABASE_URL is a valid URL")
}

/// Drops database `name` on its own thread and runtime: `Drop` can't be async
/// and may run inside the test's runtime. `WITH (FORCE)` ends connections
/// that are still open.
fn drop_database(admin: &PgConnectOptions, name: String) {
    let admin = admin.clone();
    let cleanup = std::thread::spawn(move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return;
        };
        runtime.block_on(async move {
            if let Ok(mut conn) = PgConnection::connect_with(&admin).await {
                let sql = format!("DROP DATABASE IF EXISTS \"{name}\" WITH (FORCE)");
                let _ = conn.execute(AssertSqlSafe(sql)).await;
                let _ = conn.close().await;
            }
        });
    });
    let _ = cleanup.join();
}

fn unique_name() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{DB_PREFIX}{}_{nanos}_{n}", std::process::id())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_url_never_names_the_real_database() {
        assert_eq!(admin_options().get_database(), Some("transactionsTest"));
    }

    #[test]
    fn unique_names_have_prefix_and_differ() {
        let (a, b) = (unique_name(), unique_name());
        assert!(a.starts_with(DB_PREFIX) && a != b, "{a} {b}");
    }
}
