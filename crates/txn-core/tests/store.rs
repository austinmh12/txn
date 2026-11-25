//! Integration tests for [`txn_core::Store`] against a real Postgres.
//!
//! `#[sqlx::test]` creates a throwaway database per test (from `DATABASE_URL`)
//! and applies the crate's migrations.

#![cfg(feature = "db")]
#![expect(clippy::unwrap_used, reason = "test helpers panic on setup failure")]

use chrono::NaiveDate;
use sqlx::PgPool;
use txn_core::{
    BillDraft, CategoryId, Money, OTHER_CATEGORY, Store, StoreError, TransactionDraft,
    ValidationError,
};

fn date(d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, d).unwrap()
}

fn draft(category_id: CategoryId, from: &str, to: &str) -> TransactionDraft {
    TransactionDraft {
        date: date(24),
        memo: "Nat Grid".into(),
        amount: Money::from_cents(20_082),
        category_id,
        from_account: from.into(),
        to_account: to.into(),
    }
}

fn bill(category_id: CategoryId) -> BillDraft {
    BillDraft {
        memo: "Spotify".into(),
        amount: Money::from_cents(2199),
        category_id,
        from_account: Some("Empower Checking".into()),
        to_account: None,
    }
}

async fn store_with_category(pool: PgPool, name: &str) -> (Store, CategoryId) {
    let store = Store::new(pool);
    let category = store.create_category(name).await.unwrap();
    (store, category.id)
}

mod categories {
    use super::*;

    #[sqlx::test]
    async fn starts_with_protected_other(pool: PgPool) {
        let store = Store::new(pool);
        let names: Vec<_> = store
            .categories()
            .await
            .unwrap()
            .into_iter()
            .map(|c| (c.name, c.is_protected))
            .collect();
        assert_eq!(names, [(OTHER_CATEGORY.to_owned(), true)]);
    }

    #[sqlx::test]
    async fn other_category_is_found(pool: PgPool) {
        let other = Store::new(pool).other_category().await.unwrap();
        assert_eq!(other.name, OTHER_CATEGORY);
    }

    #[sqlx::test]
    async fn lists_alphabetically_ignoring_case(pool: PgPool) {
        let store = Store::new(pool);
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

    #[sqlx::test]
    async fn create_trims_name(pool: PgPool) {
        let created = Store::new(pool).create_category("  Gas ").await.unwrap();
        assert_eq!(created.name, "Gas");
    }

    #[sqlx::test]
    async fn create_rejects_blank_name(pool: PgPool) {
        let err = Store::new(pool).create_category(" ").await.unwrap_err();
        assert!(
            matches!(err, StoreError::Validation(ValidationError::Blank(_))),
            "{err:?}"
        );
    }

    #[sqlx::test]
    async fn create_rejects_duplicate_ignoring_case(pool: PgPool) {
        let store = Store::new(pool);
        store.create_category("Gas").await.unwrap();
        let err = store.create_category("GAS").await.unwrap_err();
        assert!(matches!(err, StoreError::Duplicate { .. }), "{err:?}");
    }

    #[sqlx::test]
    async fn rename_changes_name(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Gas").await;
        let renamed = store.rename_category(id, "Fuel").await.unwrap();
        assert_eq!(renamed.name, "Fuel");
    }

    #[sqlx::test]
    async fn rename_rejects_protected(pool: PgPool) {
        let store = Store::new(pool);
        let other = store.other_category().await.unwrap();
        let err = store.rename_category(other.id, "Misc").await.unwrap_err();
        assert!(matches!(err, StoreError::ProtectedCategory), "{err:?}");
    }

    #[sqlx::test]
    async fn rename_missing_is_not_found(pool: PgPool) {
        let err = Store::new(pool)
            .rename_category(CategoryId(999), "X")
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::NotFound { .. }), "{err:?}");
    }

    #[sqlx::test]
    async fn delete_rejects_protected(pool: PgPool) {
        let store = Store::new(pool);
        let other = store.other_category().await.unwrap();
        let err = store.delete_category(other.id).await.unwrap_err();
        assert!(matches!(err, StoreError::ProtectedCategory), "{err:?}");
    }

    #[sqlx::test]
    async fn delete_removes_category(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Gas").await;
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

    #[sqlx::test]
    async fn delete_moves_transactions_to_other(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Utilities").await;
        store
            .create_transaction(&draft(id, "Empower Checking", "Nat Grid"))
            .await
            .unwrap();
        store.delete_category(id).await.unwrap();
        let txns = store.transactions().await.unwrap();
        assert_eq!(txns[0].category.name, OTHER_CATEGORY);
    }

    #[sqlx::test]
    async fn delete_moves_bills_to_other(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Subscription").await;
        store.create_bill(&bill(id)).await.unwrap();
        store.delete_category(id).await.unwrap();
        let bills = store.bills().await.unwrap();
        assert_eq!(bills[0].category.name, OTHER_CATEGORY);
    }

    #[sqlx::test]
    async fn delete_reports_reassigned_transaction_count(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Utilities").await;
        for _ in 0..2 {
            store
                .create_transaction(&draft(id, "Empower Checking", "Nat Grid"))
                .await
                .unwrap();
        }
        assert_eq!(store.delete_category(id).await.unwrap(), 2);
    }
}

