//! Throwaway Postgres databases for integration tests (feature `testing`).
//!
//! Every [`TestDb`] is a fresh, migrated database created on the server named
//! by `DATABASE_TEST_URL` and dropped again when the `TestDb` is dropped, even
//! if the test panics. `DATABASE_URL` (the real data) is never touched; a
//! `DATABASE_TEST_URL` equal to it is refused.
//!
//! ```no_run
//! # async fn demo() {
//! let db = txn_core::testing::TestDb::new().await;
//! let categories = db.store().categories().await.unwrap();
//! # }
//! ```

#![expect(
    clippy::expect_used,
    clippy::panic,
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

/// Environment variable holding the test server connection string.
pub const TEST_URL_VAR: &str = "DATABASE_TEST_URL";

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
    /// Creates and migrates a new database on the `DATABASE_TEST_URL` server.
    ///
    /// The database named in `DATABASE_TEST_URL` is only used to issue
    /// `CREATE`/`DROP DATABASE`; it is created if it does not exist.
    ///
    /// # Panics
    ///
    /// If `DATABASE_TEST_URL` is unset, equals `DATABASE_URL`, or the server
    /// cannot be reached.
    pub async fn new() -> Self {
        let url = test_url();
        ADMIN_DB_READY
            .get_or_init(|| async {
                if !Postgres::database_exists(&url)
                    .await
                    .expect("cannot reach the DATABASE_TEST_URL server")
                {
                    Postgres::create_database(&url)
                        .await
                        .expect("cannot create the DATABASE_TEST_URL database");
                }
            })
            .await;

        let admin = PgConnectOptions::from_str(&url).expect("DATABASE_TEST_URL is not a valid URL");
        let name = unique_name();
        let mut conn = PgConnection::connect_with(&admin)
            .await
            .expect("cannot connect to DATABASE_TEST_URL");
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
        let admin = self.admin.clone();
        let name = std::mem::take(&mut self.name);
        // Drop can't be async and may run inside the test's runtime, so the
        // cleanup gets its own thread and runtime. WITH (FORCE) ends the
        // pool's still-open connections.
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
}

fn test_url() -> String {
    let url = dotenvy::var(TEST_URL_VAR).unwrap_or_else(|_| {
        panic!("{TEST_URL_VAR} must be set (in the environment or .env) to run database tests")
    });
    assert!(
        !dotenvy::var("DATABASE_URL").is_ok_and(|main| same_database(&main, &url)),
        "{TEST_URL_VAR} must not point at the DATABASE_URL database"
    );
    url
}

/// Whether two connection strings name the same database on the same server.
fn same_database(a: &str, b: &str) -> bool {
    match (PgConnectOptions::from_str(a), PgConnectOptions::from_str(b)) {
        (Ok(a), Ok(b)) => {
            a.get_host() == b.get_host()
                && a.get_port() == b.get_port()
                && a.get_database() == b.get_database()
        }
        _ => a == b,
    }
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
    fn same_database_ignores_credentials() {
        assert!(same_database(
            "postgres://a:x@localhost:5432/transactions",
            "postgres://b:y@localhost:5432/transactions"
        ));
    }

    #[test]
    fn different_database_names_differ() {
        assert!(!same_database(
            "postgres://postgres@localhost:5432/transactions",
            "postgres://postgres@localhost:5432/transactionsTest"
        ));
    }

    #[test]
    fn unique_names_have_prefix_and_differ() {
        let (a, b) = (unique_name(), unique_name());
        assert!(a.starts_with(DB_PREFIX) && a != b, "{a} {b}");
    }
}
