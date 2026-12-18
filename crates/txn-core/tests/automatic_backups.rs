//! Integration tests for automatic backups:
//! [`txn_core::Store::take_automatic_backups`],
//! [`txn_core::UserStore::take_automatic_backup`],
//! [`txn_core::UserStore::automatic_backups`] and
//! [`txn_core::UserStore::automatic_backup`], against throwaway databases on
//! the local test server.

#![cfg(feature = "testing")]
#![expect(clippy::unwrap_used, reason = "test helpers panic on setup failure")]

use chrono::{DateTime, Duration, NaiveDate, Utc};
use txn_core::auto_backup::{AUTO_BACKUPS_KEPT, AutoBackupId};
use txn_core::testing::TestDb;
use txn_core::{Money, StoreError, TransactionDraft, UserStore};

fn at(text: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(text)
        .unwrap()
        .with_timezone(&Utc)
}

fn noon() -> DateTime<Utc> {
    at("2026-12-18T12:00:00Z")
}

async fn add_transaction(store: &UserStore, memo: &str) {
    store
        .create_transaction(&TransactionDraft {
            date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
            memo: memo.into(),
            amount: Money::from_cents(1_000),
            category: "Food".into(),
            from_account: "Checking".into(),
            to_account: "Shop".into(),
            from_cleared: false,
            to_cleared: false,
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn takes_one_with_the_users_data() {
    let db = TestDb::new().await;
    let (_, alice) = db.user("alice").await;
    add_transaction(&alice, "Lunch").await;

    let taken = alice.take_automatic_backup(noon()).await.unwrap().unwrap();

    let backup = alice.automatic_backup(taken.id).await.unwrap();
    let mut now = alice.backup().await.unwrap();
    now.created_at = backup.created_at;
    assert_eq!(
        (backup, taken.created_at, taken.counts.transactions),
        (now, noon(), 1)
    );
}

#[tokio::test]
async fn takes_only_one_per_utc_day() {
    let db = TestDb::new().await;
    let (_, alice) = db.user("alice").await;
    alice.take_automatic_backup(noon()).await.unwrap();

    let again = alice
        .take_automatic_backup(at("2026-12-18T23:59:00Z"))
        .await
        .unwrap();
    let next_day = alice
        .take_automatic_backup(at("2026-12-19T00:01:00Z"))
        .await
        .unwrap();

    assert_eq!((again.is_none(), next_day.is_some()), (true, true));
}

#[tokio::test]
async fn lists_newest_first_and_keeps_the_last_14() {
    let db = TestDb::new().await;
    let (_, alice) = db.user("alice").await;
    for day in 0..20 {
        alice
            .take_automatic_backup(noon() + Duration::days(day))
            .await
            .unwrap();
    }

    let listed = alice.automatic_backups().await.unwrap();

    let days: Vec<_> = listed.iter().map(|b| b.created_at).collect();
    let expected: Vec<_> = (6..20)
        .rev()
        .map(|day| noon() + Duration::days(day))
        .collect();
    assert_eq!((listed.len(), days), (AUTO_BACKUPS_KEPT, expected));
}

#[tokio::test]
async fn does_not_move_the_data_version() {
    let db = TestDb::new().await;
    let (_, alice) = db.user("alice").await;
    add_transaction(&alice, "Lunch").await;
    let before = alice.versions().await.unwrap();

    alice.take_automatic_backup(noon()).await.unwrap();

    assert_eq!(alice.versions().await.unwrap(), before);
}

#[tokio::test]
async fn store_takes_one_for_every_due_user() {
    let db = TestDb::new().await;
    let (_, alice) = db.user("alice").await;
    let (_, bob) = db.user("bob").await;
    alice.take_automatic_backup(noon()).await.unwrap();

    let run = db.store().take_automatic_backups(noon()).await.unwrap();

    assert_eq!(
        (
            run.taken,
            run.failed.len(),
            alice.automatic_backups().await.unwrap().len(),
            bob.automatic_backups().await.unwrap().len()
        ),
        (1, 0, 1, 1)
    );
}

#[tokio::test]
async fn store_run_twice_a_day_takes_nothing_more() {
    let db = TestDb::new().await;
    db.user("alice").await;
    db.store().take_automatic_backups(noon()).await.unwrap();

    let run = db
        .store()
        .take_automatic_backups(noon() + Duration::hours(1))
        .await
        .unwrap();

    assert_eq!(run.taken, 0);
}

#[tokio::test]
async fn each_user_sees_only_their_own() {
    let db = TestDb::new().await;
    let (_, alice) = db.user("alice").await;
    let (_, bob) = db.user("bob").await;
    let taken = alice.take_automatic_backup(noon()).await.unwrap().unwrap();

    let listed = bob.automatic_backups().await.unwrap();
    let read = bob.automatic_backup(taken.id).await;

    assert!(listed.is_empty());
    assert!(matches!(
        read,
        Err(StoreError::NotFound {
            kind: "automatic backup",
            ..
        })
    ));
}

#[tokio::test]
async fn a_missing_one_is_not_found() {
    let db = TestDb::new().await;
    let (_, alice) = db.user("alice").await;

    let read = alice.automatic_backup(AutoBackupId(999)).await;

    assert!(matches!(read, Err(StoreError::NotFound { .. })));
}

#[tokio::test]
async fn restoring_one_brings_the_data_back_and_keeps_the_list() {
    let db = TestDb::new().await;
    let (_, alice) = db.user("alice").await;
    add_transaction(&alice, "Lunch").await;
    let taken = alice.take_automatic_backup(noon()).await.unwrap().unwrap();
    alice.reset_all().await.unwrap();

    let backup = alice.automatic_backup(taken.id).await.unwrap();
    alice.restore(&backup).await.unwrap();

    let memos: Vec<_> = alice
        .transactions()
        .await
        .unwrap()
        .into_iter()
        .map(|t| t.memo)
        .collect();
    assert_eq!(
        (memos, alice.automatic_backups().await.unwrap().len()),
        (vec!["Lunch".to_owned()], 1)
    );
}

#[tokio::test]
async fn deleting_the_user_deletes_them() {
    let db = TestDb::new().await;
    let (_, alice) = db.user("alice").await;
    alice.take_automatic_backup(noon()).await.unwrap();

    db.store().delete_user("alice").await.unwrap();

    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM automatic_backups")
        .fetch_one(&db.pool())
        .await
        .unwrap();
    assert_eq!(left, 0);
}
