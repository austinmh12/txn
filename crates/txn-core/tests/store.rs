//! Integration tests for [`txn_core::UserStore`] (one user's data) against a
//! real Postgres.
//!
//! Each test gets a throwaway, migrated database on the local test server
//! (`testing::TEST_DATABASE_URL`) via [`TestDb`]; the database is dropped when
//! the test ends.

#![cfg(feature = "testing")]
#![expect(clippy::unwrap_used, reason = "test helpers panic on setup failure")]

use chrono::NaiveDate;
use txn_core::testing::TestDb;
use txn_core::{
    BillDraft, CategoryId, Money, OTHER_CATEGORY, START_CATEGORY, StoreError, TransactionDraft,
    UserStore, ValidationError,
};

/// The data of a new user "alice" in `db`.
async fn alice(db: &TestDb) -> UserStore {
    db.user("alice").await.1
}

fn date(d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, d).unwrap()
}

fn draft(category: &str, from: &str, to: &str) -> TransactionDraft {
    TransactionDraft {
        date: date(24),
        memo: "Nat Grid".into(),
        amount: Money::from_cents(20_082),
        category: category.into(),
        from_account: from.into(),
        to_account: to.into(),
        from_cleared: false,
        to_cleared: false,
    }
}

fn bill(category: &str) -> BillDraft {
    BillDraft {
        memo: "Spotify".into(),
        amount: Money::from_cents(2199),
        category: category.into(),
        from_account: Some("Empower Checking".into()),
        to_account: None,
    }
}

async fn store_with_category(db: &TestDb, name: &str) -> (UserStore, CategoryId) {
    let store = alice(db).await;
    let category = store.create_category(name).await.unwrap();
    (store, category.id)
}

async fn category_names(store: &UserStore) -> Vec<String> {
    store
        .categories()
        .await
        .unwrap()
        .into_iter()
        .map(|c| c.name)
        .collect()
}

mod categories {
    use super::*;

    async fn start_category(store: &UserStore) -> txn_core::Category {
        store
            .categories()
            .await
            .unwrap()
            .into_iter()
            .find(txn_core::Category::is_start)
            .unwrap()
    }

    #[tokio::test]
    async fn starts_with_protected_other_and_start() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let names: Vec<_> = store
            .categories()
            .await
            .unwrap()
            .into_iter()
            .map(|c| (c.name, c.is_protected))
            .collect();
        assert_eq!(
            names,
            [
                (OTHER_CATEGORY.to_owned(), true),
                (START_CATEGORY.to_owned(), true)
            ]
        );
    }

    #[tokio::test]
    async fn other_category_is_found() {
        let db = TestDb::new().await;
        let other = alice(&db).await.other_category().await.unwrap();
        assert_eq!(other.name, OTHER_CATEGORY);
    }

    #[tokio::test]
    async fn rename_rejects_start() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let start = start_category(&store).await;
        let err = store
            .rename_category(start.id, "Opening")
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::ProtectedCategory), "{err:?}");
    }

    #[tokio::test]
    async fn delete_rejects_start() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let start = start_category(&store).await;
        let err = store.delete_category(start.id).await.unwrap_err();
        assert!(matches!(err, StoreError::ProtectedCategory), "{err:?}");
    }

    #[tokio::test]
    async fn start_matches_ignoring_case() {
        let db = TestDb::new().await;
        let saved = alice(&db)
            .await
            .create_transaction(&draft("start", "Opening Balance", "Checking"))
            .await
            .unwrap();
        assert!(saved.category.is_start());
    }

    #[tokio::test]
    async fn lists_alphabetically_ignoring_case() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        for name in ["utilities", "Groceries", "Automotive"] {
            store.create_category(name).await.unwrap();
        }
        let names: Vec<_> = store
            .categories()
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(
            names,
            ["Automotive", "Groceries", "Other", "Start", "utilities"]
        );
    }

    #[tokio::test]
    async fn create_trims_name() {
        let db = TestDb::new().await;
        let created = alice(&db).await.create_category("  Gas ").await.unwrap();
        assert_eq!(created.name, "Gas");
    }

    #[tokio::test]
    async fn create_rejects_blank_name() {
        let db = TestDb::new().await;
        let err = alice(&db).await.create_category(" ").await.unwrap_err();
        assert!(
            matches!(err, StoreError::Validation(ValidationError::Blank(_))),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn create_rejects_duplicate_ignoring_case() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        store.create_category("Gas").await.unwrap();
        let err = store.create_category("GAS").await.unwrap_err();
        assert!(matches!(err, StoreError::Duplicate { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn rename_changes_name() {
        let db = TestDb::new().await;
        let (store, id) = store_with_category(&db, "Gas").await;
        let renamed = store.rename_category(id, "Fuel").await.unwrap();
        assert_eq!(renamed.name, "Fuel");
    }

    #[tokio::test]
    async fn rename_rejects_protected() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let other = store.other_category().await.unwrap();
        let err = store.rename_category(other.id, "Misc").await.unwrap_err();
        assert!(matches!(err, StoreError::ProtectedCategory), "{err:?}");
    }

    #[tokio::test]
    async fn rename_missing_is_not_found() {
        let db = TestDb::new().await;
        let err = alice(&db)
            .await
            .rename_category(CategoryId(999), "X")
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::NotFound { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn delete_rejects_protected() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let other = store.other_category().await.unwrap();
        let err = store.delete_category(other.id).await.unwrap_err();
        assert!(matches!(err, StoreError::ProtectedCategory), "{err:?}");
    }

    #[tokio::test]
    async fn delete_removes_category() {
        let db = TestDb::new().await;
        let (store, id) = store_with_category(&db, "Gas").await;
        store.delete_category(id).await.unwrap();
        let ids: Vec<_> = store
            .categories()
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.id)
            .collect();
        assert!(!ids.contains(&id));
    }

    #[tokio::test]
    async fn delete_moves_transactions_to_other() {
        let db = TestDb::new().await;
        let (store, id) = store_with_category(&db, "Utilities").await;
        store
            .create_transaction(&draft("Utilities", "Empower Checking", "Nat Grid"))
            .await
            .unwrap();
        store.delete_category(id).await.unwrap();
        let txns = store.transactions().await.unwrap();
        assert_eq!(txns[0].category.name, OTHER_CATEGORY);
    }

    #[tokio::test]
    async fn delete_moves_bills_to_other() {
        let db = TestDb::new().await;
        let (store, id) = store_with_category(&db, "Subscription").await;
        store.create_bill(&bill("Subscription")).await.unwrap();
        store.delete_category(id).await.unwrap();
        let bills = store.bills().await.unwrap();
        assert_eq!(bills[0].category.name, OTHER_CATEGORY);
    }

    #[tokio::test]
    async fn delete_reports_reassigned_transaction_count() {
        let db = TestDb::new().await;
        let (store, id) = store_with_category(&db, "Utilities").await;
        for _ in 0..2 {
            store
                .create_transaction(&draft("Utilities", "Empower Checking", "Nat Grid"))
                .await
                .unwrap();
        }
        assert_eq!(store.delete_category(id).await.unwrap(), 2);
    }
}

mod transactions {
    use super::*;

    #[tokio::test]
    async fn create_returns_saved_transaction() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let saved = store
            .create_transaction(&draft("Utilities", "Empower Checking", "Nat Grid"))
            .await
            .unwrap();
        assert_eq!(
            (
                saved.memo.as_str(),
                saved.amount,
                saved.category.name.as_str(),
                saved.from.name.as_str(),
                saved.to.name.as_str()
            ),
            (
                "Nat Grid",
                Money::from_cents(20_082),
                "Utilities",
                "Empower Checking",
                "Nat Grid"
            )
        );
    }

    #[tokio::test]
    async fn create_auto_creates_unknown_accounts() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        store
            .create_transaction(&draft("Utilities", "Empower Checking", "Nat Grid"))
            .await
            .unwrap();
        let names: Vec<_> = store
            .accounts()
            .await
            .unwrap()
            .into_iter()
            .map(|a| a.name)
            .collect();
        assert_eq!(names, ["Empower Checking", "Nat Grid"]);
    }

    #[tokio::test]
    async fn create_reuses_existing_account_ignoring_case() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        store
            .create_transaction(&draft("Utilities", "Empower Checking", "Nat Grid"))
            .await
            .unwrap();
        let second = store
            .create_transaction(&draft("Utilities", "empower checking ", "NAT GRID"))
            .await
            .unwrap();
        assert_eq!(
            (
                second.from.name.as_str(),
                store.accounts().await.unwrap().len()
            ),
            ("Empower Checking", 2)
        );
    }

    #[tokio::test]
    async fn create_rejects_invalid_draft() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let err = store
            .create_transaction(&draft("Utilities", "Checking", "checking"))
            .await
            .unwrap_err();
        assert!(
            matches!(err, StoreError::Validation(ValidationError::SameAccount)),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn create_auto_creates_unknown_category() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let saved = store
            .create_transaction(&draft(" Car Insurance ", "A", "B"))
            .await
            .unwrap();
        assert_eq!(
            (saved.category.name.as_str(), category_names(&store).await),
            (
                "Car Insurance",
                vec![
                    "Car Insurance".to_owned(),
                    OTHER_CATEGORY.to_owned(),
                    START_CATEGORY.to_owned()
                ]
            )
        );
    }

    #[tokio::test]
    async fn create_reuses_existing_category_ignoring_case() {
        let db = TestDb::new().await;
        let (store, id) = store_with_category(&db, "Groceries").await;
        let saved = store
            .create_transaction(&draft("GROCERIES", "A", "B"))
            .await
            .unwrap();
        assert_eq!(
            (saved.category.id, category_names(&store).await.len()),
            (id, 3)
        );
    }

    #[tokio::test]
    async fn blank_category_saves_as_other() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let saved = store
            .create_transaction(&draft("  ", "A", "B"))
            .await
            .unwrap();
        assert!(saved.category.is_protected);
    }

    #[tokio::test]
    async fn other_matches_ignoring_case() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let saved = store
            .create_transaction(&draft("other", "A", "B"))
            .await
            .unwrap();
        assert_eq!(saved.category.name, OTHER_CATEGORY);
    }

    #[tokio::test]
    async fn invalid_draft_creates_no_accounts() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let _ = store
            .create_transaction(&draft("Utilities", "A", "a"))
            .await;
        assert_eq!(
            store.accounts().await.unwrap(),
            [] as [txn_core::Account; 0]
        );
    }

    #[tokio::test]
    async fn failed_save_creates_no_accounts_or_categories() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let _ = store
            .update_transaction(txn_core::TransactionId(999), &draft("New", "A", "B"))
            .await;
        assert_eq!(
            (
                store.accounts().await.unwrap().len(),
                category_names(&store).await
            ),
            (
                0,
                vec![OTHER_CATEGORY.to_owned(), START_CATEGORY.to_owned()]
            )
        );
    }

    #[tokio::test]
    async fn list_is_newest_date_first() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        for day in [20, 26, 22] {
            let d = TransactionDraft {
                date: date(day),
                ..draft("Utilities", "A", "B")
            };
            store.create_transaction(&d).await.unwrap();
        }
        let dates: Vec<_> = store
            .transactions()
            .await
            .unwrap()
            .into_iter()
            .map(|t| t.date)
            .collect();
        assert_eq!(dates, [date(26), date(22), date(20)]);
    }

    #[tokio::test]
    async fn update_replaces_fields() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let saved = store
            .create_transaction(&draft("Utilities", "A", "B"))
            .await
            .unwrap();
        let changed = TransactionDraft {
            amount: Money::from_cents(500),
            memo: "Changed".into(),
            ..draft("Utilities", "A", "C")
        };
        let updated = store.update_transaction(saved.id, &changed).await.unwrap();
        assert_eq!(
            (
                updated.id,
                updated.memo.as_str(),
                updated.amount,
                updated.to.name.as_str()
            ),
            (saved.id, "Changed", Money::from_cents(500), "C")
        );
    }

    #[tokio::test]
    async fn update_missing_is_not_found() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let err = store
            .update_transaction(txn_core::TransactionId(999), &draft("Utilities", "A", "B"))
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::NotFound { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn delete_removes_transaction() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let saved = store
            .create_transaction(&draft("Utilities", "A", "B"))
            .await
            .unwrap();
        store.delete_transaction(saved.id).await.unwrap();
        assert_eq!(
            store.transactions().await.unwrap(),
            [] as [txn_core::Transaction; 0]
        );
    }

    #[tokio::test]
    async fn delete_missing_is_not_found() {
        let db = TestDb::new().await;
        let err = alice(&db)
            .await
            .delete_transaction(txn_core::TransactionId(1))
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::NotFound { .. }), "{err:?}");
    }
}

