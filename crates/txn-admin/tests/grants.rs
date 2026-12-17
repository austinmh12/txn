//! Proves the Docker init script's grants (`docker/postgres/app-role.sql`):
//! after `txn-admin migrate` runs as the owner, the limited app role can do
//! everything the server needs and nothing more.
//!
//! The SQL file is run on a throwaway database on the test server with a
//! uniquely named scratch role in place of `txn_app`. The role is dropped
//! again afterwards, even when a test fails.

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test setup helpers: failures should abort the test loudly"
)]

use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::NaiveDate;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection, PgPool};
use txn_core::testing::{TEST_DATABASE_URL, TestDb};
use txn_core::{Money, Store, TransactionDraft};

/// The SQL the init script feeds to `psql`.
const APP_ROLE_SQL: &str = include_str!("../../../docker/postgres/app-role.sql");

/// The scratch role's password (letters and digits only, so it can be
/// pasted into SQL safely).
const ROLE_PASSWORD: &str = "scratchpw123";

/// Postgres "insufficient privilege" and "must be owner".
const INSUFFICIENT_PRIVILEGE: &str = "42501";

/// A cluster-wide scratch role, dropped on drop. Declare it **before** the
/// `TestDb` so the database (which holds the role's default privileges) is
/// dropped first.
struct ScratchRole {
    name: String,
}

impl ScratchRole {
    fn new() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        Self {
            name: format!("txn_test_app_{}_{nanos}", std::process::id()),
        }
    }
}

impl Drop for ScratchRole {
    fn drop(&mut self) {
        let name = std::mem::take(&mut self.name);
        // `Drop` can't be async and may run inside the test's runtime.
        let cleanup = std::thread::spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            runtime.block_on(async move {
                if let Ok(mut conn) = PgConnection::connect(TEST_DATABASE_URL).await {
                    let sql = format!("DROP ROLE IF EXISTS \"{name}\"");
                    let _ = conn.execute(AssertSqlSafe(sql)).await;
                    let _ = conn.close().await;
                }
            });
        });
        let _ = cleanup.join();
    }
}

/// A migrated database set up exactly like the Docker image, plus a pool
/// connected as the limited role.
struct Setup {
    app: PgPool,
    // Field order matters: the database must be dropped before the role.
    _db: TestDb,
    _role: ScratchRole,
}

async fn setup() -> Setup {
    let role = ScratchRole::new();
    let db = TestDb::unmigrated().await;

    // Substitute the psql variables the way 01-app-role.sh sets them.
    let sql = APP_ROLE_SQL
        .replace(":\"app_role\"", &format!("\"{}\"", role.name))
        .replace(":'app_password'", &format!("'{ROLE_PASSWORD}'"))
        .replace(":\"owner\"", "\"postgres\"")
        .replace(":\"dbname\"", &format!("\"{}\"", db.name()));
    sqlx::raw_sql(AssertSqlSafe(sql))
        .execute(&db.pool())
        .await
        .expect("app-role.sql failed");

    // Migrations run afterwards, as the owner (`txn-admin migrate`).
    db.store().migrate().await.unwrap();

    let options = PgConnectOptions::from_str(TEST_DATABASE_URL)
        .unwrap()
        .username(&role.name)
        .password(ROLE_PASSWORD)
        .database(db.name());
    let app = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(options)
        .await
        .expect("the app role cannot connect");
    Setup {
        app,
        _db: db,
        _role: role,
    }
}

fn sql_state(error: &sqlx::Error) -> Option<String> {
    error
        .as_database_error()
        .and_then(sqlx::error::DatabaseError::code)
        .map(Into::into)
}

#[tokio::test]
async fn app_role_passes_the_servers_schema_check() {
    let s = setup().await;
    Store::new(s.app.clone()).check_migrations().await.unwrap();
}

