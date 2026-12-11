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
//! let categories = db.store().categories().await.unwrap();
//! # }
//! ```

#![expect(
    clippy::expect_used,
    reason = "test-only harness: setup failures should abort the test loudly"
)]

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use sqlx::migrate::MigrateDatabase;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection, PgPool, Postgres};
use tokio::sync::OnceCell;

use crate::Store;

/// The test server, user and password, without a database.
pub const TEST_SERVER_URL: &str = "postgres://postgres:postgres@localhost:5432";

/// The test server's admin database, used only to create and drop the
/// per-test databases (created if missing).
pub const TEST_DATABASE_URL: &str = "postgres://postgres:postgres@localhost:5432/transactionsTest";

/// Prefix of every per-test database name, so leftovers are easy to spot.
pub const DB_PREFIX: &str = "txn_test_";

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
        let db = Self { pool, admin, name };
        db.store().migrate().await.expect("migrations failed");
        db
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

/// The name of a database that doesn't exist yet on the test server, for
/// testing code that creates its own database. Dropped (if it was created)
/// with this value.
#[derive(Debug)]
pub struct MissingDb {
    name: String,
}

impl MissingDb {
    /// A fresh `txn_test_*` name. Nothing is created.
    #[must_use]
    pub fn new() -> Self {
        Self {
            name: unique_name(),
        }
    }

    /// Connection string for the database on the test server.
    #[must_use]
    pub fn url(&self) -> String {
        format!("{TEST_SERVER_URL}/{}", self.name)
    }

    /// Name of the database.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl Default for MissingDb {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for MissingDb {
    fn drop(&mut self) {
        drop_database(&admin_options(), std::mem::take(&mut self.name));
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
    fn missing_db_url_is_on_the_test_server() {
        let missing = MissingDb::new();
        assert_eq!(
            missing.url(),
            format!(
                "postgres://postgres:postgres@localhost:5432/{}",
                missing.name()
            )
        );
    }

    #[test]
    fn unique_names_have_prefix_and_differ() {
        let (a, b) = (unique_name(), unique_name());
        assert!(a.starts_with(DB_PREFIX) && a != b, "{a} {b}");
    }
}