mod bills {
    use super::*;

    #[tokio::test]
    async fn create_returns_saved_bill_with_optional_accounts() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let saved = store.create_bill(&bill("Subscription")).await.unwrap();
        assert_eq!(
            (
                saved.memo.as_str(),
                saved.amount,
                saved.from.map(|a| a.name),
                saved.to.map(|a| a.name)
            ),
            (
                "Spotify",
                Money::from_cents(2199),
                Some("Empower Checking".into()),
                None
            )
        );
    }

    #[tokio::test]
    async fn create_auto_creates_unknown_category() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let saved = store.create_bill(&bill("Streaming")).await.unwrap();
        assert_eq!(saved.category.name, "Streaming");
    }

    #[tokio::test]
    async fn update_can_move_to_new_category() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let saved = store.create_bill(&bill("Streaming")).await.unwrap();
        let updated = store.update_bill(saved.id, &bill("Music")).await.unwrap();
        assert_eq!(updated.category.name, "Music");
    }

    #[tokio::test]
    async fn create_rejects_duplicate_memo() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        store.create_bill(&bill("Subscription")).await.unwrap();
        let dup = BillDraft {
            memo: "SPOTIFY".into(),
            ..bill("Subscription")
        };
        let err = store.create_bill(&dup).await.unwrap_err();
        assert!(matches!(err, StoreError::Duplicate { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn update_can_clear_account() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let saved = store.create_bill(&bill("Subscription")).await.unwrap();
        let changed = BillDraft {
            from_account: None,
            to_account: Some("Spotify".into()),
            ..bill("Subscription")
        };
        let updated = store.update_bill(saved.id, &changed).await.unwrap();
        assert_eq!(
            (updated.from, updated.to.map(|a| a.name)),
            (None, Some("Spotify".into()))
        );
    }

    #[tokio::test]
    async fn list_is_alphabetical() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        for memo in ["Youtube", "discord", "Car"] {
            store
                .create_bill(&BillDraft {
                    memo: memo.into(),
                    ..bill("Subscription")
                })
                .await
                .unwrap();
        }
        let memos: Vec<_> = store
            .bills()
            .await
            .unwrap()
            .into_iter()
            .map(|b| b.memo)
            .collect();
        assert_eq!(memos, ["Car", "discord", "Youtube"]);
    }

    #[tokio::test]
    async fn delete_removes_bill() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let saved = store.create_bill(&bill("Subscription")).await.unwrap();
        store.delete_bill(saved.id).await.unwrap();
        assert_eq!(store.bills().await.unwrap(), [] as [txn_core::Bill; 0]);
    }
}

mod snapshot {
    use super::*;

    #[tokio::test]
    async fn loads_every_list() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        store
            .create_transaction(&draft("Utilities", "Checking", "Grid"))
            .await
            .unwrap();
        store.create_bill(&bill("Utilities")).await.unwrap();
        let snap = store.snapshot().await.unwrap();
        assert_eq!(
            (
                snap.categories.len(),
                snap.accounts.len(),
                snap.bills.len(),
                snap.transactions.len()
            ),
            (3, 3, 1, 1)
        );
    }
}

mod accounts {
    use super::*;
    use txn_core::api::AccountUpdate;

