//! Integration tests for users, sign-in, sessions and the migration check on
//! [`Store`], against throwaway databases on the local test server.

#![cfg(feature = "testing")]
#![expect(clippy::unwrap_used, reason = "test helpers panic on setup failure")]

use txn_core::testing::{TEST_PASSWORD, TestDb};
use txn_core::{PasswordError, Store, StoreError, ValidationError};

/// Moves every session of the database back `days` days.
async fn age_sessions(store: &Store, days: i32) {
    sqlx::query(
        "UPDATE sessions SET last_used_at = last_used_at - make_interval(days => $1),
                             created_at = created_at - make_interval(days => $1)",
    )
    .bind(days)
    .execute(store.pool())
    .await
    .unwrap();
}

mod create_user {
    use super::*;

    #[tokio::test]
    async fn returns_the_trimmed_name() {
        let db = TestDb::new().await;
        let user = db
            .store()
            .create_user("  alice ", TEST_PASSWORD)
            .await
            .unwrap();
        assert_eq!(user.username, "alice");
    }

    #[tokio::test]
    async fn gives_the_user_other_and_start() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let names: Vec<_> = alice
            .categories()
            .await
            .unwrap()
            .into_iter()
            .map(|c| (c.name, c.is_protected))
            .collect();
        assert_eq!(names, [("Other".into(), true), ("Start".into(), true)]);
    }

    #[tokio::test]
    async fn refuses_a_taken_name_ignoring_case() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let err = db
            .store()
            .create_user("ALICE", TEST_PASSWORD)
            .await
            .unwrap_err();
        assert!(
            matches!(err, StoreError::Duplicate { kind: "user", .. }),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn refuses_a_blank_name() {
        let db = TestDb::new().await;
        let err = db
            .store()
            .create_user("  ", TEST_PASSWORD)
            .await
            .unwrap_err();
        assert!(
            matches!(err, StoreError::Validation(ValidationError::Blank(_))),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn refuses_a_short_password() {
        let db = TestDb::new().await;
        let err = db.store().create_user("alice", "short").await.unwrap_err();
        assert!(
            matches!(err, StoreError::Password(PasswordError::TooShort)),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn stores_an_argon2id_hash_not_the_password() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let hash: String = sqlx::query_scalar("SELECT password_hash FROM users")
            .fetch_one(db.store().pool())
            .await
            .unwrap();
        assert!(
            hash.starts_with("$argon2id$") && !hash.contains(TEST_PASSWORD),
            "{hash}"
        );
    }
}

mod users {
    use super::*;

    #[tokio::test]
    async fn lists_users_alphabetically_ignoring_case() {
        let db = TestDb::new().await;
        db.user("bob").await;
        db.user("Alice").await;
        let names: Vec<_> = db
            .store()
            .users()
            .await
            .unwrap()
            .into_iter()
            .map(|u| u.username)
            .collect();
        assert_eq!(names, ["Alice", "bob"]);
    }

    #[tokio::test]
    async fn user_finds_by_id() {
        let db = TestDb::new().await;
        let (alice, _) = db.user("alice").await;
        assert_eq!(db.store().user(alice.id).await.unwrap(), alice);
    }

    #[tokio::test]
    async fn user_with_unknown_id_is_not_found() {
        let db = TestDb::new().await;
        let err = db.store().user(txn_core::UserId(999)).await.unwrap_err();
        assert!(
            matches!(err, StoreError::NotFound { kind: "user", .. }),
            "{err:?}"
        );
    }
}

mod authenticate {
    use super::*;

    #[tokio::test]
    async fn accepts_the_password_ignoring_username_case() {
        let db = TestDb::new().await;
        let (alice, _) = db.user("alice").await;
        let user = db
            .store()
            .authenticate("ALICE", TEST_PASSWORD)
            .await
            .unwrap();
        assert_eq!(user, alice);
    }

    #[tokio::test]
    async fn refuses_a_wrong_password() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let err = db
            .store()
            .authenticate("alice", "password124")
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::BadLogin), "{err:?}");
    }

    #[tokio::test]
    async fn refuses_an_unknown_user() {
        let db = TestDb::new().await;
        let err = db
            .store()
            .authenticate("nobody", TEST_PASSWORD)
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::BadLogin), "{err:?}");
    }

    #[tokio::test]
    async fn bad_login_message_is_shared() {
        assert_eq!(
            StoreError::BadLogin.to_string(),
            txn_core::messages::BAD_LOGIN
        );
    }
}

