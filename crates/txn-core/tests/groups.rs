//! Integration tests for category groups in the store
//! ([`txn_core::UserStore::set_category_group`] and friends) against
//! throwaway databases on the local test server.

#![cfg(feature = "testing")]
#![expect(clippy::unwrap_used, reason = "test helpers panic on setup failure")]

use chrono::NaiveDate;
use txn_core::api::{BudgetChange, CategoryGroupChange};
use txn_core::testing::TestDb;
use txn_core::{
    Category, CategoryGroupId, Money, OTHER_CATEGORY, START_CATEGORY, StoreError, UserStore,
};

fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn into(group: &str) -> CategoryGroupChange {
    CategoryGroupChange {
        group: Some(group.into()),
    }
}

fn set(month: NaiveDate, cents: i64) -> BudgetChange {
    BudgetChange {
        from_month: month,
        amount: Some(Money::from_cents(cents)),
    }
}

/// "alice" with "Groceries" and "Dining".
async fn alice(db: &TestDb) -> (UserStore, Category, Category) {
    let (_, store) = db.user("alice").await;
    let groceries = store.create_category("Groceries").await.unwrap();
    let dining = store.create_category("Dining").await.unwrap();
    (store, groceries, dining)
}

async fn builtin(store: &UserStore, name: &str) -> Category {
    store
        .categories()
        .await
        .unwrap()
        .into_iter()
        .find(|c| c.name == name)
        .unwrap()
}

/// `(group, member names)` of every group.
async fn groups(store: &UserStore) -> Vec<(String, Vec<String>)> {
    let categories = store.categories().await.unwrap();
    let name = |id| {
        categories
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.name.clone())
            .unwrap()
    };
    store
        .category_groups()
        .await
        .unwrap()
        .into_iter()
        .map(|g| (g.name, g.categories.into_iter().map(name).collect()))
        .collect()
}

mod set_category_group {
    use super::*;

    #[tokio::test]
    async fn a_new_name_makes_the_group() {
        let db = TestDb::new().await;
        let (store, groceries, _) = alice(&db).await;
        let group = store
            .set_category_group(groceries.id, &into(" Food "))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (group.name, group.categories),
            ("Food".into(), vec![groceries.id])
        );
    }

    #[tokio::test]
    async fn an_existing_name_joins_it_ignoring_case() {
        let db = TestDb::new().await;
        let (store, groceries, dining) = alice(&db).await;
        store
            .set_category_group(groceries.id, &into("Food"))
            .await
            .unwrap();
        store
            .set_category_group(dining.id, &into("FOOD"))
            .await
            .unwrap();
        assert_eq!(
            groups(&store).await,
            [("Food".into(), vec!["Dining".into(), "Groceries".into()])]
        );
    }

    #[tokio::test]
    async fn moving_leaves_the_old_group() {
        let db = TestDb::new().await;
        let (store, groceries, _) = alice(&db).await;
        store
            .set_category_group(groceries.id, &into("Food"))
            .await
            .unwrap();
        store
            .set_category_group(groceries.id, &into("Home"))
            .await
            .unwrap();
        assert_eq!(
            groups(&store).await,
            [
                ("Food".into(), Vec::<String>::new()),
                ("Home".into(), vec!["Groceries".into()])
            ]
        );
    }

    #[tokio::test]
    async fn none_takes_it_out() {
        let db = TestDb::new().await;
        let (store, groceries, _) = alice(&db).await;
        store
            .set_category_group(groceries.id, &into("Food"))
            .await
            .unwrap();
        let now = store
            .set_category_group(groceries.id, &CategoryGroupChange { group: None })
            .await
            .unwrap();
        assert_eq!(
            (now, groups(&store).await),
            (None, vec![("Food".into(), Vec::<String>::new())])
        );
    }

    #[tokio::test]
    async fn the_built_ins_may_join_and_stay_protected() {
        let db = TestDb::new().await;
        let (store, _, _) = alice(&db).await;
        let other = builtin(&store, OTHER_CATEGORY).await;
        let start = builtin(&store, START_CATEGORY).await;
        store
            .set_category_group(other.id, &into("Misc"))
            .await
            .unwrap();
        store
            .set_category_group(start.id, &into("Misc"))
            .await
            .unwrap();
        let rename = store.rename_category(other.id, "Else").await;
        assert_eq!(
            (
                groups(&store).await.len(),
                matches!(rename, Err(StoreError::ProtectedCategory))
            ),
            (1, true)
        );
    }

    #[tokio::test]
    async fn another_users_category_is_not_found() {
        let db = TestDb::new().await;
        let (_, groceries, _) = alice(&db).await;
        let (_, bob) = db.user("bob").await;
        let result = bob.set_category_group(groceries.id, &into("Food")).await;
        assert!(matches!(result, Err(StoreError::NotFound { .. })));
    }

    #[tokio::test]
    async fn bumps_the_data_version() {
        let db = TestDb::new().await;
        let (store, groceries, _) = alice(&db).await;
        let before = store.data_version().await.unwrap();
        store
            .set_category_group(groceries.id, &into("Food"))
            .await
            .unwrap();
        assert_eq!(store.data_version().await.unwrap(), before + 1);
    }

    #[tokio::test]
    async fn deleting_the_category_drops_it_from_the_group() {
        let db = TestDb::new().await;
        let (store, groceries, _) = alice(&db).await;
        store
            .set_category_group(groceries.id, &into("Food"))
            .await
            .unwrap();
        store.delete_category(groceries.id).await.unwrap();
        assert_eq!(
            groups(&store).await,
            [("Food".into(), Vec::<String>::new())]
        );
    }
}