    #[tokio::test]
    async fn account_finds_by_id() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let saved = store
            .create_transaction(&draft("Groceries", "Card", "Wegmans"))
            .await
            .unwrap();
        assert_eq!(store.account(saved.to.id).await.unwrap().name, "Wegmans");
    }

    #[tokio::test]
    async fn account_missing_is_not_found() {
        let db = TestDb::new().await;
        let err = alice(&db)
            .await
            .account(txn_core::AccountId(9))
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::NotFound { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn update_account_sets_name_and_tracked() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let saved = store
            .create_transaction(&draft("Groceries", "Card", "Wegmans"))
            .await
            .unwrap();
        let update = AccountUpdate {
            name: Some("Wegmans UserStore".into()),
            tracked: Some(false),
        };
        let updated = store.update_account(saved.to.id, &update).await.unwrap();
        assert_eq!(
            (updated.name.as_str(), updated.tracked),
            ("Wegmans UserStore", false)
        );
    }

    #[tokio::test]
    async fn update_account_with_nothing_set_is_unchanged() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let saved = store
            .create_transaction(&draft("Groceries", "Card", "Wegmans"))
            .await
            .unwrap();
        let updated = store
            .update_account(saved.to.id, &AccountUpdate::default())
            .await
            .unwrap();
        assert_eq!(updated, saved.to);
    }

    #[tokio::test]
    async fn update_account_is_atomic_when_rename_fails() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let saved = store
            .create_transaction(&draft("Groceries", "Card", "Wegmans"))
            .await
            .unwrap();
        let update = AccountUpdate {
            name: Some("card".into()),
            tracked: Some(false),
        };
        let _ = store.update_account(saved.to.id, &update).await;
        assert!(store.account(saved.to.id).await.unwrap().tracked);
    }

    #[tokio::test]
    async fn update_account_rejects_blank_name() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let saved = store
            .create_transaction(&draft("Groceries", "Card", "Wegmans"))
            .await
            .unwrap();
        let update = AccountUpdate {
            name: Some(" ".into()),
            tracked: None,
        };
        let err = store
            .update_account(saved.to.id, &update)
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::Validation(_)), "{err:?}");
    }

    #[tokio::test]
    async fn set_tracked_updates_flag() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let saved = store
            .create_transaction(&draft("Groceries", "Card", "Wegmans"))
            .await
            .unwrap();
        let update = AccountUpdate {
            tracked: Some(false),
            ..AccountUpdate::default()
        };
        let updated = store.update_account(saved.to.id, &update).await.unwrap();
        assert!(!updated.tracked);
    }

    #[tokio::test]
    async fn new_accounts_are_tracked() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let saved = store
            .create_transaction(&draft("Groceries", "Card", "Wegmans"))
            .await
            .unwrap();
        assert!(saved.to.tracked);
    }

    #[tokio::test]
    async fn rename_changes_name_on_transactions() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let saved = store
            .create_transaction(&draft("Groceries", "Card", "Wegmans"))
            .await
            .unwrap();
        let update = AccountUpdate {
            name: Some("Chase Credit Card".into()),
            ..AccountUpdate::default()
        };
        store.update_account(saved.from.id, &update).await.unwrap();
        let txns = store.transactions().await.unwrap();
        assert_eq!(txns[0].from.name, "Chase Credit Card");
    }

    #[tokio::test]
    async fn rename_rejects_duplicate() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let saved = store
            .create_transaction(&draft("Groceries", "Card", "Wegmans"))
            .await
            .unwrap();
        let update = AccountUpdate {
            name: Some("wegmans".into()),
            ..AccountUpdate::default()
        };
        let err = store
            .update_account(saved.from.id, &update)
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::Duplicate { .. }), "{err:?}");
    }
}

mod import {
    use txn_core::import::ImportBatch;

    use super::*;

    fn batch() -> ImportBatch {
        ImportBatch {
            transactions: vec![
                draft("Coffee", "Checking", "Starbucks"),
                draft("", "Employer", "Checking"),
            ],
            untracked_accounts: vec!["Starbucks".into()],
            cleared_account: None,
        }
    }

    async fn tracked(store: &UserStore, name: &str) -> Option<bool> {
        store
            .accounts()
            .await
            .unwrap()
            .into_iter()
            .find(|a| a.name == name)
            .map(|a| a.tracked)
    }

    #[tokio::test]
    async fn saves_every_transaction() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        assert_eq!(store.import_transactions(&batch()).await.unwrap(), 2);
    }

    #[tokio::test]
    async fn saved_transactions_are_listed() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        store.import_transactions(&batch()).await.unwrap();
        assert_eq!(store.transactions().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn creates_listed_new_accounts_untracked() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        store.import_transactions(&batch()).await.unwrap();
        assert_eq!(tracked(&store, "Starbucks").await, Some(false));
    }

    #[tokio::test]
    async fn creates_other_new_accounts_tracked() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        store.import_transactions(&batch()).await.unwrap();
        assert_eq!(tracked(&store, "Employer").await, Some(true));
    }

    #[tokio::test]
    async fn leaves_existing_accounts_tracking_alone() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        store
            .create_transaction(&draft("Coffee", "Checking", "Starbucks"))
            .await
            .unwrap();
        store.import_transactions(&batch()).await.unwrap();
        assert_eq!(tracked(&store, "Starbucks").await, Some(true));
    }

    #[tokio::test]
    async fn creates_new_categories() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        store.import_transactions(&batch()).await.unwrap();
        let names: Vec<String> = store
            .categories()
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert!(names.contains(&"Coffee".to_owned()), "{names:?}");
    }

    #[tokio::test]
    async fn invalid_row_saves_nothing() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let mut bad = batch();
        bad.transactions.push(draft("", "Checking", "checking"));
        let err = store.import_transactions(&bad).await.unwrap_err();
        assert_eq!(
            (
                matches!(err, StoreError::Validation(ValidationError::SameAccount)),
                store.transactions().await.unwrap().len(),
                store.accounts().await.unwrap().len()
            ),
            (true, 0, 0)
        );
    }
}

mod bulk_edit {
    use txn_core::bulk::BulkEdit;
    use txn_core::{Transaction, TransactionId};

    use super::*;

    /// Three "Nat Grid" bills paid from Checking, plus a coffee.
    async fn saved(store: &UserStore) -> Vec<Transaction> {
        let mut out = Vec::new();
        for (memo, from) in [
            ("Nat Grid", "Checking"),
            ("Nat Grid", "Checking"),
            ("Nat Grid", "Card"),
            ("Coffee", "Checking"),
        ] {
            let mut d = draft("Other", from, "NGRID36");
            d.memo = memo.into();
            out.push(store.create_transaction(&d).await.unwrap());
        }
        out
    }

    fn edit_of(txn: &Transaction) -> TransactionDraft {
        TransactionDraft {
            date: txn.date,
            memo: txn.memo.clone(),
            amount: txn.amount,
            category: "Utilities".into(),
            from_account: txn.from.name.clone(),
            to_account: "National Grid".into(),
            from_cleared: false,
            to_cleared: false,
        }
    }

    fn bulk(ids: &[TransactionId]) -> BulkEdit {
        BulkEdit {
            ids: ids.to_vec(),
            category: Some("Utilities".into()),
            to_account: Some("National Grid".into()),
            ..BulkEdit::default()
        }
    }

    async fn by_id(store: &UserStore, id: TransactionId) -> Transaction {
        store
            .transactions()
            .await
            .unwrap()
            .into_iter()
            .find(|t| t.id == id)
            .unwrap()
    }

    #[tokio::test]
    async fn updates_the_edited_transaction_and_reports_matches() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let txns = saved(&store).await;
        let (updated, matching) = store
            .update_transaction_with_matching(
                txns[0].id,
                &edit_of(&txns[0]),
                &bulk(&[txns[1].id, txns[2].id]),
            )
            .await
            .unwrap();
        assert_eq!((updated.to.name.as_str(), matching), ("National Grid", 2));
    }

    #[tokio::test]
    async fn copies_only_the_given_fields() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let txns = saved(&store).await;
        store
            .update_transaction_with_matching(txns[0].id, &edit_of(&txns[0]), &bulk(&[txns[2].id]))
            .await
            .unwrap();
        let card_bill = by_id(&store, txns[2].id).await;
        assert_eq!(
            (
                card_bill.category.name.as_str(),
                card_bill.from.name.as_str(),
                card_bill.to.name.as_str(),
                card_bill.amount
            ),
            ("Utilities", "Card", "National Grid", txns[2].amount)
        );
    }

    #[tokio::test]
    async fn leaves_other_transactions_alone() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let txns = saved(&store).await;
        store
            .update_transaction_with_matching(txns[0].id, &edit_of(&txns[0]), &bulk(&[txns[1].id]))
            .await
            .unwrap();
        assert_eq!(by_id(&store, txns[3].id).await.to.name, "NGRID36");
    }

    #[tokio::test]
    async fn copies_a_new_description() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let txns = saved(&store).await;
        let mut draft = edit_of(&txns[0]);
        draft.memo = "National Grid".into();
        let edit = BulkEdit {
            ids: vec![txns[1].id],
            memo: Some("National Grid".into()),
            ..BulkEdit::default()
        };
        store
            .update_transaction_with_matching(txns[0].id, &draft, &edit)
            .await
            .unwrap();
        assert_eq!(by_id(&store, txns[1].id).await.memo, "National Grid");
    }

    #[tokio::test]
    async fn failure_saves_nothing() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let txns = saved(&store).await;
        // Copying From = NGRID36 onto a bill paid to NGRID36 breaks the
        // different-accounts rule, so the whole edit is rolled back.
        let edit = BulkEdit {
            ids: vec![txns[1].id],
            from_account: Some("NGRID36".into()),
            ..BulkEdit::default()
        };
        let result = store
            .update_transaction_with_matching(txns[0].id, &edit_of(&txns[0]), &edit)
            .await;
        assert_eq!(
            (
                result.is_err(),
                by_id(&store, txns[0].id).await.to.name.as_str()
            ),
            (true, "NGRID36")
        );
    }

    #[tokio::test]
    async fn missing_transaction_is_not_found() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let txns = saved(&store).await;
        let err = store
            .update_transaction_with_matching(TransactionId(999), &edit_of(&txns[0]), &bulk(&[]))
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::NotFound { .. }), "{err:?}");
    }
}