mod set_password {
    use super::*;

    #[tokio::test]
    async fn new_password_signs_in() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let store = db.store();
        store.set_password("Alice", "brand-new-pw").await.unwrap();
        assert!(store.authenticate("alice", "brand-new-pw").await.is_ok());
    }

    #[tokio::test]
    async fn old_password_stops_working() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let store = db.store();
        store.set_password("alice", "brand-new-pw").await.unwrap();
        let err = store
            .authenticate("alice", TEST_PASSWORD)
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::BadLogin), "{err:?}");
    }

    #[tokio::test]
    async fn signs_the_user_out_everywhere() {
        let db = TestDb::new().await;
        let (alice, _) = db.user("alice").await;
        let store = db.store();
        let token = store.create_session(alice.id).await.unwrap();
        store.set_password("alice", "brand-new-pw").await.unwrap();
        assert_eq!(store.session_user(token.as_str()).await.unwrap(), None);
    }

    #[tokio::test]
    async fn unknown_user_is_not_found() {
        let db = TestDb::new().await;
        let err = db
            .store()
            .set_password("nobody", "brand-new-pw")
            .await
            .unwrap_err();
        assert!(
            matches!(err, StoreError::UserNotFound { ref username } if username == "nobody"),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn refuses_a_short_password() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let err = db.store().set_password("alice", "short").await.unwrap_err();
        assert!(
            matches!(err, StoreError::Password(PasswordError::TooShort)),
            "{err:?}"
        );
    }
}

mod change_password {
    use super::*;

    #[tokio::test]
    async fn changes_it_with_the_right_current_password() {
        let db = TestDb::new().await;
        let (alice, _) = db.user("alice").await;
        let store = db.store();
        store
            .change_password(alice.id, TEST_PASSWORD, "brand-new-pw")
            .await
            .unwrap();
        assert!(store.authenticate("alice", "brand-new-pw").await.is_ok());
    }

    #[tokio::test]
    async fn wrong_current_password_is_a_bad_login() {
        let db = TestDb::new().await;
        let (alice, _) = db.user("alice").await;
        let err = db
            .store()
            .change_password(alice.id, "not-my-password", "brand-new-pw")
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::BadLogin), "{err:?}");
    }

    #[tokio::test]
    async fn wrong_current_password_keeps_the_old_one() {
        let db = TestDb::new().await;
        let (alice, _) = db.user("alice").await;
        let store = db.store();
        let _ = store
            .change_password(alice.id, "not-my-password", "brand-new-pw")
            .await;
        assert!(store.authenticate("alice", TEST_PASSWORD).await.is_ok());
    }

    #[tokio::test]
    async fn refuses_a_short_new_password() {
        let db = TestDb::new().await;
        let (alice, _) = db.user("alice").await;
        let err = db
            .store()
            .change_password(alice.id, TEST_PASSWORD, "short")
            .await
            .unwrap_err();
        assert!(
            matches!(err, StoreError::Password(PasswordError::TooShort)),
            "{err:?}"
        );
    }
}

mod delete_user {
    use txn_core::{Money, TransactionDraft};

    use super::*;

