//! Integration tests for [`txn_core::UserStore::backup`] and
//! [`txn_core::UserStore::restore`] against throwaway databases on the local
//! test server.

#![cfg(feature = "testing")]
#![expect(clippy::unwrap_used, reason = "test helpers panic on setup failure")]

use chrono::NaiveDate;
use txn_core::api::{
    AccountUpdate, BudgetChange, DataReset, LowBalanceChange, ReconcileRequest, RestoreSummary,
};
use txn_core::backup::{Backup, BackupCounts, BackupError, BackupItem};
use txn_core::colors::{Palette, Rgb};
use txn_core::import::{ColumnMap, CsvOptions, Field};
use txn_core::import_profiles::ImportProfileDraft;
use txn_core::schedule::{Interval, Schedule};
use txn_core::testing::TestDb;
use txn_core::{
    Money, OTHER_CATEGORY, RepeatDraft, START_CATEGORY, StartPage, StoreError, SummarySection,
    Theme, TransactionDraft, UserSettings, UserStore, ValidationError,
};

fn date(m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, m, d).unwrap()
}

fn today() -> NaiveDate {
    date(11, 15)
}

fn draft(
    day: NaiveDate,
    memo: &str,
    cents: i64,
    category: &str,
    from: &str,
    to: &str,
) -> TransactionDraft {
    TransactionDraft {
        date: day,
        memo: memo.into(),
        amount: Money::from_cents(cents),
        category: category.into(),
        from_account: from.into(),
        to_account: to.into(),
        from_cleared: false,
        to_cleared: false,
    }
}

fn custom_settings() -> UserSettings {
    UserSettings {
        start_page: StartPage::Lookahead,
        pie_slices: 3,
        theme: Theme::Dark,
        colors: Palette {
            accent: Some(Rgb::from_u32(0x00b7_e1cd)),
            ..Palette::default()
        },
        amount_words: vec!["Venmo".into(), "Square".into()],
        folded: vec![SummarySection::Budgets],
        checklist_hidden: true,
        upcoming_days: Some(45),
        // On, because `fill` saves these before creating its accounts and
        // relies on them starting tracked; isolation.rs round-trips `false`.
        track_new_accounts: true,
    }
}

/// Gives `store` a bit of everything: custom settings, an empty category,
/// an untracked account, cleared sides, a reconciliation, and two repeats
/// (one with an edited and a deleted occurrence, one with an end).
async fn fill(store: &UserStore) {
    store.save_settings(&custom_settings()).await.unwrap();
    store.create_category("Unused").await.unwrap();
    let pay = store
        .create_transaction(&draft(
            date(11, 1),
            "Paycheck",
            500_000,
            "Income",
            "Employer",
            "Checking",
        ))
        .await
        .unwrap();
    let checking = pay.to.id;
    store
        .reconcile(
            checking,
            &ReconcileRequest {
                statement_date: date(11, 2),
                balance: Money::from_cents(500_000),
                transactions: vec![pay.id],
            },
        )
        .await
        .unwrap();
    let groceries = store
        .create_transaction(&TransactionDraft {
            from_cleared: true,
            ..draft(date(11, 5), "Groceries", 4_000, "Food", "Checking", "Shop")
        })
        .await
        .unwrap();
    store
        .update_account(
            groceries.to.id,
            &AccountUpdate {
                tracked: Some(false),
                ..AccountUpdate::default()
            },
        )
        .await
        .unwrap();
    add_repeats(store).await;
    add_budgets(store).await;
    add_groups(store).await;
    store
        .set_low_balance_limit(
            checking,
            &LowBalanceChange {
                limit: Some(Money::from_cents(25_000)),
            },
        )
        .await
        .unwrap();
    add_import_profiles(store).await;
}

/// Two import profiles, one with no default account.
async fn add_import_profiles(store: &UserStore) {
    let mut columns = ColumnMap::default();
    columns.set(Field::Date, Some(0));
    columns.set(Field::Description, Some(2));
    columns.set(Field::Amount, Some(3));
    let options = CsvOptions {
        has_header: true,
        skip_rows: 3,
    };
    for (name, account) in [("Chase checking", "Checking"), ("Amex", "")] {
        store
            .save_import_profile(&ImportProfileDraft::new(name, options, columns, account))
            .await
            .unwrap();
    }
}

/// Budgets on "Food" (an amount, then none from a later month) and on the
/// built-in "Other".
async fn add_budgets(store: &UserStore) {
    let categories = store.categories().await.unwrap();
    let id = |name: &str| categories.iter().find(|c| c.name == name).unwrap().id;
    let change = |month: u32, cents: i64| BudgetChange {
        from_month: date(month, 1),
        amount: Some(Money::from_cents(cents)),
    };
    for (category, month, cents) in [
        ("Food", 1, 60_000),
        ("Food", 9, 0),
        (OTHER_CATEGORY, 3, 5_000),
    ] {
        store
            .set_budget(id(category), &change(month, cents))
            .await
            .unwrap();
    }
}