mod repeats {
    use txn_core::schedule::{Interval, Schedule, ScheduleError};
    use txn_core::{Repeat, RepeatDraft, RepeatId, Transaction};

    use super::*;

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    /// The day every test runs on unless it moves time on.
    fn today() -> NaiveDate {
        day(2026, 12, 14)
    }

    fn monthly(start: NaiveDate, until: Option<NaiveDate>) -> RepeatDraft {
        RepeatDraft {
            transaction: TransactionDraft {
                date: start,
                memo: "Rent".into(),
                ..draft("Housing", "Checking", "Landlord")
            },
            rule: Schedule {
                every: 1,
                interval: Interval::Month,
                until,
            },
        }
    }

    async fn series(store: &UserStore, id: RepeatId) -> Vec<Transaction> {
        let mut rows: Vec<Transaction> = store
            .transactions()
            .await
            .unwrap()
            .into_iter()
            .filter(|t| t.repeat == Some(id))
            .collect();
        rows.sort_by_key(|t| t.date);
        rows
    }

    async fn dates(store: &UserStore) -> Vec<NaiveDate> {
        let mut dates: Vec<NaiveDate> = store
            .transactions()
            .await
            .unwrap()
            .iter()
            .map(|t| t.date)
            .collect();
        dates.sort();
        dates
    }

    /// Rent on the 10th from Oct 10 2026, no end: 3 past and 12 upcoming
    /// occurrences on `today()`.
    async fn rent(store: &UserStore) -> Repeat {
        store
            .create_repeat(&monthly(day(2026, 10, 10), None), today())
            .await
            .unwrap()
            .0
    }

    async fn repeat(store: &UserStore, id: RepeatId) -> Repeat {
        store
            .repeats()
            .await
            .unwrap()
            .into_iter()
            .find(|r| r.id == id)
            .unwrap()
    }

