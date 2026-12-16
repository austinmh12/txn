//! Integration tests for the change counters apps poll:
//! [`txn_core::UserStore::versions`], the snapshot's `data_version` and
//! [`txn_core::UserStore::settings_with_version`], against throwaway
//! databases on the local test server.

#![cfg(feature = "testing")]
#![expect(clippy::unwrap_used, reason = "test helpers panic on setup failure")]

use chrono::NaiveDate;
use txn_core::api::{SettingsResponse, Versions};
use txn_core::schedule::{Interval, Schedule};
use txn_core::testing::TestDb;
use txn_core::{Money, RepeatDraft, Theme, TransactionDraft, UserSettings, UserStore};

fn date(m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, m, d).unwrap()
}

fn coffee() -> TransactionDraft {
    TransactionDraft {
        date: date(11, 2),
        memo: "Coffee".into(),
        amount: Money::from_cents(500),
        category: "Food".into(),
        from_account: "Checking".into(),
        to_account: "Cafe".into(),
        from_cleared: false,
        to_cleared: false,
    }
}

fn dark() -> UserSettings {
    UserSettings {
        theme: Theme::Dark,
        ..UserSettings::default()
    }
}

async fn versions(store: &UserStore) -> Versions {
    store.versions().await.unwrap()
}

mod versions {
    use super::*;

    #[tokio::test]
    async fn start_at_zero() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        assert_eq!(versions(&alice).await, Versions::default());
    }

    #[tokio::test]
    async fn data_follows_data_writes() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        alice.create_category("Gas").await.unwrap();
        alice.create_transaction(&coffee()).await.unwrap();
        assert_eq!(
            versions(&alice).await,
            Versions {
                data: alice.data_version().await.unwrap(),
                settings: 0,
            }
        );
    }

    #[tokio::test]
    async fn data_moves_for_each_write() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        alice.create_transaction(&coffee()).await.unwrap();
        assert_eq!(versions(&alice).await.data, 1);
    }

    #[tokio::test]
    async fn settings_move_for_each_save() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        alice.save_settings(&dark()).await.unwrap();
        alice.save_settings(&dark()).await.unwrap();
        assert_eq!(
            versions(&alice).await,
            Versions {
                data: 0,
                settings: 2,
            }
        );
    }

    #[tokio::test]
    async fn restore_moves_both() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        alice.create_transaction(&coffee()).await.unwrap();
        let backup = alice.backup().await.unwrap();
        alice.restore(&backup).await.unwrap();
        assert_eq!(
            versions(&alice).await,
            Versions {
                data: 2,
                settings: 1,
            }
        );
    }

    #[tokio::test]
    async fn reset_and_undo_leave_the_settings_version() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        alice.create_category("Gas").await.unwrap();
        let gas = alice.categories().await.unwrap();
        let gas = gas.iter().find(|c| c.name == "Gas").unwrap();
        alice.delete_category(gas.id).await.unwrap();
        let point = alice.undo_points().await.unwrap()[0].id;
        alice.undo(point).await.unwrap();
        alice.reset_all().await.unwrap();
        assert_eq!(versions(&alice).await.settings, 0);
    }

    #[tokio::test]
    async fn reads_and_topping_up_repeats_leave_both() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let repeat = RepeatDraft {
            transaction: TransactionDraft {
                date: date(1, 1),
                ..coffee()
            },
            rule: Schedule {
                every: 1,
                interval: Interval::Month,
                until: None,
            },
        };
        alice.create_repeat(&repeat, date(1, 1)).await.unwrap();
        alice.save_settings(&dark()).await.unwrap();
        let before = versions(&alice).await;
        assert!(alice.extend_repeats(date(11, 15)).await.unwrap() > 0);
        alice.snapshot().await.unwrap();
        alice.settings_with_version().await.unwrap();
        alice.backup().await.unwrap();
        assert_eq!(versions(&alice).await, before);
    }

    #[tokio::test]
    async fn are_per_user() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let (_, bob) = db.user("bob").await;
        bob.create_transaction(&coffee()).await.unwrap();
        bob.save_settings(&dark()).await.unwrap();
        assert_eq!(versions(&alice).await, Versions::default());
    }
}

mod loads {
    use super::*;

    #[tokio::test]
    async fn snapshot_carries_the_data_version() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        alice.create_category("Gas").await.unwrap();
        alice.create_transaction(&coffee()).await.unwrap();
        assert_eq!(alice.snapshot().await.unwrap().data_version, 2);
    }

    #[tokio::test]
    async fn settings_carry_their_version() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        alice.save_settings(&dark()).await.unwrap();
        assert_eq!(
            alice.settings_with_version().await.unwrap(),
            SettingsResponse {
                settings: dark(),
                settings_version: 1,
            }
        );
    }

    #[tokio::test]
    async fn settings_never_saved_are_the_defaults_at_zero() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        assert_eq!(
            alice.settings_with_version().await.unwrap(),
            SettingsResponse::default()
        );
    }

    #[tokio::test]
    async fn restored_settings_carry_the_new_version() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let mut backup = alice.backup().await.unwrap();
        backup.settings = dark();
        alice.restore(&backup).await.unwrap();
        assert_eq!(
            alice.settings_with_version().await.unwrap(),
            SettingsResponse {
                settings: dark(),
                settings_version: 1,
            }
        );
    }
}
