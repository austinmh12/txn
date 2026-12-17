//! Two-factor sign-in in the store: setup, codes, recovery codes, challenges
//! and remembered devices, on throwaway databases of the test server.

#![expect(clippy::unwrap_used, reason = "tests")]

use chrono::{DateTime, Duration, Utc};
use txn_core::store::StoreError;
use txn_core::testing::{
    TEST_PASSWORD, TestDb, TwoFactorFixture, test_secret_key, totp_code, two_factor_setup_time,
};
use txn_core::two_factor::TwoFactorError;
use txn_core::{SecretKey, Store, User};

#[expect(
    clippy::unnecessary_wraps,
    reason = "the store takes the key as an Option"
)]
fn key() -> Option<&'static SecretKey> {
    static KEY: std::sync::OnceLock<SecretKey> = std::sync::OnceLock::new();
    Some(KEY.get_or_init(test_secret_key))
}

fn refused(result: Result<impl std::fmt::Debug, StoreError>) -> TwoFactorError {
    match result {
        Err(StoreError::TwoFactor(error)) => error,
        other => panic!("expected a two-factor refusal, got {other:?}"),
    }
}

/// "alice" with two-factor sign-in on.
async fn alice_with_2fa(db: &TestDb) -> (User, TwoFactorFixture) {
    let (alice, _) = db.user("alice").await;
    let fixture = db.enable_two_factor(alice.id).await;
    (alice, fixture)
}

fn later() -> DateTime<Utc> {
    two_factor_setup_time() + Duration::hours(1)
}

async fn challenge(store: &Store, user: &User) -> String {
    store
        .create_challenge(user.id, key())
        .await
        .unwrap()
        .challenge
}

mod setup {
    use super::*;

    #[tokio::test]
    async fn needs_the_server_key() {
        let db = TestDb::new().await;
        let (_, store) = db.user("alice").await;
        assert_eq!(
            refused(store.start_two_factor_setup(None).await),
            TwoFactorError::MissingSecretKey
        );
    }

    #[tokio::test]
    async fn gives_a_base32_key_and_uri() {
        let db = TestDb::new().await;
        let (_, store) = db.user("alice").await;
        let setup = store.start_two_factor_setup(key()).await.unwrap();
        assert_eq!(
            (
                setup.secret.len(),
                setup
                    .uri
                    .starts_with("otpauth://totp/Transactions:alice?secret=")
            ),
            (32, true)
        );
    }

    #[tokio::test]
    async fn is_not_on_until_confirmed() {
        let db = TestDb::new().await;
        let (alice, store) = db.user("alice").await;
        store.start_two_factor_setup(key()).await.unwrap();
        assert!(!db.store().two_factor_enabled(alice.id).await.unwrap());
    }

    #[tokio::test]
    async fn stores_the_key_encrypted() {
        let db = TestDb::new().await;
        let (alice, store) = db.user("alice").await;
        let setup = store.start_two_factor_setup(key()).await.unwrap();
        let raw = data_encoding_decode(&setup.secret);
        let stored: Vec<u8> = sqlx::query_scalar("SELECT totp_pending FROM users WHERE id = $1")
            .bind(alice.id)
            .fetch_one(&db.pool())
            .await
            .unwrap();
        assert!(!stored.windows(raw.len()).any(|w| w == raw.as_slice()));
    }

    #[tokio::test]
    async fn enable_without_setup_is_refused() {
        let db = TestDb::new().await;
        let (_, store) = db.user("alice").await;
        assert_eq!(
            refused(store.enable_two_factor(key(), "123456", later()).await),
            TwoFactorError::NoPendingSetup
        );
    }

    #[tokio::test]
    async fn enable_with_a_wrong_code_is_refused() {
        let db = TestDb::new().await;
        let (_, store) = db.user("alice").await;
        let setup = store.start_two_factor_setup(key()).await.unwrap();
        let wrong = totp_code(&setup.secret, later() + Duration::minutes(5));
        assert_eq!(
            refused(store.enable_two_factor(key(), &wrong, later()).await),
            TwoFactorError::WrongSetupCode
        );
    }

