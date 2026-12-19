//! Integration tests for [`txn_core::UserStore::set_low_balance_limit`] and
//! [`txn_core::UserStore::low_balance_limits`] against throwaway databases
//! on the local test server.

#![cfg(feature = "testing")]
#![expect(clippy::unwrap_used, reason = "test helpers panic on setup failure")]

use chrono::NaiveDate;
use txn_core::api::LowBalanceChange;
use txn_core::testing::TestDb;
use txn_core::{
    Account, AccountId, LowBalanceLimit, Money, StoreError, TransactionDraft, UserStore,
};

fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn set(cents: i64) -> LowBalanceChange {
    LowBalanceChange {
        limit: Some(Money::from_cents(cents)),
    }
}

const REMOVE: LowBalanceChange = LowBalanceChange { limit: None };

fn draft(to: &str) -> TransactionDraft {
    TransactionDraft {
        date: date(2026, 12, 1),
        memo: "x".into(),
        amount: Money::from_cents(100),
        category: String::new(),
        from_account: "Checking".into(),
        to_account: to.into(),
        from_cleared: false,
        to_cleared: false,
    }
}

/// "alice" with a "Checking" account (and a "Shop" payee).
async fn alice(db: &TestDb) -> (UserStore, Account) {
    let (_, store) = db.user("alice").await;
    let txn = store.create_transaction(&draft("Shop")).await.unwrap();
    (store, txn.from)
}

/// `(account id, cents)` of every limit.
async fn limits(store: &UserStore) -> Vec<(AccountId, i64)> {
    store
        .low_balance_limits()
        .await
        .unwrap()
        .into_iter()
        .map(|l| (l.account, l.limit.cents()))
        .collect()
}

#[tokio::test]
async fn saves_and_returns_the_limit() {
    let db = TestDb::new().await;
    let (store, checking) = alice(&db).await;
    let saved = store
        .set_low_balance_limit(checking.id, &set(10_000))
        .await
        .unwrap();
    assert_eq!(
        saved,
        Some(LowBalanceLimit {
            account: checking.id,
            limit: Money::from_cents(10_000),
        })
    );
}

#[tokio::test]
async fn replaces_the_limit() {
    let db = TestDb::new().await;
    let (store, checking) = alice(&db).await;
    store
        .set_low_balance_limit(checking.id, &set(10_000))
        .await
        .unwrap();
    store
        .set_low_balance_limit(checking.id, &set(-500))
        .await
        .unwrap();
    assert_eq!(limits(&store).await, [(checking.id, -500)]);
}

#[tokio::test]
async fn none_removes_the_limit() {
    let db = TestDb::new().await;
    let (store, checking) = alice(&db).await;
    store
        .set_low_balance_limit(checking.id, &set(10_000))
        .await
        .unwrap();
    let saved = store
        .set_low_balance_limit(checking.id, &REMOVE)
        .await
        .unwrap();
    assert_eq!((saved, limits(&store).await), (None, Vec::new()));
}

