//! Integration tests for [`txn_core::UserSettings::track_new_accounts`]:
//! accounts the store creates from a new name start tracked or untracked
//! as the setting says, against throwaway databases on the local test
//! server.

#![cfg(feature = "testing")]
#![expect(clippy::unwrap_used, reason = "test helpers panic on setup failure")]

use chrono::NaiveDate;
use txn_core::backup::Backup;
use txn_core::import::ImportBatch;
use txn_core::schedule::{Interval, Schedule};
use txn_core::testing::TestDb;
use txn_core::{Money, RepeatDraft, TransactionDraft, UserSettings, UserStore, names_match};

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 14).unwrap()
}

fn draft(from: &str, to: &str) -> TransactionDraft {
    TransactionDraft {
        date: today(),
        memo: "x".into(),
        amount: Money::from_cents(100),
        category: String::new(),
        from_account: from.into(),
        to_account: to.into(),
        from_cleared: false,
        to_cleared: false,
    }
}

fn batch(transactions: Vec<TransactionDraft>, untracked: &[&str]) -> ImportBatch {
    ImportBatch {
        transactions,
        untracked_accounts: untracked.iter().map(|&n| n.to_owned()).collect(),
        cleared_account: None,
        file_name: None,
        replaces: Vec::new(),
    }
}

/// "alice", with Track new accounts set to `on`.
async fn alice(db: &TestDb, on: bool) -> UserStore {
    let (_, store) = db.user("alice").await;
    store
        .save_settings(&UserSettings {
            track_new_accounts: on,
            ..UserSettings::default()
        })
        .await
        .unwrap();
    store
}

/// Whether the account called `name` is tracked.
async fn tracked(store: &UserStore, name: &str) -> bool {
    store
        .accounts()
        .await
        .unwrap()
        .into_iter()
        .find(|a| names_match(&a.name, name))
        .unwrap()
        .tracked
}

#[tokio::test]
async fn a_saved_transaction_makes_tracked_accounts_by_default() {
    let db = TestDb::new().await;
    let (_, store) = db.user("alice").await;
    store
        .create_transaction(&draft("Checking", "Shop"))
        .await
        .unwrap();
    assert!(tracked(&store, "Shop").await);
}

#[tokio::test]
async fn a_saved_transaction_makes_untracked_accounts_when_off() {
    let db = TestDb::new().await;
    let store = alice(&db, false).await;
    store
        .create_transaction(&draft("Checking", "Shop"))
        .await
        .unwrap();
    assert!(!tracked(&store, "Shop").await);
}

#[tokio::test]
async fn an_unreadable_stored_value_tracks_new_accounts() {
    let db = TestDb::new().await;
    let (user, store) = db.user("alice").await;
    sqlx::query(
        "INSERT INTO user_settings (user_id, settings) VALUES ($1, '{\"track_new_accounts\": \"no\"}')",
    )
    .bind(user.id)
    .execute(&db.pool())
    .await
    .unwrap();
    store
        .create_transaction(&draft("Checking", "Shop"))
        .await
        .unwrap();
    assert!(tracked(&store, "Shop").await);
}

#[tokio::test]
async fn existing_accounts_keep_their_flag_when_off() {
    let db = TestDb::new().await;
    let (_, store) = db.user("alice").await;
    store
        .create_transaction(&draft("Checking", "Shop"))
        .await
        .unwrap();
    store
        .save_settings(&UserSettings {
            track_new_accounts: false,
            ..UserSettings::default()
        })
        .await
        .unwrap();
    store
        .create_transaction(&draft("checking", "Cafe"))
        .await
        .unwrap();
    assert!(tracked(&store, "Checking").await);
}

#[tokio::test]
async fn an_edited_transaction_makes_untracked_accounts_when_off() {
    let db = TestDb::new().await;
    let store = alice(&db, false).await;
    let txn = store
        .create_transaction(&draft("Checking", "Shop"))
        .await
        .unwrap();
    store
        .update_transaction(txn.id, &draft("Checking", "Cafe"))
        .await
        .unwrap();
    assert!(!tracked(&store, "Cafe").await);
}

#[tokio::test]
async fn a_repeat_makes_untracked_accounts_when_off() {
    let db = TestDb::new().await;
    let store = alice(&db, false).await;
    let repeat = RepeatDraft {
        transaction: draft("Checking", "Landlord"),
        rule: Schedule {
            every: 1,
            interval: Interval::Month,
            until: None,
        },
    };
    store.create_repeat(&repeat, today()).await.unwrap();
    assert!(!tracked(&store, "Landlord").await);
}

#[tokio::test]
async fn an_import_makes_untracked_accounts_when_off() {
    let db = TestDb::new().await;
    let store = alice(&db, false).await;
    store
        .import_transactions(&batch(vec![draft("Checking", "Shop")], &[]))
        .await
        .unwrap();
    assert!(!tracked(&store, "Shop").await);
}

#[tokio::test]
async fn an_import_makes_tracked_accounts_when_on() {
    let db = TestDb::new().await;
    let store = alice(&db, true).await;
    store
        .import_transactions(&batch(vec![draft("Checking", "Shop")], &[]))
        .await
        .unwrap();
    assert!(tracked(&store, "Checking").await);
}

#[tokio::test]
async fn an_import_still_makes_its_payees_untracked_when_on() {
    let db = TestDb::new().await;
    let store = alice(&db, true).await;
    store
        .import_transactions(&batch(vec![draft("Checking", "Cafe")], &["Cafe"]))
        .await
        .unwrap();
    assert!(!tracked(&store, "Cafe").await);
}

#[tokio::test]
async fn restore_keeps_the_backups_flags_when_off() {
    let db = TestDb::new().await;
    let (_, source) = db.user("bob").await;
    source
        .create_transaction(&draft("Checking", "Shop"))
        .await
        .unwrap();
    let mut backup: Backup = source.backup().await.unwrap();
    backup.settings.track_new_accounts = false;
    let store = alice(&db, false).await;
    store.restore(&backup).await.unwrap();
    assert!(tracked(&store, "Shop").await);
}

#[tokio::test]
async fn another_users_setting_does_not_count() {
    let db = TestDb::new().await;
    alice(&db, false).await;
    let (_, bob) = db.user("bob").await;
    bob.create_transaction(&draft("Checking", "Shop"))
        .await
        .unwrap();
    assert!(tracked(&bob, "Shop").await);
}