mod transactions {
    use super::*;

    #[sqlx::test]
    async fn create_returns_saved_transaction(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Utilities").await;
        let saved = store
            .create_transaction(&draft(id, "Empower Checking", "Nat Grid"))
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

    #[sqlx::test]
    async fn create_auto_creates_unknown_accounts(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Utilities").await;
        store
            .create_transaction(&draft(id, "Empower Checking", "Nat Grid"))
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

    #[sqlx::test]
    async fn create_reuses_existing_account_ignoring_case(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Utilities").await;
        store
            .create_transaction(&draft(id, "Empower Checking", "Nat Grid"))
            .await
            .unwrap();
        let second = store
            .create_transaction(&draft(id, "empower checking ", "NAT GRID"))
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

    #[sqlx::test]
    async fn create_rejects_invalid_draft(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Utilities").await;
        let err = store
            .create_transaction(&draft(id, "Checking", "checking"))
            .await
            .unwrap_err();
        assert!(
            matches!(err, StoreError::Validation(ValidationError::SameAccount)),
            "{err:?}"
        );
    }

    #[sqlx::test]
    async fn create_rejects_unknown_category(pool: PgPool) {
        let store = Store::new(pool);
        let err = store
            .create_transaction(&draft(CategoryId(999), "A", "B"))
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::NotFound { .. }), "{err:?}");
    }

    #[sqlx::test]
    async fn invalid_draft_creates_no_accounts(pool: PgPool) {
        let store = Store::new(pool);
        let _ = store
            .create_transaction(&draft(CategoryId(999), "A", "B"))
            .await;
        assert_eq!(
            store.accounts().await.unwrap(),
            [] as [txn_core::Account; 0]
        );
    }

    #[sqlx::test]
    async fn list_is_newest_date_first(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Utilities").await;
        for day in [20, 26, 22] {
            let d = TransactionDraft {
                date: date(day),
                ..draft(id, "A", "B")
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

    #[sqlx::test]
    async fn update_replaces_fields(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Utilities").await;
        let saved = store
            .create_transaction(&draft(id, "A", "B"))
            .await
            .unwrap();
        let changed = TransactionDraft {
            amount: Money::from_cents(500),
            memo: "Changed".into(),
            ..draft(id, "A", "C")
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

    #[sqlx::test]
    async fn update_missing_is_not_found(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Utilities").await;
        let err = store
            .update_transaction(txn_core::TransactionId(999), &draft(id, "A", "B"))
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::NotFound { .. }), "{err:?}");
    }

    #[sqlx::test]
    async fn delete_removes_transaction(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Utilities").await;
        let saved = store
            .create_transaction(&draft(id, "A", "B"))
            .await
            .unwrap();
        store.delete_transaction(saved.id).await.unwrap();
        assert_eq!(
            store.transactions().await.unwrap(),
            [] as [txn_core::Transaction; 0]
        );
    }

    #[sqlx::test]
    async fn delete_missing_is_not_found(pool: PgPool) {
        let err = Store::new(pool)
            .delete_transaction(txn_core::TransactionId(1))
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::NotFound { .. }), "{err:?}");
    }
}

mod bills {
    use super::*;

    #[sqlx::test]
    async fn create_returns_saved_bill_with_optional_accounts(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Subscription").await;
        let saved = store.create_bill(&bill(id)).await.unwrap();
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

    #[sqlx::test]
    async fn create_rejects_duplicate_memo(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Subscription").await;
        store.create_bill(&bill(id)).await.unwrap();
        let dup = BillDraft {
            memo: "SPOTIFY".into(),
            ..bill(id)
        };
        let err = store.create_bill(&dup).await.unwrap_err();
        assert!(matches!(err, StoreError::Duplicate { .. }), "{err:?}");
    }

    #[sqlx::test]
    async fn update_can_clear_account(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Subscription").await;
        let saved = store.create_bill(&bill(id)).await.unwrap();
        let changed = BillDraft {
            from_account: None,
            to_account: Some("Spotify".into()),
            ..bill(id)
        };
        let updated = store.update_bill(saved.id, &changed).await.unwrap();
        assert_eq!(
            (updated.from, updated.to.map(|a| a.name)),
            (None, Some("Spotify".into()))
        );
    }

    #[sqlx::test]
    async fn list_is_alphabetical(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Subscription").await;
        for memo in ["Youtube", "discord", "Car"] {
            store
                .create_bill(&BillDraft {
                    memo: memo.into(),
                    ..bill(id)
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

    #[sqlx::test]
    async fn delete_removes_bill(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Subscription").await;
        let saved = store.create_bill(&bill(id)).await.unwrap();
        store.delete_bill(saved.id).await.unwrap();
        assert_eq!(store.bills().await.unwrap(), [] as [txn_core::Bill; 0]);
    }
}

mod snapshot {
    use super::*;

    #[sqlx::test]
    async fn loads_every_list(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Utilities").await;
        store
            .create_transaction(&draft(id, "Checking", "Grid"))
            .await
            .unwrap();
        store.create_bill(&bill(id)).await.unwrap();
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

    #[sqlx::test]
    async fn account_finds_by_id(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Groceries").await;
        let saved = store
            .create_transaction(&draft(id, "Card", "Wegmans"))
            .await
            .unwrap();
        assert_eq!(store.account(saved.to.id).await.unwrap().name, "Wegmans");
    }

    #[sqlx::test]
    async fn account_missing_is_not_found(pool: PgPool) {
        let err = Store::new(pool)
            .account(txn_core::AccountId(9))
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::NotFound { .. }), "{err:?}");
    }

    #[sqlx::test]
    async fn update_account_sets_name_and_tracked(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Groceries").await;
        let saved = store
            .create_transaction(&draft(id, "Card", "Wegmans"))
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

    #[sqlx::test]
    async fn update_account_with_nothing_set_is_unchanged(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Groceries").await;
        let saved = store
            .create_transaction(&draft(id, "Card", "Wegmans"))
            .await
            .unwrap();
        let updated = store
            .update_account(saved.to.id, &AccountUpdate::default())
            .await
            .unwrap();
        assert_eq!(updated, saved.to);
    }

    #[sqlx::test]
    async fn update_account_is_atomic_when_rename_fails(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Groceries").await;
        let saved = store
            .create_transaction(&draft(id, "Card", "Wegmans"))
            .await
            .unwrap();
        let update = AccountUpdate {
            name: Some("card".into()),
            tracked: Some(false),
        };
        let _ = store.update_account(saved.to.id, &update).await;
        assert!(store.account(saved.to.id).await.unwrap().tracked);
    }

    #[sqlx::test]
    async fn update_account_rejects_blank_name(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Groceries").await;
        let saved = store
            .create_transaction(&draft(id, "Card", "Wegmans"))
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

    #[sqlx::test]
    async fn set_tracked_updates_flag(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Groceries").await;
        let saved = store
            .create_transaction(&draft(id, "Card", "Wegmans"))
            .await
            .unwrap();
        let update = AccountUpdate {
            tracked: Some(false),
            ..AccountUpdate::default()
        };
        let updated = store.update_account(saved.to.id, &update).await.unwrap();
        assert!(!updated.tracked);
    }

    #[sqlx::test]
    async fn new_accounts_are_tracked(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Groceries").await;
        let saved = store
            .create_transaction(&draft(id, "Card", "Wegmans"))
            .await
            .unwrap();
        assert!(saved.to.tracked);
    }

    #[sqlx::test]
    async fn rename_changes_name_on_transactions(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Groceries").await;
        let saved = store
            .create_transaction(&draft(id, "Card", "Wegmans"))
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

    #[sqlx::test]
    async fn rename_rejects_duplicate(pool: PgPool) {
        let (store, id) = store_with_category(pool, "Groceries").await;
        let saved = store
            .create_transaction(&draft(id, "Card", "Wegmans"))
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