    #[tokio::test]
    async fn enable_gives_ten_distinct_recovery_codes() {
        let db = TestDb::new().await;
        let (alice, _) = db.user("alice").await;
        let mut codes = db.enable_two_factor(alice.id).await.recovery_codes;
        codes.sort();
        codes.dedup();
        assert_eq!(codes.len(), 10);
    }

    #[tokio::test]
    async fn status_shows_it_on_with_ten_codes() {
        let db = TestDb::new().await;
        let (alice, store) = db.user("alice").await;
        db.enable_two_factor(alice.id).await;
        let status = store.two_factor_status(None).await.unwrap();
        assert_eq!((status.enabled, status.recovery_codes_left), (true, 10));
    }

    #[tokio::test]
    async fn status_is_off_by_default() {
        let db = TestDb::new().await;
        let (_, store) = db.user("alice").await;
        assert!(!store.two_factor_status(None).await.unwrap().enabled);
    }
}

fn data_encoding_decode(base32: &str) -> Vec<u8> {
    // Base32 (RFC 4648, no padding) decoded by hand to keep the test free of
    // extra dependencies.
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut bits = 0_u32;
    let mut count = 0;
    let mut out = Vec::new();
    for c in base32.bytes() {
        let value = u32::try_from(alphabet.iter().position(|a| *a == c).unwrap()).unwrap();
        bits = (bits << 5) | value;
        count += 5;
        if count >= 8 {
            count -= 8;
            out.push(u8::try_from((bits >> count) & 0xff).unwrap());
        }
    }
    out
}

mod challenge {
    use super::*;

    #[tokio::test]
    async fn needs_the_server_key() {
        let db = TestDb::new().await;
        let (alice, _) = alice_with_2fa(&db).await;
        assert_eq!(
            refused(db.store().create_challenge(alice.id, None).await),
            TwoFactorError::MissingSecretKey
        );
    }

    #[tokio::test]
    async fn names_its_user() {
        let db = TestDb::new().await;
        let (alice, _) = alice_with_2fa(&db).await;
        let challenge = challenge(&db.store(), &alice).await;
        assert_eq!(
            db.store().challenge_user(&challenge).await.unwrap(),
            Some(alice)
        );
    }

    #[tokio::test]
    async fn accepts_the_right_code() {
        let db = TestDb::new().await;
        let (alice, fixture) = alice_with_2fa(&db).await;
        let store = db.store();
        let challenge = challenge(&store, &alice).await;
        let verified = store
            .verify_challenge(
                &challenge,
                &totp_code(&fixture.secret, later()),
                key(),
                later(),
            )
            .await
            .unwrap();
        assert_eq!((verified.user, verified.recovery_codes_left), (alice, None));
    }

    #[tokio::test]
    async fn is_used_up_by_success() {
        let db = TestDb::new().await;
        let (alice, fixture) = alice_with_2fa(&db).await;
        let store = db.store();
        let challenge = challenge(&store, &alice).await;
        let code = totp_code(&fixture.secret, later());
        store
            .verify_challenge(&challenge, &code, key(), later())
            .await
            .unwrap();
        let next = totp_code(&fixture.secret, later() + Duration::minutes(1));
        assert_eq!(
            refused(
                store
                    .verify_challenge(&challenge, &next, key(), later() + Duration::minutes(1))
                    .await
            ),
            TwoFactorError::SignInAgain
        );
    }

    #[tokio::test]
    async fn never_accepts_a_step_twice() {
        let db = TestDb::new().await;
        let (alice, fixture) = alice_with_2fa(&db).await;
        let store = db.store();
        let code = totp_code(&fixture.secret, later());
        let first = challenge(&store, &alice).await;
        store
            .verify_challenge(&first, &code, key(), later())
            .await
            .unwrap();
        let second = challenge(&store, &alice).await;
        assert_eq!(
            refused(store.verify_challenge(&second, &code, key(), later()).await),
            TwoFactorError::WrongCode
        );
    }