    #[tokio::test]
    async fn create_saves_occurrences_through_the_horizon() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let (_, created) = store
            .create_repeat(&monthly(day(2026, 12, 10), None), today())
            .await
            .unwrap();
        let dates = dates(&store).await;
        assert_eq!(
            (created, dates.first(), dates.last()),
            (13, Some(&day(2026, 12, 10)), Some(&day(2027, 12, 10)))
        );
    }

    #[tokio::test]
    async fn create_links_every_occurrence() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let rent = rent(&store).await;
        assert_eq!(series(&store, rent.id).await.len(), 15);
    }

    #[tokio::test]
    async fn create_returns_the_saved_repeat() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let rent = rent(&store).await;
        assert_eq!(
            (
                rent.memo.as_str(),
                rent.amount,
                rent.category.name.as_str(),
                rent.from.name.as_str(),
                rent.to.name.as_str(),
                rent.start,
                rent.rule,
                rent.generated_through
            ),
            (
                "Rent",
                Money::from_cents(20_082),
                "Housing",
                "Checking",
                "Landlord",
                day(2026, 10, 10),
                monthly(day(2026, 10, 10), None).rule,
                day(2027, 12, 14)
            )
        );
    }

    #[tokio::test]
    async fn create_with_an_end_stops_there() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let (_, created) = store
            .create_repeat(&monthly(day(2026, 12, 10), Some(day(2027, 3, 10))), today())
            .await
            .unwrap();
        assert_eq!(created, 4);
    }

    #[tokio::test]
    async fn create_reuses_names_ignoring_case() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        store
            .create_transaction(&draft("housing", "CHECKING", "landlord"))
            .await
            .unwrap();
        let rent = rent(&store).await;
        assert_eq!(
            (
                rent.from.name.as_str(),
                store.accounts().await.unwrap().len()
            ),
            ("CHECKING", 2)
        );
    }

    #[tokio::test]
    async fn create_rejects_a_zero_period() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let mut draft = monthly(day(2026, 12, 10), None);
        draft.rule.every = 0;
        let err = store.create_repeat(&draft, today()).await.unwrap_err();
        assert!(
            matches!(
                err,
                StoreError::Validation(ValidationError::Repeat(ScheduleError::BadPeriod))
            ),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn create_refuses_too_many_and_saves_nothing() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let mut draft = monthly(day(2020, 1, 1), None);
        draft.rule.interval = Interval::Day;
        let err = store.create_repeat(&draft, today()).await.unwrap_err();
        assert!(
            matches!(
                err,
                StoreError::Validation(ValidationError::Repeat(ScheduleError::TooMany))
            ) && store.repeats().await.unwrap().is_empty()
                && store.accounts().await.unwrap().is_empty(),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn extend_adds_occurrences_as_today_moves_on() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let rent = rent(&store).await;
        let added = store.extend_repeats(day(2027, 2, 14)).await.unwrap();
        let rows = series(&store, rent.id).await;
        assert_eq!(
            (added, rows.len(), rows.last().map(|t| t.date)),
            (2, 17, Some(day(2028, 2, 10)))
        );
    }

    #[tokio::test]
    async fn extend_advances_generated_through() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let rent = rent(&store).await;
        store.extend_repeats(day(2027, 2, 14)).await.unwrap();
        assert_eq!(
            repeat(&store, rent.id).await.generated_through,
            day(2028, 2, 14)
        );
    }

    #[tokio::test]
    async fn extend_is_idempotent() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        rent(&store).await;
        store.extend_repeats(day(2027, 2, 14)).await.unwrap();
        assert_eq!(store.extend_repeats(day(2027, 2, 14)).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn extend_on_the_same_day_adds_nothing() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        rent(&store).await;
        assert_eq!(store.extend_repeats(today()).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn extend_stops_at_the_end_date() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        store
            .create_repeat(&monthly(day(2026, 12, 10), Some(day(2028, 1, 10))), today())
            .await
            .unwrap();
        assert_eq!(store.extend_repeats(day(2027, 6, 1)).await.unwrap(), 1);
    }

    #[tokio::test]
    async fn extend_catches_up_after_a_long_absence() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let mut daily = monthly(day(2026, 12, 14), None);
        daily.rule.interval = Interval::Day;
        store.create_repeat(&daily, today()).await.unwrap();
        // Three years on: more than MAX_OCCURRENCES days to fill in.
        let added = store.extend_repeats(day(2029, 12, 14)).await.unwrap();
        assert_eq!(
            dates(&store).await.last(),
            Some(&day(2030, 12, 14)),
            "added {added}"
        );
    }

    #[tokio::test]
    async fn deleted_occurrence_does_not_come_back() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let rent = rent(&store).await;
        let gone = series(&store, rent.id).await[5].id;
        store.delete_transaction(gone).await.unwrap();
        store.extend_repeats(day(2027, 1, 1)).await.unwrap();
        assert_eq!(series(&store, rent.id).await.len(), 14);
    }

    #[tokio::test]
    async fn editing_an_occurrence_marks_it() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let rent = rent(&store).await;
        let first = series(&store, rent.id).await[4].clone();
        let saved = store
            .update_transaction(
                first.id,
                &TransactionDraft {
                    date: first.date,
                    memo: "Rent (late)".into(),
                    ..draft("Housing", "Checking", "Landlord")
                },
            )
            .await
            .unwrap();
        assert_eq!((saved.repeat, saved.repeat_edited), (Some(rent.id), true));
    }

    #[tokio::test]
    async fn new_occurrences_are_not_marked_edited() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let rent = rent(&store).await;
        assert!(
            series(&store, rent.id)
                .await
                .iter()
                .all(|t| !t.repeat_edited)
        );
    }

    #[tokio::test]
    async fn editing_an_unlinked_transaction_leaves_it_unmarked() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let txn = store
            .create_transaction(&draft("Other", "A", "B"))
            .await
            .unwrap();
        let saved = store
            .update_transaction(txn.id, &draft("Other", "A", "C"))
            .await
            .unwrap();
        assert!(!saved.repeat_edited);
    }

    #[tokio::test]
    async fn bulk_edit_does_not_mark_occurrences() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let rent = rent(&store).await;
        let ids: Vec<_> = series(&store, rent.id).await.iter().map(|t| t.id).collect();
        store
            .bulk_edit(&txn_core::bulk::BulkEdit {
                ids,
                memo: Some("Rent!".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(
            series(&store, rent.id)
                .await
                .iter()
                .all(|t| !t.repeat_edited)
        );
    }

    fn pricier(start: NaiveDate) -> RepeatDraft {
        let mut draft = monthly(start, None);
        draft.transaction.amount = Money::from_cents(30_000);
        draft
    }

    #[tokio::test]
    async fn update_replaces_upcoming_occurrences() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let rent = rent(&store).await;
        let (_, created) = store
            .update_repeat(rent.id, &pricier(day(2026, 10, 10)), today())
            .await
            .unwrap();
        let upcoming: Vec<Money> = series(&store, rent.id)
            .await
            .iter()
            .filter(|t| t.date > today())
            .map(|t| t.amount)
            .collect();
        assert_eq!(
            (created, upcoming),
            (12, vec![Money::from_cents(30_000); 12])
        );
    }

    #[tokio::test]
    async fn update_keeps_past_occurrences() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let rent = rent(&store).await;
        store
            .update_repeat(rent.id, &pricier(day(2026, 10, 10)), today())
            .await
            .unwrap();
        let past: Vec<Money> = series(&store, rent.id)
            .await
            .iter()
            .filter(|t| t.date <= today())
            .map(|t| t.amount)
            .collect();
        assert_eq!(past, vec![Money::from_cents(20_082); 3]);
    }

    #[tokio::test]
    async fn update_keeps_edited_occurrences_and_skips_their_dates() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let rent = rent(&store).await;
        let edited = series(&store, rent.id).await[4].clone();
        store
            .update_transaction(
                edited.id,
                &TransactionDraft {
                    date: edited.date,
                    memo: "Rent (edited)".into(),
                    ..draft("Housing", "Checking", "Landlord")
                },
            )
            .await
            .unwrap();
        let (_, created) = store
            .update_repeat(rent.id, &pricier(day(2026, 10, 10)), today())
            .await
            .unwrap();
        let on_that_day: Vec<String> = series(&store, rent.id)
            .await
            .into_iter()
            .filter(|t| t.date == edited.date)
            .map(|t| t.memo)
            .collect();
        assert_eq!((created, on_that_day), (11, vec!["Rent (edited)".into()]));
    }

    #[tokio::test]
    async fn update_can_move_the_start() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let rent = rent(&store).await;
        let (saved, _) = store
            .update_repeat(rent.id, &monthly(day(2026, 10, 15), None), today())
            .await
            .unwrap();
        let days: Vec<u32> = series(&store, rent.id)
            .await
            .iter()
            .map(|t| chrono::Datelike::day(&t.date))
            .collect();
        let mut expected = vec![10; 3];
        expected.extend([15; 12]);
        assert_eq!((saved.start, days), (day(2026, 10, 15), expected));
    }

    #[tokio::test]
    async fn update_resets_generated_through() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let rent = rent(&store).await;
        let (saved, _) = store
            .update_repeat(rent.id, &pricier(day(2026, 10, 10)), day(2027, 1, 1))
            .await
            .unwrap();
        assert_eq!(saved.generated_through, day(2028, 1, 1));
    }

    #[tokio::test]
    async fn update_missing_is_not_found() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let err = store
            .update_repeat(RepeatId(999), &pricier(today()), today())
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::NotFound { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn update_rejects_an_invalid_draft() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let rent = rent(&store).await;
        let mut draft = pricier(day(2026, 10, 10));
        draft.transaction.to_account = "checking".into();
        let err = store
            .update_repeat(rent.id, &draft, today())
            .await
            .unwrap_err();
        assert!(
            matches!(err, StoreError::Validation(ValidationError::SameAccount))
                && series(&store, rent.id).await.len() == 15,
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn delete_removes_upcoming_occurrences() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let rent = rent(&store).await;
        let removed = store.delete_repeat(rent.id, today()).await.unwrap();
        assert_eq!((removed, dates(&store).await.len()), (12, 3));
    }

    #[tokio::test]
    async fn delete_unlinks_past_and_edited_occurrences() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let rent = rent(&store).await;
        let edited = series(&store, rent.id).await[6].clone();
        store
            .update_transaction(
                edited.id,
                &TransactionDraft {
                    date: edited.date,
                    ..draft("Housing", "Checking", "Landlord")
                },
            )
            .await
            .unwrap();
        let removed = store.delete_repeat(rent.id, today()).await.unwrap();
        let kept = store.transactions().await.unwrap();
        assert_eq!(
            (
                removed,
                kept.len(),
                kept.iter().all(|t| t.repeat.is_none()),
                store.repeats().await.unwrap().len()
            ),
            (11, 4, true, 0)
        );
    }

    #[tokio::test]
    async fn delete_missing_is_not_found() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let err = store
            .delete_repeat(RepeatId(999), today())
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::NotFound { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn snapshot_lists_repeats_by_memo() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        for memo in ["rent", "Gym", "alarm"] {
            let mut draft = monthly(day(2026, 12, 10), None);
            draft.transaction.memo = memo.into();
            store.create_repeat(&draft, today()).await.unwrap();
        }
        let memos: Vec<String> = store
            .snapshot()
            .await
            .unwrap()
            .repeats
            .into_iter()
            .map(|r| r.memo)
            .collect();
        assert_eq!(memos, ["alarm", "Gym", "rent"]);
    }

    #[tokio::test]
    async fn deleting_a_category_moves_its_repeats_to_other() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let rent = rent(&store).await;
        store.delete_category(rent.category.id).await.unwrap();
        assert_eq!(repeat(&store, rent.id).await.category.name, OTHER_CATEGORY);
    }

    async fn account_id(store: &UserStore, name: &str) -> txn_core::AccountId {
        store
            .accounts()
            .await
            .unwrap()
            .into_iter()
            .find(|a| a.name == name)
            .unwrap()
            .id
    }

    #[tokio::test]
    async fn merging_accounts_moves_repeats() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let rent = rent(&store).await;
        store
            .create_transaction(&draft("Other", "Main", "Shop"))
            .await
            .unwrap();
        let main = account_id(&store, "Main").await;
        store.merge_accounts(rent.from.id, main).await.unwrap();
        assert_eq!(repeat(&store, rent.id).await.from.name, "Main");
    }

    #[tokio::test]
    async fn merging_accounts_deletes_repeats_between_them() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let rent = rent(&store).await;
        store
            .merge_accounts(rent.from.id, rent.to.id)
            .await
            .unwrap();
        assert_eq!(
            (
                store.repeats().await.unwrap().len(),
                store.transactions().await.unwrap().len()
            ),
            (0, 0)
        );
    }

    #[tokio::test]
    async fn renaming_accounts_moves_repeats() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let rent = rent(&store).await;
        store
            .create_transaction(&draft("Other", "Checking 2", "Shop"))
            .await
            .unwrap();
        let other = account_id(&store, "Checking 2").await;
        let renamed = store
            .rename_accounts(&[other, rent.from.id], "Bank")
            .await
            .unwrap();
        assert_eq!(repeat(&store, rent.id).await.from.id, renamed.account.id);
    }

    #[tokio::test]
    async fn reset_all_removes_repeats() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        rent(&store).await;
        store.reset_all().await.unwrap();
        assert_eq!(store.repeats().await.unwrap().len(), 0);
    }
}

mod bulk_rename {
    use txn_core::bulk::BulkEdit;

    use super::*;

    #[tokio::test]
    async fn changes_only_the_listed_descriptions() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let mut ids = Vec::new();
        for memo in ["AMAZON MKTP", "Amazon.com", "Coffee"] {
            let mut d = draft("Other", "Checking", "Shop");
            d.memo = memo.into();
            ids.push(store.create_transaction(&d).await.unwrap().id);
        }
        let changed = store
            .bulk_edit(&BulkEdit {
                ids: ids[..2].to_vec(),
                memo: Some("Amazon".into()),
                ..BulkEdit::default()
            })
            .await
            .unwrap();
        let mut memos: Vec<String> = store
            .transactions()
            .await
            .unwrap()
            .into_iter()
            .map(|t| t.memo)
            .collect();
        memos.sort();
        assert_eq!(
            (changed, memos),
            (2, vec!["Amazon".into(), "Amazon".into(), "Coffee".into()])
        );
    }
}

mod account_tools {
    use txn_core::{Account, AccountId, BillDraft};

    use super::*;

    async fn account(store: &UserStore, name: &str) -> Option<Account> {
        store
            .accounts()
            .await
            .unwrap()
            .into_iter()
            .find(|a| a.name == name)
    }

    async fn id(store: &UserStore, name: &str) -> AccountId {
        account(store, name).await.unwrap().id
    }

