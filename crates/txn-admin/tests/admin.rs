//! `txn-admin` commands run against throwaway databases on the test server.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers: failures should abort the test loudly"
)]

use std::collections::VecDeque;
use std::io;

use txn_admin::{AdminError, Command, Console, run};
use txn_core::testing::{TEST_PASSWORD, TestDb};
use txn_core::{PasswordError, StoreError};

/// A console that answers from a script and records every prompt.
#[derive(Debug, Default)]
struct Scripted {
    passwords: VecDeque<String>,
    confirm: bool,
    prompts: Vec<String>,
}

impl Scripted {
    fn passwords(passwords: &[&str]) -> Self {
        Self {
            passwords: passwords.iter().map(ToString::to_string).collect(),
            ..Self::default()
        }
    }

    fn confirming(confirm: bool) -> Self {
        Self {
            confirm,
            ..Self::default()
        }
    }
}

impl Console for Scripted {
    fn read_password(&mut self, prompt: &str) -> io::Result<String> {
        self.prompts.push(prompt.to_owned());
        self.passwords
            .pop_front()
            .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "no password left"))
    }

    fn confirm(&mut self, question: &str) -> io::Result<bool> {
        self.prompts.push(question.to_owned());
        Ok(self.confirm)
    }
}

async fn exec(
    db: &TestDb,
    command: Command,
    console: &mut Scripted,
) -> (Result<(), AdminError>, String) {
    let mut out = Vec::new();
    let result = run(&db.store(), &command, console, &mut out).await;
    (result, String::from_utf8(out).unwrap())
}

fn add(name: &str) -> Command {
    Command::AddUser { name: name.into() }
}

mod migrate {
    use super::*;

    #[tokio::test]
    async fn applies_the_baseline_and_reports_it() {
        let db = TestDb::unmigrated().await;
        let (result, out) = exec(&db, Command::Migrate, &mut Scripted::default()).await;
        result.unwrap();
        assert!(out.contains("20261211000000 baseline"), "{out}");
    }

    #[tokio::test]
    async fn leaves_the_schema_up_to_date() {
        let db = TestDb::unmigrated().await;
        exec(&db, Command::Migrate, &mut Scripted::default())
            .await
            .0
            .unwrap();
        db.store().check_migrations().await.unwrap();
    }

    #[tokio::test]
    async fn says_so_when_nothing_is_pending() {
        let db = TestDb::new().await;
        let (result, out) = exec(&db, Command::Migrate, &mut Scripted::default()).await;
        result.unwrap();
        assert!(out.contains("already up to date"), "{out}");
    }

    #[tokio::test]
    async fn other_commands_refuse_an_unmigrated_database() {
        let db = TestDb::unmigrated().await;
        let (result, _) = exec(&db, Command::ListUsers, &mut Scripted::default()).await;
        assert!(
            matches!(result, Err(AdminError::Store(StoreError::SchemaOutOfDate))),
            "{result:?}"
        );
    }
}

mod add_user {
    use super::*;