/// Groups: "Eating" over "Food" and the built-in "Other" with a budget, and
/// an empty "Travel".
async fn add_groups(store: &UserStore) {
    let categories = store.categories().await.unwrap();
    let id = |name: &str| categories.iter().find(|c| c.name == name).unwrap().id;
    for (category, group) in [
        ("Food", "Eating"),
        (OTHER_CATEGORY, "eating"),
        ("Unused", "Travel"),
    ] {
        store
            .set_category_group(
                id(category),
                &txn_core::api::CategoryGroupChange {
                    group: Some(group.into()),
                },
            )
            .await
            .unwrap();
    }
    store
        .set_category_group(
            id("Unused"),
            &txn_core::api::CategoryGroupChange { group: None },
        )
        .await
        .unwrap();
    let eating = store.category_groups().await.unwrap()[0].id;
    store
        .set_group_budget(
            eating,
            &BudgetChange {
                from_month: date(2, 1),
                amount: Some(Money::from_cents(80_000)),
            },
        )
        .await
        .unwrap();
}

/// Adds a monthly rent repeat with an edited and a deleted occurrence, and
/// a fortnightly one with an end.
async fn add_repeats(store: &UserStore) {
    let (rent, _) = store
        .create_repeat(
            &RepeatDraft {
                transaction: draft(
                    date(11, 10),
                    "Rent",
                    150_000,
                    "Housing",
                    "Checking",
                    "Landlord",
                ),
                rule: Schedule {
                    every: 1,
                    interval: Interval::Month,
                    until: None,
                },
            },
            today(),
        )
        .await
        .unwrap();
    store
        .create_repeat(
            &RepeatDraft {
                transaction: draft(date(11, 3), "Gym", 2_500, "", "Checking", "Gym"),
                rule: Schedule {
                    every: 2,
                    interval: Interval::Week,
                    until: Some(date(12, 29)),
                },
            },
            today(),
        )
        .await
        .unwrap();
    let occurrences: Vec<_> = store
        .transactions()
        .await
        .unwrap()
        .into_iter()
        .filter(|t| t.repeat == Some(rent.id))
        .collect();
    let edited = occurrences.iter().find(|t| t.date == date(12, 10)).unwrap();
    store
        .update_transaction(
            edited.id,
            &draft(
                date(12, 11),
                "Rent (late)",
                150_000,
                "Housing",
                "Checking",
                "Landlord",
            ),
        )
        .await
        .unwrap();
    let deleted = occurrences
        .iter()
        .find(|t| t.date == NaiveDate::from_ymd_opt(2027, 1, 10).unwrap())
        .unwrap();
    store.delete_transaction(deleted.id).await.unwrap();
}

/// `store`'s backup with `created_at` set to `like`'s, for comparing.
async fn backup_like(store: &UserStore, like: &Backup) -> Backup {
    Backup {
        created_at: like.created_at,
        ..store.backup().await.unwrap()
    }
}

mod backup {
    use super::*;

    #[tokio::test]
    async fn new_user_has_only_the_built_ins() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let backup = alice.backup().await.unwrap();
        let mut expected = Backup::new(backup.created_at, UserSettings::default());
        expected.categories = vec![
            txn_core::backup::BackupCategory {
                name: OTHER_CATEGORY.into(),
            },
            txn_core::backup::BackupCategory {
                name: START_CATEGORY.into(),
            },
        ];
        assert_eq!(backup, expected);
    }

    #[tokio::test]
    async fn holds_settings_and_every_row() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        fill(&alice).await;
        let snapshot = alice.snapshot().await.unwrap();
        let backup = alice.backup().await.unwrap();
        assert_eq!(
            (&backup.settings, backup.counts()),
            (&custom_settings(), BackupCounts::of_snapshot(&snapshot))
        );
    }

    #[tokio::test]
    async fn is_valid() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        fill(&alice).await;
        assert_eq!(alice.backup().await.unwrap().validate(), Ok(()));
    }

    #[tokio::test]
    async fn lists_transactions_oldest_first() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        fill(&alice).await;
        let dates: Vec<_> = alice
            .backup()
            .await
            .unwrap()
            .transactions
            .iter()
            .map(|t| t.date)
            .collect();
        assert!(dates.is_sorted(), "{dates:?}");
    }

    #[tokio::test]
    async fn numbers_repeats_from_one() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        fill(&alice).await;
        let ids: Vec<_> = alice
            .backup()
            .await
            .unwrap()
            .repeats
            .iter()
            .map(|r| r.id)
            .collect();
        assert_eq!(ids, [1, 2]);
    }

    #[tokio::test]
    async fn keeps_edited_occurrences_and_cleared_sides() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        fill(&alice).await;
        let backup = alice.backup().await.unwrap();
        let late = backup
            .transactions
            .iter()
            .find(|t| t.memo == "Rent (late)")
            .unwrap();
        let pay = backup
            .transactions
            .iter()
            .find(|t| t.memo == "Paycheck")
            .unwrap();
        assert_eq!(
            (
                late.repeat,
                late.repeat_edited,
                pay.from_cleared,
                pay.to_cleared
            ),
            (Some(1), true, false, true)
        );
    }
}

mod restore {
    use super::*;