    #[tokio::test]
    async fn refuses_a_wrong_code() {
        let db = TestDb::new().await;
        let (alice, fixture) = alice_with_2fa(&db).await;
        let store = db.store();
        let challenge = challenge(&store, &alice).await;
        let wrong = totp_code(&fixture.secret, later() + Duration::minutes(10));
        assert_eq!(
            refused(
                store
                    .verify_challenge(&challenge, &wrong, key(), later())
                    .await
            ),
            TwoFactorError::WrongCode
        );
    }

    #[tokio::test]
    async fn garbage_counts_as_a_wrong_code() {
        let db = TestDb::new().await;
        let (alice, _) = alice_with_2fa(&db).await;
        let store = db.store();
        let challenge = challenge(&store, &alice).await;
        assert_eq!(
            refused(
                store
                    .verify_challenge(&challenge, "nope", key(), later())
                    .await
            ),
            TwoFactorError::WrongCode
        );
    }

    #[tokio::test]
    async fn five_wrong_codes_use_it_up() {
        let db = TestDb::new().await;
        let (alice, fixture) = alice_with_2fa(&db).await;
        let store = db.store();
        let challenge = challenge(&store, &alice).await;
        for _ in 0..5 {
            let _ = store
                .verify_challenge(&challenge, "000000", key(), later())
                .await;
        }
        let right = totp_code(&fixture.secret, later());
        assert_eq!(
            refused(
                store
                    .verify_challenge(&challenge, &right, key(), later())
                    .await
            ),
            TwoFactorError::SignInAgain
        );
    }

    #[tokio::test]
    async fn expires() {
        let db = TestDb::new().await;
        let (alice, fixture) = alice_with_2fa(&db).await;
        let store = db.store();
        let challenge = challenge(&store, &alice).await;
        sqlx::query("UPDATE two_factor_challenges SET expires_at = now() - interval '1 second'")
            .execute(&db.pool())
            .await
            .unwrap();
        let right = totp_code(&fixture.secret, later());
        assert_eq!(
            refused(
                store
                    .verify_challenge(&challenge, &right, key(), later())
                    .await
            ),
            TwoFactorError::SignInAgain
        );
    }

    #[tokio::test]
    async fn unknown_challenge_signs_in_again() {
        let db = TestDb::new().await;
        assert_eq!(
            refused(
                db.store()
                    .verify_challenge("nope", "123456", key(), later())
                    .await
            ),
            TwoFactorError::SignInAgain
        );
    }

    #[tokio::test]
    async fn without_the_key_uses_no_try() {
        let db = TestDb::new().await;
        let (alice, fixture) = alice_with_2fa(&db).await;
        let store = db.store();
        let challenge = challenge(&store, &alice).await;
        for _ in 0..6 {
            let _ = store
                .verify_challenge(&challenge, "000000", None, later())
                .await;
        }
        let right = totp_code(&fixture.secret, later());
        store
            .verify_challenge(&challenge, &right, key(), later())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn without_the_key_is_refused() {
        let db = TestDb::new().await;
        let (alice, _) = alice_with_2fa(&db).await;
        let store = db.store();
        let challenge = challenge(&store, &alice).await;
        assert_eq!(
            refused(
                store
                    .verify_challenge(&challenge, "000000", None, later())
                    .await
            ),
            TwoFactorError::MissingSecretKey
        );
    }

    #[tokio::test]
    async fn turned_off_meanwhile_signs_in_again() {
        let db = TestDb::new().await;
        let (alice, fixture) = alice_with_2fa(&db).await;
        let store = db.store();
        let challenge = challenge(&store, &alice).await;
        store.for_user(alice.id).disable_two_factor().await.unwrap();
        let right = totp_code(&fixture.secret, later());
        assert_eq!(
            refused(
                store
                    .verify_challenge(&challenge, &right, key(), later())
                    .await
            ),
            TwoFactorError::SignInAgain
        );
    }
}

mod recovery_codes {
    use super::*;

