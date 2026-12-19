//! Integration tests for repeat suggestions:
//! [`txn_core::UserStore::accept_suggestion`],
//! [`txn_core::UserStore::dismiss_suggestion`] and the snapshot's
//! `dismissed_suggestions`, against throwaway databases on the local test
//! server.

#![cfg(feature = "testing")]
#![expect(clippy::unwrap_used, reason = "test helpers panic on setup failure")]

use chrono::NaiveDate;
use txn_core::testing::TestDb;
use txn_core::{
    Money, RepeatSuggestion, StoreError, SuggestionKey, TransactionDraft, UserStore,
    ValidationError,
};

fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn today() -> NaiveDate {
    date(2026, 12, 10)
}

fn rent(date: NaiveDate) -> TransactionDraft {
    TransactionDraft {
        date,
        memo: "Rent".into(),
        amount: Money::from_cents(120_000),
        category: "Housing".into(),
        from_account: "Checking".into(),
        to_account: "Landlord".into(),
        from_cleared: false,
        to_cleared: false,
    }
}

/// "alice" with rent paid on the 1st of October, November and December.
async fn alice(db: &TestDb) -> UserStore {
    let (_, store) = db.user("alice").await;
    for month in [10, 11, 12] {
        store
            .create_transaction(&rent(date(2026, month, 1)))
            .await
            .unwrap();
    }
    store
}

async fn suggestions(store: &UserStore) -> Vec<RepeatSuggestion> {
    store.snapshot().await.unwrap().repeat_suggestions(today())
}

#[tokio::test]
async fn the_snapshot_suggests_monthly_rent() {
    let db = TestDb::new().await;
    let store = alice(&db).await;
    let found = suggestions(&store).await;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].memo, "Rent");
    assert_eq!(found[0].months(), 3);
}

#[tokio::test]
async fn accepting_attaches_the_past_and_adds_the_rest() {
    let db = TestDb::new().await;
    let store = alice(&db).await;
    let suggestion = suggestions(&store).await.remove(0);
    let (repeat, attached, created) = store
        .accept_suggestion(&suggestion.accept(), today())
        .await
        .unwrap();
    assert_eq!(repeat.start, date(2026, 10, 1));
    assert_eq!(attached, 3);
    // Jan 1 through Dec 1, 2027 (the horizon is Dec 10, 2027).
    assert_eq!(created, 12);
    let snapshot = store.snapshot().await.unwrap();
    let in_repeat = snapshot
        .transactions
        .iter()
        .filter(|t| t.repeat == Some(repeat.id))
        .count();
    assert_eq!(in_repeat, 15);
    assert_eq!(snapshot.transactions.len(), 15, "no duplicates of the past");
    assert_eq!(
        snapshot.repeat_suggestions(today()),
        [] as [txn_core::RepeatSuggestion; 0]
    );
}

#[tokio::test]
async fn accepting_twice_is_not_found() {
    let db = TestDb::new().await;
    let store = alice(&db).await;
    let accept = suggestions(&store).await.remove(0).accept();
    store.accept_suggestion(&accept, today()).await.unwrap();
    let error = store.accept_suggestion(&accept, today()).await.unwrap_err();
    assert!(
        matches!(
            error,
            StoreError::NotFound {
                kind: "transaction",
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(store.repeats().await.unwrap().len(), 1, "nothing saved");
}

#[tokio::test]
async fn another_users_transactions_are_not_found() {
    let db = TestDb::new().await;
    let alice = alice(&db).await;
    let accept = suggestions(&alice).await.remove(0).accept();
    let (_, bob) = db.user("bob").await;
    let error = bob.accept_suggestion(&accept, today()).await.unwrap_err();
    assert!(matches!(error, StoreError::NotFound { .. }), "{error:?}");
    assert_eq!(bob.repeats().await.unwrap(), [] as [txn_core::Repeat; 0]);
}

#[tokio::test]
async fn accepting_needs_a_transaction() {
    let db = TestDb::new().await;
    let store = alice(&db).await;
    let mut accept = suggestions(&store).await.remove(0).accept();
    accept.transactions.clear();
    let error = store.accept_suggestion(&accept, today()).await.unwrap_err();
    assert!(
        matches!(error, StoreError::Validation(ValidationError::Blank(_))),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_dismissed_suggestion_does_not_come_back() {
    let db = TestDb::new().await;
    let store = alice(&db).await;
    let key = suggestions(&store).await[0].key();
    let before = store.data_version().await.unwrap();
    store.dismiss_suggestion(&key).await.unwrap();
    assert!(store.data_version().await.unwrap() > before);
    assert_eq!(
        suggestions(&store).await,
        [] as [txn_core::RepeatSuggestion; 0]
    );
    // Dismissing again is fine.
    store.dismiss_suggestion(&key).await.unwrap();
    assert_eq!(store.dismissed_suggestions().await.unwrap(), [key]);
}

#[tokio::test]
async fn dismissals_are_keyed_ignoring_case() {
    let db = TestDb::new().await;
    let store = alice(&db).await;
    let key = SuggestionKey {
        memo: "  RENT ".into(),
        amount: Money::from_cents(120_000),
    };
    let saved = store.dismiss_suggestion(&key).await.unwrap();
    assert_eq!(saved.memo, "rent");
    assert_eq!(
        suggestions(&store).await,
        [] as [txn_core::RepeatSuggestion; 0]
    );
}

#[tokio::test]
async fn a_blank_dismissal_is_refused() {
    let db = TestDb::new().await;
    let store = alice(&db).await;
    let key = SuggestionKey {
        memo: " ".into(),
        amount: Money::from_cents(1),
    };
    let error = store.dismiss_suggestion(&key).await.unwrap_err();
    assert!(matches!(error, StoreError::Validation(_)), "{error:?}");
}

#[tokio::test]
async fn dismissals_are_per_user() {
    let db = TestDb::new().await;
    let alice = alice(&db).await;
    let (_, bob) = db.user("bob").await;
    for month in [10, 11, 12] {
        bob.create_transaction(&rent(date(2026, month, 1)))
            .await
            .unwrap();
    }
    let key = suggestions(&alice).await[0].key();
    alice.dismiss_suggestion(&key).await.unwrap();
    assert_eq!(suggestions(&bob).await.len(), 1);
}

#[tokio::test]
async fn deleting_all_data_forgets_dismissals() {
    let db = TestDb::new().await;
    let store = alice(&db).await;
    let key = suggestions(&store).await[0].key();
    store.dismiss_suggestion(&key).await.unwrap();
    store.reset_all().await.unwrap();
    assert_eq!(
        store.dismissed_suggestions().await.unwrap(),
        [] as [txn_core::SuggestionKey; 0]
    );
}
