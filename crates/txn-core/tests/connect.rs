//! Integration tests for signing in: [`Store::connect_or_create`] against the
//! local test server. Never touches the real `transactions` database.

#![cfg(feature = "testing")]

use txn_core::testing::{MissingDb, TEST_DATABASE_URL, TEST_SERVER_URL, TestDb};
use txn_core::{ConnectError, Store};

#[tokio::test]
async fn creates_a_missing_database_and_migrates_it() {
    let missing = MissingDb::new();
    let store = Store::connect_or_create(&missing.url()).await.unwrap();
    let names: Vec<String> = store
        .categories()
        .await
        .unwrap()
        .into_iter()
        .map(|c| c.name)
        .collect();
    store.close().await;
    assert_eq!(names, ["Other", "Start"]);
}

#[tokio::test]
async fn connects_to_an_existing_database() {
    let db = TestDb::new().await;
    let store = Store::connect_or_create(&format!("{TEST_SERVER_URL}/{}", db.name())).await;
    assert!(store.is_ok(), "{store:?}");
}

#[tokio::test]
async fn wrong_password_is_a_bad_login() {
    let url = TEST_DATABASE_URL.replace("postgres:postgres@", "postgres:not-the-password@");
    let error = Store::connect_or_create(&url).await.unwrap_err();
    assert!(matches!(error, ConnectError::BadLogin), "{error:?}");
}

#[tokio::test]
async fn unknown_host_is_unreachable() {
    let url = "postgres://postgres:postgres@nonexistent.invalid:5432/transactions";
    let error = Store::connect_or_create(url).await.unwrap_err();
    assert!(
        matches!(error, ConnectError::Unreachable { .. }),
        "{error:?}"
    );
}

#[test]
fn unreachable_message_names_host_and_port() {
    let error = ConnectError::Unreachable {
        host: "db.local".into(),
    };
    assert_eq!(
        error.to_string(),
        "Could not reach a Postgres server at db.local:5432"
    );
}