    #[tokio::test]
    async fn round_trips_into_another_user() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let (_, bob) = db.user("bob").await;
        fill(&alice).await;
        let backup = alice.backup().await.unwrap();
        bob.restore(&backup).await.unwrap();
        assert_eq!(backup_like(&bob, &backup).await, backup);
    }

    #[tokio::test]
    async fn round_trips_from_json() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let (_, bob) = db.user("bob").await;
        fill(&alice).await;
        let backup = alice.backup().await.unwrap();
        let read = Backup::from_json(&backup.to_json_pretty()).unwrap();
        bob.restore(&read).await.unwrap();
        assert_eq!(backup_like(&bob, &backup).await, backup);
    }

    #[tokio::test]
    async fn replaces_existing_data_and_settings() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        fill(&alice).await;
        let backup = alice.backup().await.unwrap();
        alice
            .create_transaction(&draft(
                date(11, 20),
                "Since",
                100,
                "Later",
                "Wallet",
                "Cafe",
            ))
            .await
            .unwrap();
        alice.save_settings(&UserSettings::default()).await.unwrap();
        alice.restore(&backup).await.unwrap();
        assert_eq!(backup_like(&alice, &backup).await, backup);
    }

    #[tokio::test]
    async fn keeps_one_of_each_built_in_category() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let (_, bob) = db.user("bob").await;
        fill(&alice).await;
        let mut backup = alice.backup().await.unwrap();
        // Built-ins match by name, ignoring case.
        for category in &mut backup.categories {
            category.name = category.name.to_uppercase();
        }
        bob.restore(&backup).await.unwrap();
        let built_ins: Vec<_> = bob
            .categories()
            .await
            .unwrap()
            .into_iter()
            .filter(|c| c.is_protected)
            .map(|c| c.name)
            .collect();
        assert_eq!(built_ins, [OTHER_CATEGORY, START_CATEGORY]);
    }

    #[tokio::test]
    async fn answers_what_was_deleted_and_restored() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let (_, bob) = db.user("bob").await;
        fill(&alice).await;
        let backup = alice.backup().await.unwrap();
        bob.create_transaction(&draft(date(11, 20), "Old", 100, "Mine", "Wallet", "Cafe"))
            .await
            .unwrap();
        assert_eq!(
            bob.restore(&backup).await.unwrap(),
            RestoreSummary {
                deleted: DataReset {
                    transactions: 1,
                    accounts: 2,
                    categories: 1
                },
                restored: backup.counts(),
            }
        );
    }

    #[tokio::test]
    async fn refuses_an_invalid_backup_and_changes_nothing() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        fill(&alice).await;
        let before = alice.backup().await.unwrap();
        let mut bad = before.clone();
        bad.transactions[0].from = "Chekcing".into();
        let result = alice.restore(&bad).await;
        assert!(
            matches!(
                result,
                Err(StoreError::Validation(ValidationError::Backup(
                    BackupError::MissingName {
                        item: BackupItem::Transaction,
                        index: 1,
                        ..
                    }
                )))
            ),
            "{result:?}"
        );
        assert_eq!(backup_like(&alice, &before).await, before);
    }

    #[tokio::test]
    async fn a_database_failure_part_way_changes_nothing() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let (_, bob) = db.user("bob").await;
        fill(&alice).await;
        fill(&bob).await;
        bob.create_category("Bob's own").await.unwrap();
        let before = bob.backup().await.unwrap();
        let mut bad = alice.backup().await.unwrap();
        // Valid JSON, but Postgres text can't hold a NUL, so the last
        // insert fails after everything before it ran.
        bad.transactions.last_mut().unwrap().memo = "bad\0memo".into();
        bad.settings = UserSettings::default();
        assert!(bob.restore(&bad).await.is_err());
        assert_eq!(backup_like(&bob, &before).await, before);
    }

    #[tokio::test]
    async fn leaves_other_users_alone() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let (_, bob) = db.user("bob").await;
        fill(&bob).await;
        let bobs = bob.backup().await.unwrap();
        let mut backup = bobs.clone();
        backup.transactions.truncate(1);
        backup.settings = UserSettings::default();
        alice.restore(&backup).await.unwrap();
        assert_eq!(backup_like(&bob, &bobs).await, bobs);
    }

    #[tokio::test]
    async fn loads_thousands_of_transactions() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let template = draft(date(1, 1), "x", 1, "", "A", "B");
        let mut backup = Backup::new(chrono::Utc::now(), UserSettings::default());
        backup.accounts = ["A", "B"]
            .map(|name| txn_core::backup::BackupAccount {
                name: name.into(),
                tracked: true,
                low_balance_limit: None,
            })
            .to_vec();
        backup.transactions = (1..=12_000)
            .map(|i| txn_core::backup::BackupTransaction {
                date: template.date,
                memo: format!("row {i}"),
                amount: Money::from_cents(i),
                category: OTHER_CATEGORY.into(),
                from: "A".into(),
                to: "B".into(),
                repeat: None,
                repeat_edited: false,
                from_cleared: false,
                to_cleared: false,
            })
            .collect();
        alice.restore(&backup).await.unwrap();
        assert_eq!(alice.transactions().await.unwrap().len(), 12_000);
    }
}