#[tokio::test]
async fn app_role_can_use_every_store_operation() {
    let s = setup().await;
    let store = Store::new(s.app.clone());

    // INSERT on users and sequences; the trigger inserts categories.
    let alice = store.create_user("alice", "password123").await.unwrap();
    store.authenticate("alice", "password123").await.unwrap();
    let token = store.create_session(alice.id).await.unwrap();
    assert!(store.session_user(token.as_str()).await.unwrap().is_some());

    let data = store.for_user(alice.id);
    let food = data.create_category("Food").await.unwrap();
    data.rename_category(food.id, "Groceries").await.unwrap();
    let txn = data
        .create_transaction(&TransactionDraft {
            date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
            memo: "Shop".into(),
            amount: Money::from_cents(1234),
            category: "Groceries".into(),
            from_account: "Checking".into(),
            to_account: "Store".into(),
            from_cleared: false,
            to_cleared: false,
        })
        .await
        .unwrap();
    data.save_settings(&txn_core::UserSettings::default())
        .await
        .unwrap();
    data.snapshot().await.unwrap();
    data.delete_transaction(txn.id).await.unwrap();
    data.reset_all().await.unwrap();

    // Two-factor sign-in: users' key columns, recovery codes, challenges,
    // remembered devices and sessions' device.
    let key = txn_core::testing::test_secret_key();
    let now = txn_core::testing::two_factor_setup_time();
    let setup = data.start_two_factor_setup(Some(&key)).await.unwrap();
    let code = txn_core::testing::totp_code(&setup.secret, now);
    let codes = data
        .enable_two_factor(Some(&key), &code, now)
        .await
        .unwrap();
    let challenge = store.create_challenge(alice.id, Some(&key)).await.unwrap();
    store
        .verify_challenge(
            &challenge.challenge,
            &codes.recovery_codes[0],
            Some(&key),
            now,
        )
        .await
        .unwrap();
    let (device, device_token) = store.remember_device(alice.id, "Phone").await.unwrap();
    store
        .device_sign_in(alice.id, device_token.as_str())
        .await
        .unwrap();
    let on_device = store
        .create_session_on(alice.id, Some(device))
        .await
        .unwrap();
    store.session_device(on_device.as_str()).await.unwrap();
    data.two_factor_status(Some(device)).await.unwrap();
    data.new_recovery_codes().await.unwrap();
    data.forget_device(device).await.unwrap();
    data.forget_all_devices().await.unwrap();
    data.disable_two_factor().await.unwrap();
    store.disable_two_factor_for("alice").await.unwrap();

    // UPDATE and DELETE (with cascades) on users and sessions.
    store.set_password("alice", "password456").await.unwrap();
    store.delete_session(token.as_str()).await.unwrap();
    store.delete_expired_sessions().await.unwrap();
    store.delete_user("alice").await.unwrap();
    assert_eq!(store.users().await.unwrap(), []);
}

#[tokio::test]
async fn app_role_can_use_sequences_directly() {
    let s = setup().await;
    let next: i64 = sqlx::query_scalar("SELECT nextval(pg_get_serial_sequence('users', 'id'))")
        .fetch_one(&s.app)
        .await
        .unwrap();
    assert!(next > 0);
}

#[tokio::test]
async fn app_role_cannot_create_tables() {
    let s = setup().await;
    let error = sqlx::query("CREATE TABLE sneaky (id int)")
        .execute(&s.app)
        .await
        .unwrap_err();
    assert_eq!(
        sql_state(&error).as_deref(),
        Some(INSUFFICIENT_PRIVILEGE),
        "{error}"
    );
}

#[tokio::test]
async fn app_role_cannot_alter_tables() {
    let s = setup().await;
    let error = sqlx::query("ALTER TABLE users ADD COLUMN sneaky int")
        .execute(&s.app)
        .await
        .unwrap_err();
    assert_eq!(
        sql_state(&error).as_deref(),
        Some(INSUFFICIENT_PRIVILEGE),
        "{error}"
    );
}

#[tokio::test]
async fn app_role_cannot_drop_tables() {
    let s = setup().await;
    let error = sqlx::query("DROP TABLE transactions")
        .execute(&s.app)
        .await
        .unwrap_err();
    assert_eq!(
        sql_state(&error).as_deref(),
        Some(INSUFFICIENT_PRIVILEGE),
        "{error}"
    );
}

#[tokio::test]
async fn app_role_cannot_truncate_tables() {
    let s = setup().await;
    let error = sqlx::query("TRUNCATE transactions")
        .execute(&s.app)
        .await
        .unwrap_err();
    assert_eq!(
        sql_state(&error).as_deref(),
        Some(INSUFFICIENT_PRIVILEGE),
        "{error}"
    );
}