    #[tokio::test]
    async fn sign_in_and_count_down() {
        let db = TestDb::new().await;
        let (alice, fixture) = alice_with_2fa(&db).await;
        let store = db.store();
        let challenge = challenge(&store, &alice).await;
        let verified = store
            .verify_challenge(&challenge, &fixture.recovery_codes[0], key(), later())
            .await
            .unwrap();
        assert_eq!(verified.recovery_codes_left, Some(9));
    }

    #[tokio::test]
    async fn ignore_case_spaces_and_dashes() {
        let db = TestDb::new().await;
        let (alice, fixture) = alice_with_2fa(&db).await;
        let store = db.store();
        let challenge = challenge(&store, &alice).await;
        let typed = fixture.recovery_codes[3].to_uppercase().replace('-', " ");
        store
            .verify_challenge(&challenge, &typed, key(), later())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn work_once() {
        let db = TestDb::new().await;
        let (alice, fixture) = alice_with_2fa(&db).await;
        let store = db.store();
        let code = &fixture.recovery_codes[0];
        let first = challenge(&store, &alice).await;
        store
            .verify_challenge(&first, code, key(), later())
            .await
            .unwrap();
        let second = challenge(&store, &alice).await;
        assert_eq!(
            refused(store.verify_challenge(&second, code, key(), later()).await),
            TwoFactorError::WrongCode
        );
    }

    #[tokio::test]
    async fn of_another_user_do_not_work() {
        let db = TestDb::new().await;
        let (alice, _) = alice_with_2fa(&db).await;
        let (bob, _) = db.user("bob").await;
        let bobs = db.enable_two_factor(bob.id).await;
        let store = db.store();
        let challenge = challenge(&store, &alice).await;
        assert_eq!(
            refused(
                store
                    .verify_challenge(&challenge, &bobs.recovery_codes[0], key(), later())
                    .await
            ),
            TwoFactorError::WrongCode
        );
    }

    #[tokio::test]
    async fn new_ones_replace_the_old() {
        let db = TestDb::new().await;
        let (alice, fixture) = alice_with_2fa(&db).await;
        let store = db.store();
        store.for_user(alice.id).new_recovery_codes().await.unwrap();
        let challenge = challenge(&store, &alice).await;
        assert_eq!(
            refused(
                store
                    .verify_challenge(&challenge, &fixture.recovery_codes[0], key(), later())
                    .await
            ),
            TwoFactorError::WrongCode
        );
    }

    #[tokio::test]
    async fn new_ones_count_ten() {
        let db = TestDb::new().await;
        let (alice, fixture) = alice_with_2fa(&db).await;
        let store = db.store();
        let first = challenge(&store, &alice).await;
        store
            .verify_challenge(&first, &fixture.recovery_codes[0], key(), later())
            .await
            .unwrap();
        let user = store.for_user(alice.id);
        user.new_recovery_codes().await.unwrap();
        assert_eq!(
            user.two_factor_status(None)
                .await
                .unwrap()
                .recovery_codes_left,
            10
        );
    }

    #[tokio::test]
    async fn new_ones_need_two_factor_on() {
        let db = TestDb::new().await;
        let (_, store) = db.user("alice").await;
        assert_eq!(
            refused(store.new_recovery_codes().await),
            TwoFactorError::NotEnabled
        );
    }
}

mod devices {
    use super::*;

    #[tokio::test]
    async fn a_remembered_device_signs_in() {
        let db = TestDb::new().await;
        let (alice, _) = alice_with_2fa(&db).await;
        let store = db.store();
        let (id, token) = store
            .remember_device(alice.id, "Firefox on Windows")
            .await
            .unwrap();
        assert_eq!(
            store
                .device_sign_in(alice.id, token.as_str())
                .await
                .unwrap(),
            Some(id)
        );
    }