    #[tokio::test]
    async fn set_accounts_tracked_changes_only_listed_accounts() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        store
            .create_transaction(&draft("", "A", "B"))
            .await
            .unwrap();
        store
            .create_transaction(&draft("", "C", "B"))
            .await
            .unwrap();
        let ids = [id(&store, "A").await, id(&store, "B").await];
        let changed = store.set_accounts_tracked(&ids, false).await.unwrap();
        let tracked = [
            account(&store, "A").await.unwrap().tracked,
            account(&store, "B").await.unwrap().tracked,
            account(&store, "C").await.unwrap().tracked,
        ];
        assert_eq!((changed, tracked), (2, [false, false, true]));
    }

    #[tokio::test]
    async fn set_accounts_tracked_counts_only_real_changes() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        store
            .create_transaction(&draft("", "A", "B"))
            .await
            .unwrap();
        let ids = [id(&store, "A").await];
        assert_eq!(store.set_accounts_tracked(&ids, true).await.unwrap(), 0);
    }

    /// "Ally 2" → Grid, Grid → "Ally 2", "Ally" → "Ally 2", plus a bill
    /// from "Ally 2" to "Ally" and one from "Ally 2" to Grid.
    async fn merging(store: &UserStore) -> (AccountId, AccountId) {
        for (from, to) in [("Ally 2", "Grid"), ("Grid", "Ally 2"), ("Ally", "Ally 2")] {
            store
                .create_transaction(&draft("", from, to))
                .await
                .unwrap();
        }
        for (memo, to) in [("Move", "Ally"), ("Grid", "Grid")] {
            store
                .create_bill(&BillDraft {
                    memo: memo.into(),
                    from_account: Some("Ally 2".into()),
                    to_account: Some(to.into()),
                    ..bill("")
                })
                .await
                .unwrap();
        }
        (id(store, "Ally 2").await, id(store, "Ally").await)
    }

    #[tokio::test]
    async fn merge_moves_transactions_and_deletes_the_old_account() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let (from, into) = merging(&store).await;
        let merge = store.merge_accounts(from, into).await.unwrap();
        let pairs: Vec<(String, String)> = store
            .transactions()
            .await
            .unwrap()
            .into_iter()
            .map(|t| (t.from.name, t.to.name))
            .collect();
        assert_eq!(
            (
                merge.account.name.as_str(),
                merge.moved,
                merge.deleted,
                account(&store, "Ally 2").await,
                pairs.len()
            ),
            ("Ally", 2, 1, None, 2)
        );
    }

    #[tokio::test]
    async fn merge_points_bills_at_the_remaining_account() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let (from, into) = merging(&store).await;
        store.merge_accounts(from, into).await.unwrap();
        let bills: Vec<(String, Option<String>, Option<String>)> = store
            .bills()
            .await
            .unwrap()
            .into_iter()
            .map(|b| (b.memo, b.from.map(|a| a.name), b.to.map(|a| a.name)))
            .collect();
        assert_eq!(
            bills,
            [
                ("Grid".into(), Some("Ally".into()), Some("Grid".into())),
                ("Move".into(), None, Some("Ally".into())),
            ]
        );
    }

    #[tokio::test]
    async fn merge_into_itself_is_refused() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let (from, _) = merging(&store).await;
        let err = store.merge_accounts(from, from).await.unwrap_err();
        assert!(
            matches!(err, StoreError::Validation(ValidationError::SameAccount)),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn merge_missing_account_is_not_found() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let (from, _) = merging(&store).await;
        let err = store
            .merge_accounts(from, AccountId(999))
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::NotFound { .. }), "{err:?}");
    }
}

mod rename_accounts {
    use txn_core::{Account, AccountId};

    use super::*;

    async fn id(store: &UserStore, name: &str) -> AccountId {
        store
            .accounts()
            .await
            .unwrap()
            .into_iter()
            .find(|a| a.name == name)
            .unwrap()
            .id
    }

    async fn names(store: &UserStore) -> Vec<String> {
        store
            .accounts()
            .await
            .unwrap()
            .into_iter()
            .map(|a: Account| a.name)
            .collect()
    }

    /// Checking pays "AMAZON MKTP" and "Amazon.com"; one transfer between
    /// the two Amazon accounts.
    async fn shops(store: &UserStore) -> (AccountId, AccountId) {
        for (from, to) in [
            ("Checking", "AMAZON MKTP"),
            ("Checking", "Amazon.com"),
            ("AMAZON MKTP", "Amazon.com"),
        ] {
            store
                .create_transaction(&draft("", from, to))
                .await
                .unwrap();
        }
        (
            id(store, "AMAZON MKTP").await,
            id(store, "Amazon.com").await,
        )
    }

    #[tokio::test]
    async fn merges_matches_into_the_first_with_the_new_name() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let (mktp, com) = shops(&store).await;
        let result = store.rename_accounts(&[mktp, com], "Amazon").await.unwrap();
        assert_eq!(
            (
                result.account.id,
                result.account.name.as_str(),
                result.merged,
                result.moved,
                result.deleted,
                names(&store).await
            ),
            (
                mktp,
                "Amazon",
                1,
                1,
                1,
                vec!["Amazon".into(), "Checking".into()]
            )
        );
    }

    #[tokio::test]
    async fn merges_into_an_existing_account_with_the_name() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let (mktp, com) = shops(&store).await;
        let checking = id(&store, "Checking").await;
        let result = store
            .rename_accounts(&[mktp, com], "checking")
            .await
            .unwrap();
        assert_eq!(
            (
                result.account.id,
                result.account.name.as_str(),
                names(&store).await
            ),
            (checking, "checking", vec!["checking".to_owned()])
        );
    }

    #[tokio::test]
    async fn single_account_is_renamed() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let (mktp, _) = shops(&store).await;
        let result = store.rename_accounts(&[mktp], "Amazon").await.unwrap();
        assert_eq!((result.merged, result.account.name.as_str()), (0, "Amazon"));
    }

    #[tokio::test]
    async fn missing_account_changes_nothing() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let (mktp, _) = shops(&store).await;
        let err = store
            .rename_accounts(&[mktp, AccountId(999)], "Amazon")
            .await
            .unwrap_err();
        assert_eq!(
            (
                matches!(err, StoreError::NotFound { .. }),
                names(&store).await.len()
            ),
            (true, 3)
        );
    }
}

mod reset_all {
    use super::*;

    async fn seeded(db: &TestDb) -> UserStore {
        let store = alice(db).await;
        store.create_category("Bills").await.unwrap();
        store
            .create_transaction(&draft("Bills", "Empower Checking", "Nat Grid"))
            .await
            .unwrap();
        store.create_bill(&bill("Bills")).await.unwrap();
        store
    }