    #[tokio::test]
    async fn creates_a_user_who_can_sign_in() {
        let db = TestDb::new().await;
        let mut console = Scripted::passwords(&["hunter2hunter2", "hunter2hunter2"]);
        let (result, out) = exec(&db, add("alice"), &mut console).await;
        result.unwrap();
        assert!(out.contains("alice"), "{out}");
        db.store()
            .authenticate("alice", "hunter2hunter2")
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn asks_for_the_password_twice() {
        let db = TestDb::new().await;
        let mut console = Scripted::passwords(&["hunter2hunter2", "hunter2hunter2"]);
        exec(&db, add("alice"), &mut console).await.0.unwrap();
        assert_eq!(console.prompts.len(), 2, "{:?}", console.prompts);
    }

    #[tokio::test]
    async fn rejects_a_mismatched_confirmation() {
        let db = TestDb::new().await;
        let mut console = Scripted::passwords(&["hunter2hunter2", "hunter3hunter3"]);
        let (result, _) = exec(&db, add("alice"), &mut console).await;
        assert!(
            matches!(result, Err(AdminError::Password(PasswordError::Mismatch))),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn creates_nobody_when_the_password_is_rejected() {
        let db = TestDb::new().await;
        let mut console = Scripted::passwords(&["short", "short"]);
        let (result, _) = exec(&db, add("alice"), &mut console).await;
        assert!(
            matches!(result, Err(AdminError::Password(PasswordError::TooShort))),
            "{result:?}"
        );
        assert_eq!(db.store().users().await.unwrap(), []);
    }

    #[tokio::test]
    async fn rejects_a_taken_name_ignoring_case() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let mut console = Scripted::passwords(&["hunter2hunter2", "hunter2hunter2"]);
        let (result, _) = exec(&db, add("ALICE"), &mut console).await;
        assert!(
            matches!(result, Err(AdminError::Store(StoreError::Duplicate { .. }))),
            "{result:?}"
        );
    }
}

mod set_password {
    use super::*;

    fn set(name: &str) -> Command {
        Command::SetPassword { name: name.into() }
    }

    #[tokio::test]
    async fn the_new_password_works() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let mut console = Scripted::passwords(&["brand-new-pw", "brand-new-pw"]);
        exec(&db, set("alice"), &mut console).await.0.unwrap();
        db.store()
            .authenticate("alice", "brand-new-pw")
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn the_old_password_stops_working() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let mut console = Scripted::passwords(&["brand-new-pw", "brand-new-pw"]);
        exec(&db, set("alice"), &mut console).await.0.unwrap();
        let old = db.store().authenticate("alice", TEST_PASSWORD).await;
        assert!(matches!(old, Err(StoreError::BadLogin)), "{old:?}");
    }

    #[tokio::test]
    async fn unknown_user_is_reported_before_asking_for_a_password() {
        let db = TestDb::new().await;
        let mut console = Scripted::default();
        let (result, _) = exec(&db, set("nobody"), &mut console).await;
        assert!(
            matches!(
                result,
                Err(AdminError::Store(StoreError::UserNotFound { .. }))
            ),
            "{result:?}"
        );
        assert!(console.prompts.is_empty(), "{:?}", console.prompts);
    }
}

mod remove_user {
    use super::*;

    fn remove(name: &str, yes: bool) -> Command {
        Command::RemoveUser {
            name: name.into(),
            yes,
        }
    }

    async fn usernames(db: &TestDb) -> Vec<String> {
        db.store()
            .users()
            .await
            .unwrap()
            .into_iter()
            .map(|u| u.username)
            .collect()
    }

    #[tokio::test]
    async fn with_yes_removes_without_asking() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let mut console = Scripted::default();
        exec(&db, remove("alice", true), &mut console)
            .await
            .0
            .unwrap();
        assert!(usernames(&db).await.is_empty() && console.prompts.is_empty());
    }

    #[tokio::test]
    async fn asks_naming_the_user() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let mut console = Scripted::confirming(true);
        exec(&db, remove("alice", false), &mut console)
            .await
            .0
            .unwrap();
        assert!(
            console.prompts.len() == 1 && console.prompts[0].contains("alice"),
            "{:?}",
            console.prompts
        );
    }

    #[tokio::test]
    async fn confirmed_removes_the_user() {
        let db = TestDb::new().await;
        db.user("alice").await;
        db.user("bob").await;
        exec(&db, remove("alice", false), &mut Scripted::confirming(true))
            .await
            .0
            .unwrap();
        assert_eq!(usernames(&db).await, ["bob"]);
    }

    #[tokio::test]
    async fn declined_keeps_the_user() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let (result, out) = exec(
            &db,
            remove("alice", false),
            &mut Scripted::confirming(false),
        )
        .await;
        result.unwrap();
        assert_eq!(usernames(&db).await, ["alice"], "{out}");
    }

    #[tokio::test]
    async fn unknown_user_is_reported_before_asking() {
        let db = TestDb::new().await;
        let mut console = Scripted::confirming(true);
        let (result, _) = exec(&db, remove("nobody", false), &mut console).await;
        assert!(
            matches!(
                result,
                Err(AdminError::Store(StoreError::UserNotFound { .. }))
            ),
            "{result:?}"
        );
        assert!(console.prompts.is_empty(), "{:?}", console.prompts);
    }
}

mod list_users {
    use super::*;