    #[tokio::test]
    async fn another_users_device_is_ignored() {
        let db = TestDb::new().await;
        let (alice, _) = alice_with_2fa(&db).await;
        let (bob, _) = db.user("bob").await;
        let store = db.store();
        let (_, token) = store.remember_device(bob.id, "Bob's").await.unwrap();
        assert_eq!(
            store
                .device_sign_in(alice.id, token.as_str())
                .await
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn an_expired_device_is_ignored() {
        let db = TestDb::new().await;
        let (alice, _) = alice_with_2fa(&db).await;
        let store = db.store();
        let (_, token) = store.remember_device(alice.id, "Old").await.unwrap();
        sqlx::query("UPDATE remembered_devices SET expires_at = now() - interval '1 second'")
            .execute(&db.pool())
            .await
            .unwrap();
        assert_eq!(
            store
                .device_sign_in(alice.id, token.as_str())
                .await
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn last_thirty_days() {
        let db = TestDb::new().await;
        let (alice, _) = alice_with_2fa(&db).await;
        let store = db.store();
        store.remember_device(alice.id, "Phone").await.unwrap();
        let device = &store
            .for_user(alice.id)
            .two_factor_status(None)
            .await
            .unwrap()
            .devices[0];
        assert_eq!(device.expires_at - device.created_at, Duration::days(30));
    }

    #[tokio::test]
    async fn status_lists_them_newest_first_and_marks_the_current() {
        let db = TestDb::new().await;
        let (alice, _) = alice_with_2fa(&db).await;
        let store = db.store();
        let (first, _) = store.remember_device(alice.id, "First").await.unwrap();
        store.remember_device(alice.id, "Second").await.unwrap();
        let status = store
            .for_user(alice.id)
            .two_factor_status(Some(first))
            .await
            .unwrap();
        let listed: Vec<(&str, bool)> = status
            .devices
            .iter()
            .map(|d| (d.label.as_str(), d.current))
            .collect();
        assert_eq!(listed, [("Second", false), ("First", true)]);
    }

    #[tokio::test]
    async fn session_remembers_its_device() {
        let db = TestDb::new().await;
        let (alice, _) = alice_with_2fa(&db).await;
        let store = db.store();
        let (id, _) = store.remember_device(alice.id, "Phone").await.unwrap();
        let session = store.create_session_on(alice.id, Some(id)).await.unwrap();
        assert_eq!(
            store.session_device(session.as_str()).await.unwrap(),
            Some(id)
        );
    }

    #[tokio::test]
    async fn forgetting_one_keeps_the_others() {
        let db = TestDb::new().await;
        let (alice, _) = alice_with_2fa(&db).await;
        let store = db.store();
        let (first, token) = store.remember_device(alice.id, "First").await.unwrap();
        store.remember_device(alice.id, "Second").await.unwrap();
        let user = store.for_user(alice.id);
        user.forget_device(first).await.unwrap();
        assert_eq!(
            (
                store
                    .device_sign_in(alice.id, token.as_str())
                    .await
                    .unwrap(),
                user.two_factor_status(None).await.unwrap().devices.len()
            ),
            (None, 1)
        );
    }

    #[tokio::test]
    async fn forgetting_another_users_is_not_found() {
        let db = TestDb::new().await;
        let (alice, _) = alice_with_2fa(&db).await;
        let (bob, bob_store) = db.user("bob").await;
        let _ = bob;
        let (id, _) = db
            .store()
            .remember_device(alice.id, "Alice's")
            .await
            .unwrap();
        assert!(matches!(
            bob_store.forget_device(id).await,
            Err(StoreError::NotFound { kind: "device", .. })
        ));
    }

    #[tokio::test]
    async fn forget_all() {
        let db = TestDb::new().await;
        let (alice, _) = alice_with_2fa(&db).await;
        let store = db.store();
        store.remember_device(alice.id, "First").await.unwrap();
        store.remember_device(alice.id, "Second").await.unwrap();
        assert_eq!(
            store.for_user(alice.id).forget_all_devices().await.unwrap(),
            2
        );
    }

    #[tokio::test]
    async fn forgetting_keeps_the_session() {
        let db = TestDb::new().await;
        let (alice, _) = alice_with_2fa(&db).await;
        let store = db.store();
        let (id, _) = store.remember_device(alice.id, "Phone").await.unwrap();
        let session = store.create_session_on(alice.id, Some(id)).await.unwrap();
        store.for_user(alice.id).forget_device(id).await.unwrap();
        assert!(
            store
                .session_user(session.as_str())
                .await
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    async fn changing_the_password_forgets_them() {
        let db = TestDb::new().await;
        let (alice, _) = alice_with_2fa(&db).await;
        let store = db.store();
        let (_, token) = store.remember_device(alice.id, "Phone").await.unwrap();
        store
            .change_password(alice.id, TEST_PASSWORD, "a-new-password")
            .await
            .unwrap();
        assert_eq!(
            store
                .device_sign_in(alice.id, token.as_str())
                .await
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn the_admin_setting_the_password_forgets_them() {
        let db = TestDb::new().await;
        let (alice, _) = alice_with_2fa(&db).await;
        let store = db.store();
        let (_, token) = store.remember_device(alice.id, "Phone").await.unwrap();
        store.set_password("alice", "a-new-password").await.unwrap();
        assert_eq!(
            store
                .device_sign_in(alice.id, token.as_str())
                .await
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn expired_ones_are_purged_with_sessions() {
        let db = TestDb::new().await;
        let (alice, _) = alice_with_2fa(&db).await;
        let store = db.store();
        store.remember_device(alice.id, "Old").await.unwrap();
        challenge(&store, &alice).await;
        sqlx::query("UPDATE remembered_devices SET expires_at = now() - interval '1 second'")
            .execute(&db.pool())
            .await
            .unwrap();
        sqlx::query("UPDATE two_factor_challenges SET expires_at = now() - interval '1 second'")
            .execute(&db.pool())
            .await
            .unwrap();
        store.delete_expired_sessions().await.unwrap();
        let left: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM remembered_devices), (SELECT count(*) FROM two_factor_challenges)",
        )
        .fetch_one(&db.pool())
        .await
        .unwrap();
        assert_eq!(left, (0, 0));
    }
}

mod disable {
    use super::*;

    #[tokio::test]
    async fn removes_key_codes_and_devices() {
        let db = TestDb::new().await;
        let (alice, _) = alice_with_2fa(&db).await;
        let store = db.store();
        store.remember_device(alice.id, "Phone").await.unwrap();
        let user = store.for_user(alice.id);
        user.disable_two_factor().await.unwrap();
        let status = user.two_factor_status(None).await.unwrap();
        assert_eq!(
            (
                status.enabled,
                status.recovery_codes_left,
                status.devices.len()
            ),
            (false, 0, 0)
        );
    }

    #[tokio::test]
    async fn by_the_admin_says_whether_it_was_on() {
        let db = TestDb::new().await;
        alice_with_2fa(&db).await;
        let store = db.store();
        assert_eq!(
            (
                store.disable_two_factor_for("ALICE").await.unwrap(),
                store.disable_two_factor_for("alice").await.unwrap()
            ),
            (true, false)
        );
    }

    #[tokio::test]
    async fn by_the_admin_needs_a_user() {
        let db = TestDb::new().await;
        assert!(matches!(
            db.store().disable_two_factor_for("nobody").await,
            Err(StoreError::UserNotFound { .. })
        ));
    }
}

#[tokio::test]
async fn resetting_data_keeps_two_factor() {
    let db = TestDb::new().await;
    let (alice, _) = alice_with_2fa(&db).await;
    let store = db.store().for_user(alice.id);
    store.reset_all().await.unwrap();
    assert!(store.two_factor_status(None).await.unwrap().enabled);
}

#[tokio::test]
async fn deleting_the_user_deletes_two_factor_rows() {
    let db = TestDb::new().await;
    let (alice, _) = alice_with_2fa(&db).await;
    let store = db.store();
    store.remember_device(alice.id, "Phone").await.unwrap();
    challenge(&store, &alice).await;
    store.delete_user("alice").await.unwrap();
    let left: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM remembered_devices), (SELECT count(*) FROM two_factor_challenges),
                (SELECT count(*) FROM recovery_codes)",
    )
    .fetch_one(&db.pool())
    .await
    .unwrap();
    assert_eq!(left, (0, 0, 0));
}