    #[tokio::test]
    async fn removes_transactions() {
        let db = TestDb::new().await;
        let store = seeded(&db).await;
        store.reset_all().await.unwrap();
        assert_eq!(store.transactions().await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn removes_bills() {
        let db = TestDb::new().await;
        let store = seeded(&db).await;
        store.reset_all().await.unwrap();
        assert_eq!(store.bills().await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn removes_accounts() {
        let db = TestDb::new().await;
        let store = seeded(&db).await;
        store.reset_all().await.unwrap();
        assert_eq!(store.accounts().await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn keeps_only_built_in_categories() {
        let db = TestDb::new().await;
        let store = seeded(&db).await;
        store.reset_all().await.unwrap();
        assert_eq!(
            category_names(&store).await,
            [OTHER_CATEGORY, START_CATEGORY]
        );
    }

    #[tokio::test]
    async fn reports_what_was_removed() {
        let db = TestDb::new().await;
        let store = seeded(&db).await;
        let reset = store.reset_all().await.unwrap();
        assert_eq!(
            reset,
            txn_core::api::DataReset {
                transactions: 1,
                bills: 1,
                accounts: 2,
                categories: 1,
            }
        );
    }

    #[tokio::test]
    async fn empty_store_resets_cleanly() {
        let db = TestDb::new().await;
        let reset = alice(&db).await.reset_all().await.unwrap();
        assert_eq!(reset, txn_core::api::DataReset::default());
    }

    #[tokio::test]
    async fn store_is_usable_after_reset() {
        let db = TestDb::new().await;
        let store = seeded(&db).await;
        store.reset_all().await.unwrap();
        store
            .create_transaction(&draft("Bills", "Empower Checking", "Nat Grid"))
            .await
            .unwrap();
        assert_eq!(store.transactions().await.unwrap().len(), 1);
    }
}

mod reconcile {
    use txn_core::api::ReconcileRequest;
    use txn_core::bulk::BulkEdit;
    use txn_core::import::ImportBatch;
    use txn_core::schedule::{Interval, Schedule};
    use txn_core::{AccountId, RepeatDraft, Transaction, TransactionId, names_match};

    use super::*;

    /// Saves `cents` from `from` to `to` on Nov `day`.
    async fn save(store: &UserStore, day: u32, cents: i64, from: &str, to: &str) -> Transaction {
        store
            .create_transaction(&TransactionDraft {
                date: date(day),
                amount: Money::from_cents(cents),
                ..draft("Other", from, to)
            })
            .await
            .unwrap()
    }

    async fn by_id(store: &UserStore, id: TransactionId) -> Transaction {
        store
            .transactions()
            .await
            .unwrap()
            .into_iter()
            .find(|t| t.id == id)
            .unwrap()
    }

    async fn account_id(store: &UserStore, name: &str) -> AccountId {
        store
            .accounts()
            .await
            .unwrap()
            .into_iter()
            .find(|a| names_match(&a.name, name))
            .unwrap()
            .id
    }

    fn request(day: u32, cents: i64, ids: &[TransactionId]) -> ReconcileRequest {
        ReconcileRequest {
            statement_date: date(day),
            balance: Money::from_cents(cents),
            transactions: ids.to_vec(),
        }
    }

    fn marks(txn: &Transaction) -> (bool, bool) {
        (txn.from_cleared, txn.to_cleared)
    }

    /// Pay of 1,000.00 into Checking on Nov 1, then a 200.00 Checking -> Card
    /// payment on Nov 10.
    async fn seeded(store: &UserStore) -> (Transaction, Transaction) {
        let pay = save(store, 1, 100_000, "Employer", "Checking").await;
        let payment = save(store, 10, 20_000, "Checking", "Card").await;
        (pay, payment)
    }

    #[tokio::test]
    async fn marks_only_the_reconciled_accounts_side() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let (pay, payment) = seeded(&store).await;
        let checking = account_id(&store, "Checking").await;
        store
            .reconcile(checking, &request(30, 80_000, &[pay.id, payment.id]))
            .await
            .unwrap();
        assert_eq!(
            (
                marks(&by_id(&store, pay.id).await),
                marks(&by_id(&store, payment.id).await)
            ),
            ((false, true), (true, false))
        );
    }

    #[tokio::test]
    async fn returns_the_reconciliation_and_count() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let (pay, payment) = seeded(&store).await;
        let checking = account_id(&store, "Checking").await;
        let (saved, cleared) = store
            .reconcile(checking, &request(30, 80_000, &[pay.id, payment.id]))
            .await
            .unwrap();
        assert_eq!(
            (saved.account, saved.statement_date, saved.balance, cleared),
            (checking, date(30), Money::from_cents(80_000), 2)
        );
    }

    #[tokio::test]
    async fn counts_already_cleared_sides() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let (pay, payment) = seeded(&store).await;
        let checking = account_id(&store, "Checking").await;
        store
            .reconcile(checking, &request(5, 100_000, &[pay.id]))
            .await
            .unwrap();
        let (_, cleared) = store
            .reconcile(checking, &request(30, 80_000, &[payment.id]))
            .await
            .unwrap();
        assert_eq!(cleared, 1);
    }

    #[tokio::test]
    async fn the_card_side_is_cleared_separately() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let (_, payment) = seeded(&store).await;
        let card = account_id(&store, "Card").await;
        store
            .reconcile(card, &request(30, 20_000, &[payment.id]))
            .await
            .unwrap();
        assert_eq!(marks(&by_id(&store, payment.id).await), (false, true));
    }

    #[tokio::test]
    async fn only_counts_transactions_up_to_the_statement_date() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let (pay, payment) = seeded(&store).await;
        let checking = account_id(&store, "Checking").await;
        // The Nov 10 payment is cleared but after a Nov 5 statement.
        let result = store
            .reconcile(checking, &request(5, 100_000, &[pay.id, payment.id]))
            .await;
        assert!(result.is_ok(), "{result:?}");
    }

    #[tokio::test]
    async fn a_mismatch_is_refused_with_the_difference() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let (pay, _) = seeded(&store).await;
        let checking = account_id(&store, "Checking").await;
        let err = store
            .reconcile(checking, &request(30, 80_000, &[pay.id]))
            .await
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            "The cleared balance $1,000.00 doesn't match the statement balance $800.00 \
             (difference -$200.00)"
        );
    }

    #[tokio::test]
    async fn a_mismatch_changes_nothing() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let (pay, _) = seeded(&store).await;
        let checking = account_id(&store, "Checking").await;
        store
            .reconcile(checking, &request(30, 80_000, &[pay.id]))
            .await
            .unwrap_err();
        assert_eq!(
            (
                marks(&by_id(&store, pay.id).await),
                store.reconciliations().await.unwrap().len()
            ),
            ((false, false), 0)
        );
    }

    #[tokio::test]
    async fn a_transaction_not_on_the_account_is_refused() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let (pay, _) = seeded(&store).await;
        let card = account_id(&store, "Card").await;
        let err = store
            .reconcile(card, &request(30, 0, &[pay.id]))
            .await
            .unwrap_err();
        assert!(
            matches!(
                err,
                StoreError::Validation(ValidationError::NotOnAccount(id)) if id == pay.id
            ),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn a_missing_transaction_is_refused_and_nothing_changes() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let (pay, _) = seeded(&store).await;
        let checking = account_id(&store, "Checking").await;
        let err = store
            .reconcile(
                checking,
                &request(5, 100_000, &[pay.id, TransactionId(999_999)]),
            )
            .await
            .unwrap_err();
        assert_eq!(
            (
                matches!(err, StoreError::Validation(_)),
                marks(&by_id(&store, pay.id).await)
            ),
            (true, (false, false))
        );
    }

    #[tokio::test]
    async fn a_missing_account_is_not_found() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let err = store
            .reconcile(AccountId(999_999), &request(30, 0, &[]))
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::NotFound { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn nothing_listed_still_saves_when_balanced() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        seeded(&store).await;
        let checking = account_id(&store, "Checking").await;
        let (_, cleared) = store
            .reconcile(checking, &request(30, 0, &[]))
            .await
            .unwrap();
        assert_eq!(cleared, 0);
    }

    #[tokio::test]
    async fn snapshot_lists_reconciliations_newest_first() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let (pay, payment) = seeded(&store).await;
        let checking = account_id(&store, "Checking").await;
        store
            .reconcile(checking, &request(5, 100_000, &[pay.id]))
            .await
            .unwrap();
        store
            .reconcile(checking, &request(30, 80_000, &[payment.id]))
            .await
            .unwrap();
        let snapshot = store.snapshot().await.unwrap();
        let dates: Vec<NaiveDate> = snapshot
            .reconciliations
            .iter()
            .map(|r| r.statement_date)
            .collect();
        assert_eq!(dates, [date(30), date(5)]);
    }

    #[tokio::test]
    async fn snapshot_loads_the_marks() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let (pay, _) = seeded(&store).await;
        let checking = account_id(&store, "Checking").await;
        store
            .reconcile(checking, &request(5, 100_000, &[pay.id]))
            .await
            .unwrap();
        let snapshot = store.snapshot().await.unwrap();
        let loaded = snapshot
            .transactions
            .iter()
            .find(|t| t.id == pay.id)
            .unwrap();
        assert_eq!(loaded.cleared_on(checking), Some(true));
    }

    mod editing {
        use super::*;

        /// The payment, cleared on both sides.
        async fn cleared_payment(store: &UserStore) -> Transaction {
            let (pay, payment) = seeded(store).await;
            let checking = account_id(store, "Checking").await;
            let card = account_id(store, "Card").await;
            store
                .reconcile(checking, &request(30, 80_000, &[pay.id, payment.id]))
                .await
                .unwrap();
            store
                .reconcile(card, &request(30, 20_000, &[payment.id]))
                .await
                .unwrap();
            by_id(store, payment.id).await
        }

        fn edit_of(txn: &Transaction) -> TransactionDraft {
            TransactionDraft {
                date: txn.date,
                memo: txn.memo.clone(),
                amount: txn.amount,
                category: txn.category.name.clone(),
                from_account: txn.from.name.clone(),
                to_account: txn.to.name.clone(),
                from_cleared: txn.from_cleared,
                to_cleared: txn.to_cleared,
            }
        }

        #[tokio::test]
        async fn editing_the_amount_and_date_keeps_the_marks() {
            let db = TestDb::new().await;
            let store = alice(&db).await;
            let payment = cleared_payment(&store).await;
            let saved = store
                .update_transaction(
                    payment.id,
                    &TransactionDraft {
                        date: date(11),
                        amount: Money::from_cents(20_001),
                        ..edit_of(&payment)
                    },
                )
                .await
                .unwrap();
            assert_eq!(marks(&saved), (true, true));
        }

        #[tokio::test]
        async fn changing_an_account_clears_only_that_side() {
            let db = TestDb::new().await;
            let store = alice(&db).await;
            let payment = cleared_payment(&store).await;
            let saved = store
                .update_transaction(
                    payment.id,
                    &TransactionDraft {
                        to_account: "Other Card".into(),
                        ..edit_of(&payment)
                    },
                )
                .await
                .unwrap();
            assert_eq!(marks(&saved), (true, false));
        }

        #[tokio::test]
        async fn changing_only_the_case_of_a_name_keeps_the_mark() {
            let db = TestDb::new().await;
            let store = alice(&db).await;
            let payment = cleared_payment(&store).await;
            let saved = store
                .update_transaction(
                    payment.id,
                    &TransactionDraft {
                        from_account: "CHECKING".into(),
                        ..edit_of(&payment)
                    },
                )
                .await
                .unwrap();
            assert_eq!(marks(&saved), (true, true));
        }

        #[tokio::test]
        async fn the_draft_can_untick_a_side() {
            let db = TestDb::new().await;
            let store = alice(&db).await;
            let payment = cleared_payment(&store).await;
            let saved = store
                .update_transaction(
                    payment.id,
                    &TransactionDraft {
                        from_cleared: false,
                        ..edit_of(&payment)
                    },
                )
                .await
                .unwrap();
            assert_eq!(marks(&saved), (false, true));
        }

        #[tokio::test]
        async fn a_new_transaction_saves_the_drafts_marks() {
            let db = TestDb::new().await;
            let store = alice(&db).await;
            let saved = store
                .create_transaction(&TransactionDraft {
                    to_cleared: true,
                    ..draft("Other", "Checking", "Shop")
                })
                .await
                .unwrap();
            assert_eq!(marks(&saved), (false, true));
        }

        #[tokio::test]
        async fn bulk_edit_clears_the_side_whose_account_changes() {
            let db = TestDb::new().await;
            let store = alice(&db).await;
            let payment = cleared_payment(&store).await;
            store
                .bulk_edit(&BulkEdit {
                    ids: vec![payment.id],
                    to_account: Some("Other Card".into()),
                    ..BulkEdit::default()
                })
                .await
                .unwrap();
            assert_eq!(marks(&by_id(&store, payment.id).await), (true, false));
        }

        #[tokio::test]
        async fn bulk_edit_of_the_description_keeps_the_marks() {
            let db = TestDb::new().await;
            let store = alice(&db).await;
            let payment = cleared_payment(&store).await;
            store
                .bulk_edit(&BulkEdit {
                    ids: vec![payment.id],
                    memo: Some("Card payment".into()),
                    category: Some("Transfers".into()),
                    ..BulkEdit::default()
                })
                .await
                .unwrap();
            assert_eq!(marks(&by_id(&store, payment.id).await), (true, true));
        }

        #[tokio::test]
        async fn bulk_edit_to_the_same_account_keeps_the_mark() {
            let db = TestDb::new().await;
            let store = alice(&db).await;
            let payment = cleared_payment(&store).await;
            store
                .bulk_edit(&BulkEdit {
                    ids: vec![payment.id],
                    from_account: Some("checking".into()),
                    ..BulkEdit::default()
                })
                .await
                .unwrap();
            assert_eq!(marks(&by_id(&store, payment.id).await), (true, true));
        }

        #[tokio::test]
        async fn matching_update_applies_the_rule_to_both() {
            let db = TestDb::new().await;
            let store = alice(&db).await;
            let payment = cleared_payment(&store).await;
            let (saved, _) = store
                .update_transaction_with_matching(
                    payment.id,
                    &TransactionDraft {
                        from_account: "Savings".into(),
                        ..edit_of(&payment)
                    },
                    &BulkEdit::default(),
                )
                .await
                .unwrap();
            assert_eq!(marks(&saved), (false, true));
        }
    }

    mod import {
        use super::*;

        fn batch(cleared: Option<&str>) -> ImportBatch {
            ImportBatch {
                transactions: vec![
                    draft("Coffee", "Checking", "Starbucks"),
                    draft("", "Employer", "CHECKING"),
                    draft("", "Savings", "Card"),
                ],
                untracked_accounts: Vec::new(),
                cleared_account: cleared.map(str::to_owned),
            }
        }

        async fn imported_marks(store: &UserStore) -> Vec<(String, bool, bool)> {
            let mut rows: Vec<(String, bool, bool)> = store
                .transactions()
                .await
                .unwrap()
                .into_iter()
                .map(|t| (t.from.name, t.from_cleared, t.to_cleared))
                .collect();
            rows.sort();
            rows
        }

        #[tokio::test]
        async fn marks_the_default_accounts_side_ignoring_case() {
            let db = TestDb::new().await;
            let store = alice(&db).await;
            store
                .import_transactions(&batch(Some("checking")))
                .await
                .unwrap();
            assert_eq!(
                imported_marks(&store).await,
                [
                    ("Checking".to_owned(), true, false),
                    ("Employer".to_owned(), false, true),
                    ("Savings".to_owned(), false, false),
                ]
            );
        }

        #[tokio::test]
        async fn without_a_default_account_nothing_is_cleared() {
            let db = TestDb::new().await;
            let store = alice(&db).await;
            store.import_transactions(&batch(None)).await.unwrap();
            assert!(
                imported_marks(&store)
                    .await
                    .iter()
                    .all(|(_, from, to)| !from && !to)
            );
        }
    }

    mod accounts {
        use super::*;

        /// Checking reconciled on Nov 30 with the pay and payment cleared,
        /// plus "Checking 2" reconciled with its own transaction.
        async fn two_checking(store: &UserStore) -> (AccountId, AccountId, Transaction) {
            let (pay, payment) = seeded(store).await;
            let checking = account_id(store, "Checking").await;
            store
                .reconcile(checking, &request(30, 80_000, &[pay.id, payment.id]))
                .await
                .unwrap();
            let other = save(store, 2, 5_000, "Employer", "Checking 2").await;
            let second = account_id(store, "Checking 2").await;
            store
                .reconcile(second, &request(30, 5_000, &[other.id]))
                .await
                .unwrap();
            (checking, second, other)
        }

        #[tokio::test]
        async fn merge_keeps_marks_of_moved_sides() {
            let db = TestDb::new().await;
            let store = alice(&db).await;
            let (checking, second, other) = two_checking(&store).await;
            store.merge_accounts(second, checking).await.unwrap();
            assert_eq!(
                by_id(&store, other.id).await.cleared_on(checking),
                Some(true)
            );
        }

        #[tokio::test]
        async fn merge_drops_the_removed_accounts_reconciliations() {
            let db = TestDb::new().await;
            let store = alice(&db).await;
            let (checking, second, _) = two_checking(&store).await;
            store.merge_accounts(second, checking).await.unwrap();
            let accounts: Vec<AccountId> = store
                .reconciliations()
                .await
                .unwrap()
                .iter()
                .map(|r| r.account)
                .collect();
            assert_eq!(accounts, [checking]);
        }

        #[tokio::test]
        async fn rename_into_one_keeps_the_target_reconciliations() {
            let db = TestDb::new().await;
            let store = alice(&db).await;
            let (checking, second, _) = two_checking(&store).await;
            let renamed = store
                .rename_accounts(&[checking, second], "Bank")
                .await
                .unwrap();
            let accounts: Vec<AccountId> = store
                .reconciliations()
                .await
                .unwrap()
                .iter()
                .map(|r| r.account)
                .collect();
            assert_eq!(accounts, [renamed.account.id]);
        }

        #[tokio::test]
        async fn reset_all_removes_reconciliations() {
            let db = TestDb::new().await;
            let store = alice(&db).await;
            two_checking(&store).await;
            store.reset_all().await.unwrap();
            assert_eq!(store.reconciliations().await.unwrap().len(), 0);
        }
    }

    #[tokio::test]
    async fn repeats_generate_uncleared_transactions() {
        let db = TestDb::new().await;
        let store = alice(&db).await;
        let draft = RepeatDraft {
            transaction: TransactionDraft {
                from_cleared: true,
                to_cleared: true,
                ..draft("Housing", "Checking", "Landlord")
            },
            rule: Schedule {
                every: 1,
                interval: Interval::Month,
                until: Some(NaiveDate::from_ymd_opt(2027, 2, 24).unwrap()),
            },
        };
        store
            .create_repeat(&draft, NaiveDate::from_ymd_opt(2026, 12, 14).unwrap())
            .await
            .unwrap();
        assert!(
            store
                .transactions()
                .await
                .unwrap()
                .iter()
                .all(|t| !t.from_cleared && !t.to_cleared)
        );
    }
}
