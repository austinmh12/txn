//! Integration tests for [`txn_core::UserStore::set_budget`] and
//! [`txn_core::UserStore::budgets`] against throwaway databases on the local
//! test server.

#![cfg(feature = "testing")]
#![expect(clippy::unwrap_used, reason = "test helpers panic on setup failure")]

use chrono::NaiveDate;
use txn_core::api::BudgetChange;
use txn_core::budgets::BudgetError;
use txn_core::testing::TestDb;
use txn_core::{
    Budget, Category, Money, START_CATEGORY, StoreError, TransactionDraft, UserStore,
    ValidationError,
};

fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn set(month: NaiveDate, cents: i64) -> BudgetChange {
    BudgetChange {
        from_month: month,
        amount: Some(Money::from_cents(cents)),
    }
}

fn remove(month: NaiveDate) -> BudgetChange {
    BudgetChange {
        from_month: month,
        amount: None,
    }
}

/// "alice" with a "Groceries" category.
async fn alice(db: &TestDb) -> (UserStore, Category) {
    let (_, store) = db.user("alice").await;
    let groceries = store.create_category("Groceries").await.unwrap();
    (store, groceries)
}

/// `(month, cents)` of every entry.
async fn entries(store: &UserStore) -> Vec<(String, NaiveDate, i64)> {
    store
        .budgets()
        .await
        .unwrap()
        .into_iter()
        .map(|b| (b.category.name, b.start_month, b.amount.cents()))
        .collect()
}

mod set_budget {
    use super::*;