#[tokio::test]
async fn removing_a_missing_limit_is_fine() {
    let db = TestDb::new().await;
    let (store, checking) = alice(&db).await;
    assert_eq!(
        store
            .set_low_balance_limit(checking.id, &REMOVE)
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn lists_by_account_name() {
    let db = TestDb::new().await;
    let (store, checking) = alice(&db).await;
    let accounts = store.accounts().await.unwrap();
    let shop = accounts.iter().find(|a| a.name == "Shop").unwrap();
    store.set_low_balance_limit(shop.id, &set(1)).await.unwrap();
    store
        .set_low_balance_limit(checking.id, &set(2))
        .await
        .unwrap();
    assert_eq!(limits(&store).await, [(checking.id, 2), (shop.id, 1)]);
}

#[tokio::test]
async fn missing_account_is_not_found() {
    let db = TestDb::new().await;
    let (store, _) = alice(&db).await;
    let result = store.set_low_balance_limit(AccountId(9_999), &set(1)).await;
    assert!(matches!(
        result,
        Err(StoreError::NotFound {
            kind: "account",
            ..
        })
    ));
}

#[tokio::test]
async fn another_users_account_is_not_found() {
    let db = TestDb::new().await;
    let (_, checking) = alice(&db).await;
    let (_, bob) = db.user("bob").await;
    let result = bob.set_low_balance_limit(checking.id, &set(1)).await;
    assert!(matches!(result, Err(StoreError::NotFound { .. })));
}

#[tokio::test]
async fn users_see_only_their_own() {
    let db = TestDb::new().await;
    let (store, checking) = alice(&db).await;
    let (_, bob) = db.user("bob").await;
    store
        .set_low_balance_limit(checking.id, &set(1))
        .await
        .unwrap();
    assert_eq!(limits(&bob).await, Vec::new());
}

#[tokio::test]
async fn bumps_the_data_version() {
    let db = TestDb::new().await;
    let (store, checking) = alice(&db).await;
    let before = store.data_version().await.unwrap();
    store
        .set_low_balance_limit(checking.id, &set(1))
        .await
        .unwrap();
    store
        .set_low_balance_limit(checking.id, &REMOVE)
        .await
        .unwrap();
    assert_eq!(store.data_version().await.unwrap(), before + 2);
}

#[tokio::test]
async fn takes_no_restore_point() {
    let db = TestDb::new().await;
    let (store, checking) = alice(&db).await;
    store
        .set_low_balance_limit(checking.id, &set(1))
        .await
        .unwrap();
    assert_eq!(store.undo_points().await.unwrap(), Vec::new());
}

#[tokio::test]
async fn snapshot_holds_the_limits() {
    let db = TestDb::new().await;
    let (store, checking) = alice(&db).await;
    store
        .set_low_balance_limit(checking.id, &set(1))
        .await
        .unwrap();
    let snapshot = store.snapshot().await.unwrap();
    assert_eq!(
        snapshot.low_balance_limits,
        [LowBalanceLimit {
            account: checking.id,
            limit: Money::from_cents(1),
        }]
    );
}

#[tokio::test]
async fn delete_all_data_deletes_the_limits() {
    let db = TestDb::new().await;
    let (store, checking) = alice(&db).await;
    store
        .set_low_balance_limit(checking.id, &set(1))
        .await
        .unwrap();
    store.reset_all().await.unwrap();
    assert_eq!(limits(&store).await, Vec::new());
}

mod merge {
    use super::*;

    async fn two_shops(store: &UserStore) -> (AccountId, AccountId) {
        let a = store.create_transaction(&draft("Shop 2")).await.unwrap();
        let shop = store
            .accounts()
            .await
            .unwrap()
            .into_iter()
            .find(|a| a.name == "Shop")
            .unwrap();
        (a.to.id, shop.id)
    }

    #[tokio::test]
    async fn the_kept_account_takes_over_the_limit() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        let (from, into) = two_shops(&store).await;
        store.set_low_balance_limit(from, &set(7)).await.unwrap();
        store.merge_accounts(from, into).await.unwrap();
        assert_eq!(limits(&store).await, [(into, 7)]);
    }

    #[tokio::test]
    async fn the_kept_account_keeps_its_own_limit() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        let (from, into) = two_shops(&store).await;
        store.set_low_balance_limit(from, &set(7)).await.unwrap();
        store.set_low_balance_limit(into, &set(3)).await.unwrap();
        store.merge_accounts(from, into).await.unwrap();
        assert_eq!(limits(&store).await, [(into, 3)]);
    }

    #[tokio::test]
    async fn undo_brings_the_limit_back() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        let (from, into) = two_shops(&store).await;
        store.set_low_balance_limit(from, &set(7)).await.unwrap();
        store.merge_accounts(from, into).await.unwrap();
        let point = store.undo_points().await.unwrap().remove(0);
        store.undo(point.id).await.unwrap();
        let names: Vec<_> = store
            .low_balance_limits()
            .await
            .unwrap()
            .into_iter()
            .map(|l| l.limit.cents())
            .collect();
        assert_eq!(names, [7]);
    }
}