mod rename_and_delete {
    use super::*;

    async fn food(store: &UserStore, category: &Category) -> CategoryGroupId {
        store
            .set_category_group(category.id, &into("Food"))
            .await
            .unwrap()
            .unwrap()
            .id
    }

    #[tokio::test]
    async fn rename_keeps_the_members() {
        let db = TestDb::new().await;
        let (store, groceries, _) = alice(&db).await;
        let id = food(&store, &groceries).await;
        let renamed = store.rename_category_group(id, "Eating").await.unwrap();
        assert_eq!(
            (renamed.name, renamed.categories),
            ("Eating".into(), vec![groceries.id])
        );
    }

    #[tokio::test]
    async fn rename_to_a_taken_name_is_a_duplicate() {
        let db = TestDb::new().await;
        let (store, groceries, dining) = alice(&db).await;
        let id = food(&store, &groceries).await;
        store
            .set_category_group(dining.id, &into("Out"))
            .await
            .unwrap();
        let result = store.rename_category_group(id, "out").await;
        assert!(matches!(result, Err(StoreError::Duplicate { .. })));
    }

    #[tokio::test]
    async fn rename_to_blank_is_refused() {
        let db = TestDb::new().await;
        let (store, groceries, _) = alice(&db).await;
        let id = food(&store, &groceries).await;
        let result = store.rename_category_group(id, "  ").await;
        assert!(matches!(result, Err(StoreError::Validation(_))));
    }

    #[tokio::test]
    async fn delete_leaves_the_categories_and_drops_the_budget() {
        let db = TestDb::new().await;
        let (store, groceries, _) = alice(&db).await;
        let id = food(&store, &groceries).await;
        store
            .set_group_budget(id, &set(date(2026, 6, 1), 500))
            .await
            .unwrap();
        let deleted = store.delete_category_group(id).await.unwrap();
        assert_eq!(
            (
                deleted.name,
                store.category_groups().await.unwrap().len(),
                store.group_budgets().await.unwrap().len(),
                store.categories().await.unwrap().len()
            ),
            ("Food".into(), 0, 0, 4)
        );
    }

    #[tokio::test]
    async fn another_users_group_is_not_found() {
        let db = TestDb::new().await;
        let (store, groceries, _) = alice(&db).await;
        let id = food(&store, &groceries).await;
        let (_, bob) = db.user("bob").await;
        assert!(matches!(
            (
                bob.rename_category_group(id, "Mine").await,
                bob.delete_category_group(id).await
            ),
            (
                Err(StoreError::NotFound { .. }),
                Err(StoreError::NotFound { .. })
            )
        ));
    }
}

mod budgets {
    use super::*;