    #[tokio::test]
    async fn saves_and_returns_the_entry() {
        let db = TestDb::new().await;
        let (store, groceries) = alice(&db).await;
        let saved = store
            .set_budget(groceries.id, &set(date(2026, 6, 1), 60_000))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            saved,
            Budget {
                id: saved.id,
                category: groceries,
                start_month: date(2026, 6, 1),
                amount: Money::from_cents(60_000),
            }
        );
    }

    #[tokio::test]
    async fn any_day_counts_as_its_month() {
        let db = TestDb::new().await;
        let (store, groceries) = alice(&db).await;
        store
            .set_budget(groceries.id, &set(date(2026, 6, 17), 60_000))
            .await
            .unwrap();
        assert_eq!(
            entries(&store).await,
            [("Groceries".into(), date(2026, 6, 1), 60_000)]
        );
    }

    #[tokio::test]
    async fn replaces_the_entry_of_the_same_month() {
        let db = TestDb::new().await;
        let (store, groceries) = alice(&db).await;
        store
            .set_budget(groceries.id, &set(date(2026, 6, 1), 60_000))
            .await
            .unwrap();
        store
            .set_budget(groceries.id, &set(date(2026, 6, 1), 65_000))
            .await
            .unwrap();
        assert_eq!(
            entries(&store).await,
            [("Groceries".into(), date(2026, 6, 1), 65_000)]
        );
    }

    #[tokio::test]
    async fn keeps_earlier_months_and_lists_oldest_first() {
        let db = TestDb::new().await;
        let (store, groceries) = alice(&db).await;
        store
            .set_budget(groceries.id, &set(date(2026, 6, 1), 60_000))
            .await
            .unwrap();
        store
            .set_budget(groceries.id, &set(date(2026, 1, 1), 50_000))
            .await
            .unwrap();
        store
            .set_budget(groceries.id, &set(date(2026, 10, 1), 0))
            .await
            .unwrap();
        assert_eq!(
            entries(&store).await,
            [
                ("Groceries".into(), date(2026, 1, 1), 50_000),
                ("Groceries".into(), date(2026, 6, 1), 60_000),
                ("Groceries".into(), date(2026, 10, 1), 0),
            ]
        );
    }

    #[tokio::test]
    async fn none_removes_exactly_that_month() {
        let db = TestDb::new().await;
        let (store, groceries) = alice(&db).await;
        store
            .set_budget(groceries.id, &set(date(2026, 1, 1), 50_000))
            .await
            .unwrap();
        store
            .set_budget(groceries.id, &set(date(2026, 6, 1), 60_000))
            .await
            .unwrap();
        let removed = store
            .set_budget(groceries.id, &remove(date(2026, 6, 1)))
            .await
            .unwrap();
        assert_eq!(
            (removed, entries(&store).await),
            (None, vec![("Groceries".into(), date(2026, 1, 1), 50_000)])
        );
    }

    #[tokio::test]
    async fn removing_a_missing_entry_is_not_found() {
        let db = TestDb::new().await;
        let (store, groceries) = alice(&db).await;
        let error = store
            .set_budget(groceries.id, &remove(date(2026, 6, 1)))
            .await
            .unwrap_err();
        assert!(
            matches!(error, StoreError::NotFound { kind: "budget", .. }),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn start_is_refused() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        let start = store
            .categories()
            .await
            .unwrap()
            .into_iter()
            .find(|c| c.name == START_CATEGORY)
            .unwrap();
        let error = store
            .set_budget(start.id, &set(date(2026, 6, 1), 100))
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                StoreError::Validation(ValidationError::Budget(BudgetError::StartCategory))
            ),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn other_may_have_a_budget() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        let other = store.other_category().await.unwrap();
        assert!(
            store
                .set_budget(other.id, &set(date(2026, 6, 1), 100))
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn negative_is_refused() {
        let db = TestDb::new().await;
        let (store, groceries) = alice(&db).await;
        let error = store
            .set_budget(groceries.id, &set(date(2026, 6, 1), -1))
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                StoreError::Validation(ValidationError::Budget(BudgetError::Negative))
            ),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn another_users_category_is_not_found() {
        let db = TestDb::new().await;
        let (_, groceries) = alice(&db).await;
        let (_, bob) = db.user("bob").await;
        let error = bob
            .set_budget(groceries.id, &set(date(2026, 6, 1), 100))
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                StoreError::NotFound {
                    kind: "category",
                    ..
                }
            ),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn bumps_the_data_version() {
        let db = TestDb::new().await;
        let (store, groceries) = alice(&db).await;
        let before = store.data_version().await.unwrap();
        store
            .set_budget(groceries.id, &set(date(2026, 6, 1), 100))
            .await
            .unwrap();
        store
            .set_budget(groceries.id, &remove(date(2026, 6, 1)))
            .await
            .unwrap();
        assert_eq!(store.data_version().await.unwrap(), before + 2);
    }

    #[tokio::test]
    async fn takes_no_restore_point() {
        let db = TestDb::new().await;
        let (store, groceries) = alice(&db).await;
        store
            .set_budget(groceries.id, &set(date(2026, 6, 1), 100))
            .await
            .unwrap();
        assert_eq!(store.undo_points().await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn a_refused_change_leaves_the_version() {
        let db = TestDb::new().await;
        let (store, groceries) = alice(&db).await;
        let before = store.data_version().await.unwrap();
        let _ = store
            .set_budget(groceries.id, &remove(date(2026, 6, 1)))
            .await;
        assert_eq!(store.data_version().await.unwrap(), before);
    }
}

mod around {
    use super::*;

    #[tokio::test]
    async fn snapshot_holds_the_budgets() {
        let db = TestDb::new().await;
        let (store, groceries) = alice(&db).await;
        store
            .set_budget(groceries.id, &set(date(2026, 6, 1), 100))
            .await
            .unwrap();
        assert_eq!(
            store.snapshot().await.unwrap().budgets,
            store.budgets().await.unwrap()
        );
    }

    #[tokio::test]
    async fn deleting_the_category_deletes_its_budgets() {
        let db = TestDb::new().await;
        let (store, groceries) = alice(&db).await;
        store
            .set_budget(groceries.id, &set(date(2026, 6, 1), 100))
            .await
            .unwrap();
        store.delete_category(groceries.id).await.unwrap();
        assert_eq!(store.budgets().await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn renaming_the_category_renames_its_budgets() {
        let db = TestDb::new().await;
        let (store, groceries) = alice(&db).await;
        store
            .set_budget(groceries.id, &set(date(2026, 6, 1), 100))
            .await
            .unwrap();
        store.rename_category(groceries.id, "Food").await.unwrap();
        assert_eq!(
            entries(&store).await,
            [("Food".into(), date(2026, 6, 1), 100)]
        );
    }

    #[tokio::test]
    async fn merging_accounts_keeps_budgets() {
        let db = TestDb::new().await;
        let (store, groceries) = alice(&db).await;
        store
            .set_budget(groceries.id, &set(date(2026, 6, 1), 100))
            .await
            .unwrap();
        let draft = |to: &str| TransactionDraft {
            date: date(2026, 6, 2),
            memo: "x".into(),
            amount: Money::from_cents(100),
            category: "Groceries".into(),
            from_account: "Checking".into(),
            to_account: to.into(),
            from_cleared: false,
            to_cleared: false,
        };
        let a = store.create_transaction(&draft("Shop")).await.unwrap();
        let b = store.create_transaction(&draft("Shop 2")).await.unwrap();
        store.merge_accounts(b.to.id, a.to.id).await.unwrap();
        assert_eq!(store.budgets().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn delete_all_data_deletes_budgets_of_built_ins_too() {
        let db = TestDb::new().await;
        let (store, groceries) = alice(&db).await;
        let other = store.other_category().await.unwrap();
        store
            .set_budget(groceries.id, &set(date(2026, 6, 1), 100))
            .await
            .unwrap();
        store
            .set_budget(other.id, &set(date(2026, 6, 1), 100))
            .await
            .unwrap();
        store.reset_all().await.unwrap();
        assert_eq!(store.budgets().await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn users_see_only_their_own() {
        let db = TestDb::new().await;
        let (store, groceries) = alice(&db).await;
        let (_, bob) = db.user("bob").await;
        store
            .set_budget(groceries.id, &set(date(2026, 6, 1), 100))
            .await
            .unwrap();
        assert_eq!(bob.budgets().await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn undo_brings_budgets_back() {
        let db = TestDb::new().await;
        let (store, groceries) = alice(&db).await;
        let fun = store.create_category("Fun").await.unwrap();
        store
            .set_budget(groceries.id, &set(date(2026, 6, 1), 100))
            .await
            .unwrap();
        store
            .set_budget(fun.id, &set(date(2026, 1, 1), 2_000))
            .await
            .unwrap();
        let before = entries(&store).await;
        store.delete_category(fun.id).await.unwrap();
        let point = store.undo_points().await.unwrap().remove(0);
        store.undo(point.id).await.unwrap();
        assert_eq!(entries(&store).await, before);
    }
}