    #[tokio::test]
    async fn prints_one_username_per_line() {
        let db = TestDb::new().await;
        db.user("bob").await;
        db.user("alice").await;
        let (result, out) = exec(&db, Command::ListUsers, &mut Scripted::default()).await;
        result.unwrap();
        assert_eq!(out, "alice\nbob\n");
    }

    #[tokio::test]
    async fn says_when_there_are_none() {
        let db = TestDb::new().await;
        let (result, out) = exec(&db, Command::ListUsers, &mut Scripted::default()).await;
        result.unwrap();
        assert!(out.contains("No users"), "{out}");
    }
}

mod ensure_database {
    use sqlx::Postgres;
    use sqlx::migrate::MigrateDatabase;
    use txn_admin::ensure_database;
    use txn_core::testing::TEST_SERVER_URL;

    /// Drops the database when the test ends, even if it panics.
    struct DropOnExit(String);

    impl Drop for DropOnExit {
        fn drop(&mut self) {
            let url = self.0.clone();
            let _ = std::thread::spawn(move || {
                tokio::runtime::Runtime::new()
                    .unwrap()
                    .block_on(Postgres::force_drop_database(&url))
            })
            .join();
        }
    }

    fn scratch_url() -> String {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        format!(
            "{TEST_SERVER_URL}/txn_test_admin_{}_{nanos}",
            std::process::id()
        )
    }

    #[tokio::test]
    async fn creates_a_missing_database() {
        let url = scratch_url();
        let _guard = DropOnExit(url.clone());
        let mut out = Vec::new();
        ensure_database(&url, &mut out).await.unwrap();
        let exists = Postgres::database_exists(&url).await.unwrap();
        let out = String::from_utf8(out).unwrap();
        assert!(
            exists && out.starts_with("Created database txn_test_admin_"),
            "{out}"
        );
    }

    #[tokio::test]
    async fn leaves_an_existing_database_alone_and_quiet() {
        let url = scratch_url();
        let _guard = DropOnExit(url.clone());
        Postgres::create_database(&url).await.unwrap();
        let mut out = Vec::new();
        ensure_database(&url, &mut out).await.unwrap();
        assert!(out.is_empty(), "{}", String::from_utf8_lossy(&out));
    }
}

mod disable_2fa {
    use super::*;

    fn disable(name: &str) -> Command {
        Command::Disable2fa { name: name.into() }
    }

    #[tokio::test]
    async fn turns_it_off_and_says_so() {
        let db = TestDb::new().await;
        let (alice, _) = db.user("alice").await;
        db.enable_two_factor(alice.id).await;
        let (result, out) = exec(&db, disable("ALICE"), &mut Scripted::default()).await;
        result.unwrap();
        assert!(
            out.contains("turned off for alice")
                && !db.store().two_factor_enabled(alice.id).await.unwrap(),
            "{out}"
        );
    }

    #[tokio::test]
    async fn forgets_remembered_devices() {
        let db = TestDb::new().await;
        let (alice, _) = db.user("alice").await;
        db.enable_two_factor(alice.id).await;
        let (_, token) = db.store().remember_device(alice.id, "Phone").await.unwrap();
        exec(&db, disable("alice"), &mut Scripted::default())
            .await
            .0
            .unwrap();
        assert_eq!(
            db.store()
                .device_sign_in(alice.id, token.as_str())
                .await
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn says_when_it_was_off() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let (result, out) = exec(&db, disable("alice"), &mut Scripted::default()).await;
        result.unwrap();
        assert!(out.contains("didn't have two-factor sign-in on"), "{out}");
    }

    #[tokio::test]
    async fn refuses_an_unknown_user() {
        let db = TestDb::new().await;
        let (result, _) = exec(&db, disable("nobody"), &mut Scripted::default()).await;
        assert!(
            matches!(
                result,
                Err(AdminError::Store(StoreError::UserNotFound { .. }))
            ),
            "{result:?}"
        );
    }
}

mod gen_key {
    use super::*;

    #[tokio::test]
    async fn needs_no_migrated_database() {
        let db = TestDb::unmigrated().await;
        let (result, out) = exec(&db, Command::GenKey, &mut Scripted::default()).await;
        result.unwrap();
        assert!(txn_core::SecretKey::from_base64(&out).is_ok(), "{out}");
    }
}
