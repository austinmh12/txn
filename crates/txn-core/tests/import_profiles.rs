//! Integration tests for import profiles ([`txn_core::UserStore::import_profiles`],
//! `save_import_profile`, `delete_import_profile`) against throwaway
//! databases on the local test server.

#![cfg(feature = "testing")]
#![expect(clippy::unwrap_used, reason = "test helpers panic on setup failure")]

use txn_core::import::{ColumnMap, CsvOptions, Field};
use txn_core::import_profiles::{ImportProfile, ImportProfileDraft, ProfileError};
use txn_core::testing::TestDb;
use txn_core::{ImportProfileId, StoreError, UserStore, ValidationError};

fn columns() -> ColumnMap {
    let mut columns = ColumnMap::default();
    columns.set(Field::Date, Some(0));
    columns.set(Field::Description, Some(2));
    columns.set(Field::Amount, Some(3));
    columns
}

fn draft(name: &str, skip: usize, account: &str) -> ImportProfileDraft {
    ImportProfileDraft::new(
        name,
        CsvOptions {
            has_header: true,
            skip_rows: skip,
        },
        columns(),
        account,
    )
}

/// `(name, skip_rows, default account)` of every profile.
async fn listed(store: &UserStore) -> Vec<(String, usize, String)> {
    store
        .import_profiles()
        .await
        .unwrap()
        .into_iter()
        .map(|p| (p.name, p.options.skip_rows, p.default_account))
        .collect()
}

mod save {
    use super::*;

    #[tokio::test]
    async fn saves_and_returns_the_profile() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let saved = alice
            .save_import_profile(&draft(" Chase checking ", 2, "Checking"))
            .await
            .unwrap();
        assert_eq!(
            (saved.replaced, saved.profile.draft()),
            (false, draft("Chase checking", 2, "Checking"))
        );
        assert_eq!(alice.import_profiles().await.unwrap(), vec![saved.profile]);
    }

    #[tokio::test]
    async fn lists_by_name_ignoring_case() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        for name in ["chase", "Amex", "Bank"] {
            alice
                .save_import_profile(&draft(name, 0, ""))
                .await
                .unwrap();
        }
        let names: Vec<String> = listed(&alice).await.into_iter().map(|p| p.0).collect();
        assert_eq!(names, ["Amex", "Bank", "chase"]);
    }

    #[tokio::test]
    async fn the_same_name_ignoring_case_replaces_it() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let first = alice
            .save_import_profile(&draft("Chase", 1, "Checking"))
            .await
            .unwrap();
        let second = alice
            .save_import_profile(&draft("CHASE", 4, "Savings"))
            .await
            .unwrap();
        assert_eq!(
            (second.replaced, second.profile.id),
            (true, first.profile.id)
        );
        assert_eq!(
            listed(&alice).await,
            [("CHASE".into(), 4, "Savings".into())]
        );
    }

    #[tokio::test]
    async fn refuses_a_blank_name() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let error = alice.save_import_profile(&draft("  ", 0, "")).await;
        assert!(matches!(
            error,
            Err(StoreError::Validation(ValidationError::ImportProfile(
                ProfileError::MissingName
            )))
        ));
    }

    #[tokio::test]
    async fn refuses_missing_columns() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let mut bad = draft("Chase", 0, "");
        bad.columns.set(Field::Date, None);
        let error = alice.save_import_profile(&bad).await;
        assert!(matches!(
            error,
            Err(StoreError::Validation(ValidationError::ImportProfile(
                ProfileError::MissingColumns
            )))
        ));
        assert_eq!(listed(&alice).await.len(), 0);
    }

    #[tokio::test]
    async fn bumps_the_data_version_without_a_restore_point() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let before = alice.data_version().await.unwrap();
        alice
            .save_import_profile(&draft("Chase", 0, ""))
            .await
            .unwrap();
        assert_eq!(alice.data_version().await.unwrap(), before + 1);
        assert_eq!(alice.undo_points().await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn is_in_the_snapshot() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let saved = alice
            .save_import_profile(&draft("Chase", 0, ""))
            .await
            .unwrap();
        let snapshot = alice.snapshot().await.unwrap();
        assert_eq!(snapshot.import_profiles, vec![saved.profile]);
    }
}

mod delete {
    use super::*;

    #[tokio::test]
    async fn deletes_and_returns_it() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let saved = alice
            .save_import_profile(&draft("Chase", 0, ""))
            .await
            .unwrap();
        let deleted = alice.delete_import_profile(saved.profile.id).await.unwrap();
        assert_eq!(deleted, saved.profile);
        assert_eq!(listed(&alice).await.len(), 0);
    }

    #[tokio::test]
    async fn a_missing_one_is_not_found() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let error = alice.delete_import_profile(ImportProfileId(999)).await;
        assert!(matches!(
            error,
            Err(StoreError::NotFound {
                kind: "import profile",
                ..
            })
        ));
    }
}

mod isolation {
    use super::*;

    #[tokio::test]
    async fn users_have_their_own_profiles_and_names() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let (_, bob) = db.user("bob").await;
        alice
            .save_import_profile(&draft("Chase", 1, ""))
            .await
            .unwrap();
        let bobs = bob
            .save_import_profile(&draft("chase", 2, ""))
            .await
            .unwrap();
        assert!(!bobs.replaced);
        assert_eq!(listed(&alice).await, [("Chase".into(), 1, String::new())]);
    }

    #[tokio::test]
    async fn another_users_profile_is_not_found() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let (_, bob) = db.user("bob").await;
        let saved = alice
            .save_import_profile(&draft("Chase", 0, ""))
            .await
            .unwrap();
        assert!(matches!(
            bob.delete_import_profile(saved.profile.id).await,
            Err(StoreError::NotFound { .. })
        ));
        assert_eq!(listed(&alice).await.len(), 1);
    }
}

mod backup {
    use super::*;

    async fn profiles(store: &UserStore) -> Vec<ImportProfileDraft> {
        store
            .import_profiles()
            .await
            .unwrap()
            .iter()
            .map(ImportProfile::draft)
            .collect()
    }

    #[tokio::test]
    async fn backup_carries_profiles_and_restore_replaces_them() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let (_, bob) = db.user("bob").await;
        alice
            .save_import_profile(&draft("Chase", 1, "Checking"))
            .await
            .unwrap();
        bob.save_import_profile(&draft("Old", 0, "")).await.unwrap();
        let backup = alice.backup().await.unwrap();
        assert_eq!(backup.import_profiles, vec![draft("Chase", 1, "Checking")]);
        bob.restore(&backup).await.unwrap();
        assert_eq!(profiles(&bob).await, vec![draft("Chase", 1, "Checking")]);
    }

    #[tokio::test]
    async fn delete_all_data_keeps_them() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        alice
            .save_import_profile(&draft("Chase", 1, ""))
            .await
            .unwrap();
        alice.reset_all().await.unwrap();
        assert_eq!(listed(&alice).await.len(), 1);
    }

    #[tokio::test]
    async fn undo_leaves_them_alone() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let food = alice.create_category("Food").await.unwrap();
        alice.delete_category(food.id).await.unwrap();
        alice
            .save_import_profile(&draft("Chase", 1, ""))
            .await
            .unwrap();
        let point = alice.undo_points().await.unwrap()[0].id;
        alice.undo(point).await.unwrap();
        assert_eq!(listed(&alice).await.len(), 1);
    }
}
