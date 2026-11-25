//! Integration tests for [`txn_core::Store`] against a real Postgres.
//!
//! Each test gets a throwaway, migrated database on the `DATABASE_TEST_URL`
//! server via [`TestDb`]; the database is dropped when the test ends.

#![cfg(feature = "testing")]
#![expect(clippy::unwrap_used, reason = "test helpers panic on setup failure")]

use chrono::NaiveDate;
use txn_core::testing::TestDb;
use txn_core::{
    BillDraft, CategoryId, Money, OTHER_CATEGORY, Store, StoreError, TransactionDraft,
    ValidationError,
};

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

async fn store_with_category(db: &TestDb, name: &str) -> (Store, CategoryId) {
    let store = db.store();
    let category = store.create_category(name).await.unwrap();
    (store, category.id)
}

async fn category_names(store: &Store) -> Vec<String> {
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

    #[tokio::test]
    async fn starts_with_protected_other() {
        let db = TestDb::new().await;
        let store = db.store();
        let names: Vec<_> = store
            .categories()
            .await
            .unwrap()
            .into_iter()
            .map(|c| (c.name, c.is_protected))
            .collect();
        assert_eq!(names, [(OTHER_CATEGORY.to_owned(), true)]);
    }

    #[tokio::test]
    async fn other_category_is_found() {
        let db = TestDb::new().await;
        let other = db.store().other_category().await.unwrap();
        assert_eq!(other.name, OTHER_CATEGORY);
    }

    #[tokio::test]
    async fn lists_alphabetically_ignoring_case() {
        let db = TestDb::new().await;
        let store = db.store();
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
        assert_eq!(names, ["Automotive", "Groceries", "Other", "utilities"]);
    }

    #[tokio::test]
    async fn create_trims_name() {
        let db = TestDb::new().await;
        let created = db.store().create_category("  Gas ").await.unwrap();
        assert_eq!(created.name, "Gas");
    }

    #[tokio::test]
    async fn create_rejects_blank_name() {
        let db = TestDb::new().await;
        let err = db.store().create_category(" ").await.unwrap_err();
        assert!(
            matches!(err, StoreError::Validation(ValidationError::Blank(_))),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn create_rejects_duplicate_ignoring_case() {
        let db = TestDb::new().await;
        let store = db.store();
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
        let store = db.store();
        let other = store.other_category().await.unwrap();
        let err = store.rename_category(other.id, "Misc").await.unwrap_err();
        assert!(matches!(err, StoreError::ProtectedCategory), "{err:?}");
    }

    #[tokio::test]
    async fn rename_missing_is_not_found() {
        let db = TestDb::new().await;
        let err = db
            .store()
            .rename_category(CategoryId(999), "X")
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::NotFound { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn delete_rejects_protected() {
        let db = TestDb::new().await;
        let store = db.store();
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
        let store = db.store();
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
        let store = db.store();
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
        let store = db.store();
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
        let store = db.store();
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
        let store = db.store();
        let saved = store
            .create_transaction(&draft(" Car Insurance ", "A", "B"))
            .await
            .unwrap();
        assert_eq!(
            (saved.category.name.as_str(), category_names(&store).await),
            (
                "Car Insurance",
                vec!["Car Insurance".to_owned(), OTHER_CATEGORY.to_owned()]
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
            (id, 2)
        );
    }

    #[tokio::test]
    async fn blank_category_saves_as_other() {
        let db = TestDb::new().await;
        let store = db.store();
        let saved = store
            .create_transaction(&draft("  ", "A", "B"))
            .await
            .unwrap();
        assert!(saved.category.is_protected);
    }

    #[tokio::test]
    async fn other_matches_ignoring_case() {
        let db = TestDb::new().await;
        let store = db.store();
        let saved = store
            .create_transaction(&draft("other", "A", "B"))
            .await
            .unwrap();
        assert_eq!(saved.category.name, OTHER_CATEGORY);
    }

    #[tokio::test]
    async fn invalid_draft_creates_no_accounts() {
        let db = TestDb::new().await;
        let store = db.store();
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
        let store = db.store();
        let _ = store
            .update_transaction(txn_core::TransactionId(999), &draft("New", "A", "B"))
            .await;
        assert_eq!(
            (
                store.accounts().await.unwrap().len(),
                category_names(&store).await
            ),
            (0, vec![OTHER_CATEGORY.to_owned()])
        );
    }

    #[tokio::test]
    async fn list_is_newest_date_first() {
        let db = TestDb::new().await;
        let store = db.store();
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
        let store = db.store();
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
        let store = db.store();
        let err = store
            .update_transaction(txn_core::TransactionId(999), &draft("Utilities", "A", "B"))
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::NotFound { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn delete_removes_transaction() {
        let db = TestDb::new().await;
        let store = db.store();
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
        let err = db
            .store()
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
        let store = db.store();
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
        let store = db.store();
        let saved = store.create_bill(&bill("Streaming")).await.unwrap();
        assert_eq!(saved.category.name, "Streaming");
    }

    #[tokio::test]
    async fn update_can_move_to_new_category() {
        let db = TestDb::new().await;
        let store = db.store();
        let saved = store.create_bill(&bill("Streaming")).await.unwrap();
        let updated = store.update_bill(saved.id, &bill("Music")).await.unwrap();
        assert_eq!(updated.category.name, "Music");
    }

    #[tokio::test]
    async fn create_rejects_duplicate_memo() {
        let db = TestDb::new().await;
        let store = db.store();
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
        let store = db.store();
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
        let store = db.store();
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
        let store = db.store();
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
        let store = db.store();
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
            (2, 3, 1, 1)
        );
    }
}

mod accounts {
    use super::*;
    use txn_core::api::AccountUpdate;

    #[tokio::test]
    async fn account_finds_by_id() {
        let db = TestDb::new().await;
        let store = db.store();
        let saved = store
            .create_transaction(&draft("Groceries", "Card", "Wegmans"))
            .await
            .unwrap();
        assert_eq!(store.account(saved.to.id).await.unwrap().name, "Wegmans");
    }

    #[tokio::test]
    async fn account_missing_is_not_found() {
        let db = TestDb::new().await;
        let err = db
            .store()
            .account(txn_core::AccountId(9))
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::NotFound { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn update_account_sets_name_and_tracked() {
        let db = TestDb::new().await;
        let store = db.store();
        let saved = store
            .create_transaction(&draft("Groceries", "Card", "Wegmans"))
            .await
            .unwrap();
        let update = AccountUpdate {
            name: Some("Wegmans Store".into()),
            tracked: Some(false),
        };
        let updated = store.update_account(saved.to.id, &update).await.unwrap();
        assert_eq!(
            (updated.name.as_str(), updated.tracked),
            ("Wegmans Store", false)
        );
    }

    #[tokio::test]
    async fn update_account_with_nothing_set_is_unchanged() {
        let db = TestDb::new().await;
        let store = db.store();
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
        let store = db.store();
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
        let store = db.store();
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
        let store = db.store();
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
        let store = db.store();
        let saved = store
            .create_transaction(&draft("Groceries", "Card", "Wegmans"))
            .await
            .unwrap();
        assert!(saved.to.tracked);
    }

    #[tokio::test]
    async fn rename_changes_name_on_transactions() {
        let db = TestDb::new().await;
        let store = db.store();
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
        let store = db.store();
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
        }
    }

    async fn tracked(store: &Store, name: &str) -> Option<bool> {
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
        let store = db.store();
        assert_eq!(store.import_transactions(&batch()).await.unwrap(), 2);
    }

    #[tokio::test]
    async fn saved_transactions_are_listed() {
        let db = TestDb::new().await;
        let store = db.store();
        store.import_transactions(&batch()).await.unwrap();
        assert_eq!(store.transactions().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn creates_listed_new_accounts_untracked() {
        let db = TestDb::new().await;
        let store = db.store();
        store.import_transactions(&batch()).await.unwrap();
        assert_eq!(tracked(&store, "Starbucks").await, Some(false));
    }

    #[tokio::test]
    async fn creates_other_new_accounts_tracked() {
        let db = TestDb::new().await;
        let store = db.store();
        store.import_transactions(&batch()).await.unwrap();
        assert_eq!(tracked(&store, "Employer").await, Some(true));
    }

    #[tokio::test]
    async fn leaves_existing_accounts_tracking_alone() {
        let db = TestDb::new().await;
        let store = db.store();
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
        let store = db.store();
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
        let store = db.store();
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