    #[tokio::test]
    async fn removes_the_user_with_all_their_data() {
        let db = TestDb::new().await;
        let (alice, data) = db.user("alice").await;
        let store = db.store();
        data.create_transaction(&TransactionDraft {
            date: chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
            memo: "Rent".into(),
            amount: Money::from_cents(100_000),
            category: "Housing".into(),
            from_account: "Checking".into(),
            to_account: "Landlord".into(),
            from_cleared: false,
            to_cleared: false,
        })
        .await
        .unwrap();
        data.save_settings(&txn_core::UserSettings::default())
            .await
            .unwrap();
        store.create_session(alice.id).await.unwrap();

        store.delete_user("ALICE").await.unwrap();

        let mut left = Vec::new();
        for table in [
            "users",
            "sessions",
            "user_settings",
            "categories",
            "accounts",
            "transactions",
        ] {
            let count: i64 =
                sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
                    .fetch_one(store.pool())
                    .await
                    .unwrap();
            left.push((table, count));
        }
        assert!(left.iter().all(|(_, count)| *count == 0), "{left:?}");
    }

    #[tokio::test]
    async fn leaves_other_users_alone() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let (_, bob) = db.user("bob").await;
        bob.create_category("Food").await.unwrap();
        db.store().delete_user("alice").await.unwrap();
        assert_eq!(bob.categories().await.unwrap().len(), 3);
    }

    #[tokio::test]
    async fn unknown_user_is_not_found() {
        let db = TestDb::new().await;
        let err = db.store().delete_user("nobody").await.unwrap_err();
        assert!(matches!(err, StoreError::UserNotFound { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn built_in_categories_still_refuse_a_direct_delete() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let result = sqlx::query("DELETE FROM categories WHERE is_protected")
            .execute(db.store().pool())
            .await;
        assert!(result.is_err(), "{result:?}");
    }
}

mod sessions {
    use super::*;

    #[tokio::test]
    async fn token_finds_its_user() {
        let db = TestDb::new().await;
        let (alice, _) = db.user("alice").await;
        let store = db.store();
        let token = store.create_session(alice.id).await.unwrap();
        assert_eq!(
            store.session_user(token.as_str()).await.unwrap(),
            Some(alice)
        );
    }

    #[tokio::test]
    async fn unknown_token_finds_nobody() {
        let db = TestDb::new().await;
        assert_eq!(db.store().session_user("abc").await.unwrap(), None);
    }

    #[tokio::test]
    async fn only_the_hash_is_stored() {
        let db = TestDb::new().await;
        let (alice, _) = db.user("alice").await;
        let store = db.store();
        let token = store.create_session(alice.id).await.unwrap();
        let stored: Vec<u8> = sqlx::query_scalar("SELECT token_hash FROM sessions")
            .fetch_one(store.pool())
            .await
            .unwrap();
        assert_ne!(stored, token.as_str().as_bytes());
    }

    #[tokio::test]
    async fn deleted_session_finds_nobody() {
        let db = TestDb::new().await;
        let (alice, _) = db.user("alice").await;
        let store = db.store();
        let token = store.create_session(alice.id).await.unwrap();
        store.delete_session(token.as_str()).await.unwrap();
        assert_eq!(store.session_user(token.as_str()).await.unwrap(), None);
    }

    #[tokio::test]
    async fn expires_after_thirty_idle_days() {
        let db = TestDb::new().await;
        let (alice, _) = db.user("alice").await;
        let store = db.store();
        let token = store.create_session(alice.id).await.unwrap();
        age_sessions(&store, txn_core::SESSION_IDLE_DAYS).await;
        assert_eq!(store.session_user(token.as_str()).await.unwrap(), None);
    }

    #[tokio::test]
    async fn still_valid_after_twenty_nine_idle_days() {
        let db = TestDb::new().await;
        let (alice, _) = db.user("alice").await;
        let store = db.store();
        let token = store.create_session(alice.id).await.unwrap();
        age_sessions(&store, 29).await;
        assert!(store.session_user(token.as_str()).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn use_restarts_the_idle_time() {
        let db = TestDb::new().await;
        let (alice, _) = db.user("alice").await;
        let store = db.store();
        let token = store.create_session(alice.id).await.unwrap();
        age_sessions(&store, 29).await;
        store.session_user(token.as_str()).await.unwrap();
        age_sessions(&store, 2).await;
        assert!(store.session_user(token.as_str()).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn delete_expired_removes_only_old_sessions() {
        let db = TestDb::new().await;
        let (alice, _) = db.user("alice").await;
        let store = db.store();
        store.create_session(alice.id).await.unwrap();
        age_sessions(&store, 31).await;
        let fresh = store.create_session(alice.id).await.unwrap();
        let deleted = store.delete_expired_sessions().await.unwrap();
        assert_eq!(
            (
                deleted,
                store.session_user(fresh.as_str()).await.unwrap().is_some()
            ),
            (1, true)
        );
    }

    #[tokio::test]
    async fn delete_other_sessions_keeps_the_current_one() {
        let db = TestDb::new().await;
        let (alice, _) = db.user("alice").await;
        let store = db.store();
        let other = store.create_session(alice.id).await.unwrap();
        let current = store.create_session(alice.id).await.unwrap();
        store
            .delete_other_sessions(alice.id, current.as_str())
            .await
            .unwrap();
        assert_eq!(
            (
                store.session_user(other.as_str()).await.unwrap().is_some(),
                store
                    .session_user(current.as_str())
                    .await
                    .unwrap()
                    .is_some()
            ),
            (false, true)
        );
    }

    #[tokio::test]
    async fn delete_other_sessions_leaves_other_users_alone() {
        let db = TestDb::new().await;
        let (alice, _) = db.user("alice").await;
        let (bob, _) = db.user("bob").await;
        let store = db.store();
        let current = store.create_session(alice.id).await.unwrap();
        let bobs = store.create_session(bob.id).await.unwrap();
        store
            .delete_other_sessions(alice.id, current.as_str())
            .await
            .unwrap();
        assert!(store.session_user(bobs.as_str()).await.unwrap().is_some());
    }
}

mod signed_in_devices {
    use super::*;

    #[tokio::test]
    async fn lists_the_users_live_sessions_with_their_labels() {
        let db = TestDb::new().await;
        let (alice, data) = db.user("alice").await;
        let store = db.store();
        let current = store
            .create_session_with(alice.id, None, Some("Firefox on Windows"))
            .await
            .unwrap();
        store
            .create_session_with(alice.id, None, Some("Terminal (txn-tui)"))
            .await
            .unwrap();
        let devices = data.signed_in_devices(current.as_str()).await.unwrap();
        let labels: Vec<_> = devices
            .iter()
            .map(|d| (d.label.as_str(), d.current))
            .collect();
        assert_eq!(
            labels,
            [("Firefox on Windows", true), ("Terminal (txn-tui)", false)]
        );
    }

    #[tokio::test]
    async fn the_current_session_comes_first_then_the_most_recently_used() {
        let db = TestDb::new().await;
        let (alice, data) = db.user("alice").await;
        let store = db.store();
        store
            .create_session_with(alice.id, None, Some("Old"))
            .await
            .unwrap();
        store
            .create_session_with(alice.id, None, Some("Newer"))
            .await
            .unwrap();
        sqlx::query(
            "UPDATE sessions SET last_used_at = now() - interval '3 days' WHERE label = 'Old'",
        )
        .execute(store.pool())
        .await
        .unwrap();
        let current = store
            .create_session_with(alice.id, None, Some("Current"))
            .await
            .unwrap();
        sqlx::query(
            "UPDATE sessions SET last_used_at = now() - interval '5 days' WHERE label = 'Current'",
        )
        .execute(store.pool())
        .await
        .unwrap();
        let devices = data.signed_in_devices(current.as_str()).await.unwrap();
        let labels: Vec<_> = devices.iter().map(|d| d.label.as_str()).collect();
        assert_eq!(labels, ["Current", "Newer", "Old"]);
    }

    #[tokio::test]
    async fn a_session_without_a_label_is_an_unknown_device() {
        let db = TestDb::new().await;
        let (alice, data) = db.user("alice").await;
        let current = db.store().create_session(alice.id).await.unwrap();
        let devices = data.signed_in_devices(current.as_str()).await.unwrap();
        assert_eq!(devices[0].label, "Unknown device");
    }

    #[tokio::test]
    async fn leaves_out_expired_sessions() {
        let db = TestDb::new().await;
        let (alice, data) = db.user("alice").await;
        let store = db.store();
        store.create_session(alice.id).await.unwrap();
        age_sessions(&store, txn_core::SESSION_IDLE_DAYS).await;
        let current = store.create_session(alice.id).await.unwrap();
        let devices = data.signed_in_devices(current.as_str()).await.unwrap();
        assert_eq!(devices.len(), 1);
    }

    #[tokio::test]
    async fn leaves_out_other_users_sessions() {
        let db = TestDb::new().await;
        let (alice, data) = db.user("alice").await;
        let (bob, _) = db.user("bob").await;
        let store = db.store();
        let current = store.create_session(alice.id).await.unwrap();
        store.create_session(bob.id).await.unwrap();
        let devices = data.signed_in_devices(current.as_str()).await.unwrap();
        assert_eq!(devices.len(), 1);
    }

    #[tokio::test]
    async fn signing_out_the_others_leaves_only_this_one() {
        let db = TestDb::new().await;
        let (alice, data) = db.user("alice").await;
        let store = db.store();
        store.create_session(alice.id).await.unwrap();
        store.create_session(alice.id).await.unwrap();
        let current = store.create_session(alice.id).await.unwrap();
        let ended = store
            .delete_other_sessions(alice.id, current.as_str())
            .await
            .unwrap();
        let left = data.signed_in_devices(current.as_str()).await.unwrap();
        assert_eq!((ended, left.len(), left[0].current), (2, 1, true));
    }
}

mod migrations {
    use super::*;

    #[tokio::test]
    async fn migrated_database_is_up_to_date() {
        let db = TestDb::new().await;
        assert!(db.store().check_migrations().await.is_ok());
    }

    #[tokio::test]
    async fn bills_table_is_dropped() {
        let db = TestDb::new().await;
        let bills: Option<String> = sqlx::query_scalar("SELECT to_regclass('bills')::text")
            .fetch_one(db.store().pool())
            .await
            .unwrap();
        assert_eq!(bills, None);
    }

    #[tokio::test]
    async fn never_migrated_database_is_out_of_date() {
        let db = TestDb::unmigrated().await;
        let err = db.store().check_migrations().await.unwrap_err();
        assert!(matches!(err, StoreError::SchemaOutOfDate), "{err:?}");
    }

    #[tokio::test]
    async fn missing_migration_is_out_of_date() {
        let db = TestDb::new().await;
        sqlx::query("DELETE FROM _sqlx_migrations")
            .execute(db.store().pool())
            .await
            .unwrap();
        let err = db.store().check_migrations().await.unwrap_err();
        assert!(matches!(err, StoreError::SchemaOutOfDate), "{err:?}");
    }

    #[tokio::test]
    async fn changed_migration_is_out_of_date() {
        let db = TestDb::new().await;
        sqlx::query("UPDATE _sqlx_migrations SET checksum = '\\x00'")
            .execute(db.store().pool())
            .await
            .unwrap();
        let err = db.store().check_migrations().await.unwrap_err();
        assert!(matches!(err, StoreError::SchemaOutOfDate), "{err:?}");
    }

    #[tokio::test]
    async fn connect_does_not_migrate() {
        let db = TestDb::unmigrated().await;
        let url = format!("{}/{}", txn_core::testing::TEST_SERVER_URL, db.name());
        let store = Store::connect(&url).await.unwrap();
        let err = store.check_migrations().await.unwrap_err();
        store.close().await;
        assert!(matches!(err, StoreError::SchemaOutOfDate), "{err:?}");
    }

    #[test]
    fn out_of_date_message_names_the_admin_command() {
        assert!(
            StoreError::SchemaOutOfDate
                .to_string()
                .contains("txn-admin migrate")
        );
    }
}