    #[tokio::test]
    async fn saves_on_the_first_and_replaces() {
        let db = TestDb::new().await;
        let (store, groceries, _) = alice(&db).await;
        let id = store
            .set_category_group(groceries.id, &into("Food"))
            .await
            .unwrap()
            .unwrap()
            .id;
        store
            .set_group_budget(id, &set(date(2026, 6, 15), 500))
            .await
            .unwrap();
        store
            .set_group_budget(id, &set(date(2026, 6, 1), 700))
            .await
            .unwrap();
        let entries: Vec<(NaiveDate, i64)> = store
            .group_budgets()
            .await
            .unwrap()
            .into_iter()
            .map(|b| (b.start_month, b.amount.cents()))
            .collect();
        assert_eq!(entries, [(date(2026, 6, 1), 700)]);
    }

    #[tokio::test]
    async fn removing_a_missing_entry_is_not_found() {
        let db = TestDb::new().await;
        let (store, groceries, _) = alice(&db).await;
        let id = store
            .set_category_group(groceries.id, &into("Food"))
            .await
            .unwrap()
            .unwrap()
            .id;
        let result = store
            .set_group_budget(
                id,
                &BudgetChange {
                    from_month: date(2026, 6, 1),
                    amount: None,
                },
            )
            .await;
        assert!(matches!(result, Err(StoreError::NotFound { .. })));
    }

    #[tokio::test]
    async fn negative_is_refused() {
        let db = TestDb::new().await;
        let (store, groceries, _) = alice(&db).await;
        let id = store
            .set_category_group(groceries.id, &into("Food"))
            .await
            .unwrap()
            .unwrap()
            .id;
        let result = store.set_group_budget(id, &set(date(2026, 6, 1), -1)).await;
        assert!(matches!(result, Err(StoreError::Validation(_))));
    }

    #[tokio::test]
    async fn the_snapshot_carries_groups_and_their_budgets() {
        let db = TestDb::new().await;
        let (store, groceries, _) = alice(&db).await;
        let id = store
            .set_category_group(groceries.id, &into("Food"))
            .await
            .unwrap()
            .unwrap()
            .id;
        store
            .set_group_budget(id, &set(date(2026, 6, 1), 500))
            .await
            .unwrap();
        let snapshot = store.snapshot().await.unwrap();
        assert_eq!(
            (snapshot.category_groups.len(), snapshot.group_budgets.len()),
            (1, 1)
        );
    }
}

mod data {
    use super::*;

    #[tokio::test]
    async fn delete_all_data_removes_groups_of_the_built_ins_too() {
        let db = TestDb::new().await;
        let (store, _, _) = alice(&db).await;
        let other = builtin(&store, OTHER_CATEGORY).await;
        store
            .set_category_group(other.id, &into("Misc"))
            .await
            .unwrap();
        store.reset_all().await.unwrap();
        assert_eq!(store.category_groups().await.unwrap(), Vec::new());
    }

    #[tokio::test]
    async fn undo_brings_groups_back() {
        let db = TestDb::new().await;
        let (store, groceries, dining) = alice(&db).await;
        store
            .set_category_group(groceries.id, &into("Food"))
            .await
            .unwrap();
        store
            .set_category_group(dining.id, &into("Food"))
            .await
            .unwrap();
        store.delete_category(dining.id).await.unwrap();
        let point = store.undo_points().await.unwrap()[0].id;
        store.undo(point).await.unwrap();
        assert_eq!(
            groups(&store).await,
            [("Food".into(), vec!["Dining".into(), "Groceries".into()])]
        );
    }

    #[tokio::test]
    async fn backup_round_trips_groups_into_another_user() {
        let db = TestDb::new().await;
        let (store, groceries, _) = alice(&db).await;
        let other = builtin(&store, OTHER_CATEGORY).await;
        let id = store
            .set_category_group(groceries.id, &into("Food"))
            .await
            .unwrap()
            .unwrap()
            .id;
        store
            .set_category_group(other.id, &into("Food"))
            .await
            .unwrap();
        store
            .set_group_budget(id, &set(date(2026, 6, 1), 500))
            .await
            .unwrap();
        let backup = store.backup().await.unwrap();
        let (_, bob) = db.user("bob").await;
        bob.restore(&backup).await.unwrap();
        let restored = bob.backup().await.unwrap();
        assert_eq!(
            (restored.category_groups, restored.group_budgets),
            (backup.category_groups, backup.group_budgets)
        );
    }
}
