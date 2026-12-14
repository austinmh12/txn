//! Integration tests for undo: the data version, restore points taken by
//! bulk changes, [`txn_core::UserStore::undo_points`] and
//! [`txn_core::UserStore::undo`], against throwaway databases on the local
//! test server.

#![cfg(feature = "testing")]
#![expect(clippy::unwrap_used, reason = "test helpers panic on setup failure")]

use chrono::NaiveDate;
use txn_core::api::{AccountUpdate, ReconcileRequest};
use txn_core::backup::Backup;
use txn_core::bulk::{BulkEdit, BulkScope};
use txn_core::import::ImportBatch;
use txn_core::schedule::{Interval, Schedule};
use txn_core::testing::TestDb;
use txn_core::undo::{UNDO_POINTS_KEPT, UndoId, UndoKind, UndoPoint};
use txn_core::{
    Money, RepeatDraft, StartPage, StoreError, Transaction, TransactionDraft, UserSettings,
    UserStore,
};

fn date(m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, m, d).unwrap()
}

fn today() -> NaiveDate {
    date(11, 15)
}

fn draft(day: NaiveDate, memo: &str, cents: i64, from: &str, to: &str) -> TransactionDraft {
    TransactionDraft {
        date: day,
        memo: memo.into(),
        amount: Money::from_cents(cents),
        category: "Bills".into(),
        from_account: from.into(),
        to_account: to.into(),
        from_cleared: false,
        to_cleared: false,
    }
}

fn draft_of(txn: &Transaction) -> TransactionDraft {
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

fn rent_repeat() -> RepeatDraft {
    RepeatDraft {
        transaction: draft(date(11, 1), "Rent", 150_000, "Checking", "Landlord"),
        rule: Schedule {
            every: 1,
            interval: Interval::Month,
            until: None,
        },
    }
}

/// Alice with three RENT payments (Oct, Nov, Dec) and a coffee.
async fn alice(db: &TestDb) -> (UserStore, Vec<Transaction>) {
    let (_, store) = db.user("alice").await;
    let mut rents = Vec::new();
    for month in [10, 11, 12] {
        rents.push(
            store
                .create_transaction(&draft(
                    date(month, 1),
                    "RENT",
                    150_000,
                    "Checking",
                    "Landlord",
                ))
                .await
                .unwrap(),
        );
    }
    store
        .create_transaction(&draft(date(11, 2), "Coffee", 500, "Checking", "Cafe"))
        .await
        .unwrap();
    (store, rents)
}

/// The user's data, without the backup's creation time, for comparing.
async fn data(store: &UserStore) -> Backup {
    let mut backup = store.backup().await.unwrap();
    backup.created_at = chrono::DateTime::UNIX_EPOCH;
    backup
}

async fn points(store: &UserStore) -> Vec<UndoPoint> {
    store.undo_points().await.unwrap()
}

async fn version(store: &UserStore) -> u64 {
    store.data_version().await.unwrap()
}

/// Runs `change` and checks it moved the data version by one.
macro_rules! assert_bumps {
    ($store:expr, $change:expr) => {{
        let before = version($store).await;
        let result = $change;
        assert_eq!(version($store).await, before + 1, "{}", stringify!($change));
        result
    }};
}

mod data_version {
    use super::*;

    #[tokio::test]
    async fn starts_at_zero() {
        let db = TestDb::new().await;
        let (_, store) = db.user("alice").await;
        assert_eq!(version(&store).await, 0);
    }

    #[tokio::test]
    async fn moves_for_categories() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        let gas = assert_bumps!(&store, store.create_category("Gas").await.unwrap());
        assert_bumps!(&store, store.rename_category(gas.id, "Fuel").await.unwrap());
        assert_bumps!(&store, store.delete_category(gas.id).await.unwrap());
    }

    #[tokio::test]
    async fn moves_for_accounts() {
        let db = TestDb::new().await;
        let (store, rents) = alice(&db).await;
        let checking = rents[0].from.id;
        let landlord = rents[0].to.id;
        let update = AccountUpdate {
            tracked: Some(false),
            ..AccountUpdate::default()
        };
        assert_bumps!(
            &store,
            store.update_account(landlord, &update).await.unwrap()
        );
        assert_bumps!(
            &store,
            store.set_accounts_tracked(&[landlord], true).await.unwrap()
        );
        let cafe = store
            .accounts()
            .await
            .unwrap()
            .into_iter()
            .find(|a| a.name == "Cafe")
            .unwrap();
        assert_bumps!(
            &store,
            store
                .rename_accounts(&[cafe.id], "Coffee shop")
                .await
                .unwrap()
        );
        assert_bumps!(
            &store,
            store.merge_accounts(cafe.id, checking).await.unwrap()
        );
    }

    #[tokio::test]
    async fn moves_for_transactions() {
        let db = TestDb::new().await;
        let (store, rents) = alice(&db).await;
        let new = draft(date(11, 3), "Tea", 300, "Checking", "Cafe");
        let tea = assert_bumps!(&store, store.create_transaction(&new).await.unwrap());
        assert_bumps!(
            &store,
            store.update_transaction(tea.id, &new).await.unwrap()
        );
        assert_bumps!(&store, store.delete_transaction(tea.id).await.unwrap());
        let bulk = BulkEdit {
            ids: vec![rents[1].id],
            category: Some("Housing".into()),
            ..BulkEdit::default()
        };
        assert_bumps!(&store, store.bulk_edit(&bulk).await.unwrap());
        assert_bumps!(
            &store,
            store
                .update_transaction_with_matching(
                    rents[0].id,
                    &draft_of(&rents[0]),
                    &bulk,
                    BulkScope::All
                )
                .await
                .unwrap()
        );
        let batch = ImportBatch {
            transactions: vec![new],
            ..ImportBatch::default()
        };
        assert_bumps!(&store, store.import_transactions(&batch).await.unwrap());
    }

    #[tokio::test]
    async fn moves_for_reconcile() {
        let db = TestDb::new().await;
        let (store, rents) = alice(&db).await;
        let request = ReconcileRequest {
            statement_date: date(10, 31),
            balance: Money::from_cents(-150_000),
            transactions: vec![rents[0].id],
        };
        assert_bumps!(
            &store,
            store.reconcile(rents[0].from.id, &request).await.unwrap()
        );
    }

    #[tokio::test]
    async fn moves_for_repeats() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        let (repeat, _) = assert_bumps!(
            &store,
            store.create_repeat(&rent_repeat(), today()).await.unwrap()
        );
        assert_bumps!(
            &store,
            store
                .update_repeat(repeat.id, &rent_repeat(), today())
                .await
                .unwrap()
        );
        assert_bumps!(
            &store,
            store.delete_repeat(repeat.id, today()).await.unwrap()
        );
    }

    #[tokio::test]
    async fn moves_for_reset_and_restore() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        let backup = store.backup().await.unwrap();
        assert_bumps!(&store, store.reset_all().await.unwrap());
        assert_bumps!(&store, store.restore(&backup).await.unwrap());
    }

    #[tokio::test]
    async fn settings_and_topping_up_repeats_leave_it() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        store
            .create_repeat(&rent_repeat(), date(1, 1))
            .await
            .unwrap();
        let before = version(&store).await;
        store.save_settings(&UserSettings::default()).await.unwrap();
        assert!(store.extend_repeats(today()).await.unwrap() > 0);
        assert_eq!(version(&store).await, before);
    }

    #[tokio::test]
    async fn failed_change_leaves_it() {
        let db = TestDb::new().await;
        let (store, rents) = alice(&db).await;
        let before = version(&store).await;
        let bulk = BulkEdit {
            ids: vec![rents[1].id],
            to_account: Some("Checking".into()),
            ..BulkEdit::default()
        };
        assert!(store.bulk_edit(&bulk).await.is_err());
        assert_eq!(version(&store).await, before);
    }

    #[tokio::test]
    async fn is_per_user() {
        let db = TestDb::new().await;
        let (alice, _) = alice(&db).await;
        let (_, bob) = db.user("bob").await;
        bob.create_category("Gas").await.unwrap();
        assert_eq!(version(&alice).await, 4);
    }
}

mod recording {
    use super::*;

    async fn only_point(store: &UserStore) -> (UndoKind, String) {
        let points = points(store).await;
        assert_eq!(points.len(), 1, "{points:?}");
        (points[0].kind, points[0].label.clone())
    }

    #[tokio::test]
    async fn single_edits_take_no_point() {
        let db = TestDb::new().await;
        let (store, rents) = alice(&db).await;
        store
            .update_transaction(rents[0].id, &draft_of(&rents[0]))
            .await
            .unwrap();
        store.delete_transaction(rents[0].id).await.unwrap();
        store.create_category("Gas").await.unwrap();
        store.create_repeat(&rent_repeat(), today()).await.unwrap();
        assert_eq!(points(&store).await, []);
    }

    #[tokio::test]
    async fn merge_accounts() {
        let db = TestDb::new().await;
        let (store, rents) = alice(&db).await;
        store
            .create_transaction(&draft(date(11, 5), "Move", 100, "Ally 2", "Cafe"))
            .await
            .unwrap();
        let accounts = store.accounts().await.unwrap();
        let ally2 = accounts.iter().find(|a| a.name == "Ally 2").unwrap();
        store
            .merge_accounts(ally2.id, rents[0].from.id)
            .await
            .unwrap();
        assert_eq!(
            only_point(&store).await,
            (
                UndoKind::MergeAccounts,
                "Merged \"Ally 2\" into \"Checking\"".into()
            )
        );
    }

    #[tokio::test]
    async fn rename_accounts() {
        let db = TestDb::new().await;
        let (store, rents) = alice(&db).await;
        let cafe = store
            .accounts()
            .await
            .unwrap()
            .into_iter()
            .find(|a| a.name == "Cafe")
            .unwrap();
        store
            .rename_accounts(&[cafe.id, rents[0].to.id], "Payees")
            .await
            .unwrap();
        assert_eq!(
            only_point(&store).await,
            (
                UndoKind::RenameAccounts,
                "Renamed 2 accounts to \"Payees\"".into()
            )
        );
    }

    #[tokio::test]
    async fn rename_descriptions() {
        let db = TestDb::new().await;
        let (store, rents) = alice(&db).await;
        let bulk = BulkEdit {
            ids: rents.iter().map(|t| t.id).collect(),
            memo: Some("Rent".into()),
            ..BulkEdit::default()
        };
        store.bulk_edit(&bulk).await.unwrap();
        assert_eq!(
            only_point(&store).await,
            (
                UndoKind::RenameDescriptions,
                "Renamed 3 descriptions to \"Rent\"".into()
            )
        );
    }

    #[tokio::test]
    async fn empty_bulk_edit_takes_no_point() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        store.bulk_edit(&BulkEdit::default()).await.unwrap();
        assert_eq!(points(&store).await, []);
    }

    #[tokio::test]
    async fn edit_matching() {
        let db = TestDb::new().await;
        let (store, rents) = alice(&db).await;
        let mut edited = draft_of(&rents[0]);
        edited.category = "Housing".into();
        let bulk = BulkEdit {
            ids: vec![rents[1].id, rents[2].id],
            category: Some("Housing".into()),
            ..BulkEdit::default()
        };
        store
            .update_transaction_with_matching(rents[0].id, &edited, &bulk, BulkScope::All)
            .await
            .unwrap();
        assert_eq!(
            only_point(&store).await,
            (
                UndoKind::EditMatching,
                "Changed 3 transactions like \"RENT\"".into()
            )
        );
    }

    #[tokio::test]
    async fn edit_without_matches_takes_no_point() {
        let db = TestDb::new().await;
        let (store, rents) = alice(&db).await;
        store
            .update_transaction_with_matching(
                rents[0].id,
                &draft_of(&rents[0]),
                &BulkEdit::default(),
                BulkScope::All,
            )
            .await
            .unwrap();
        assert_eq!(points(&store).await, []);
    }

    #[tokio::test]
    async fn delete_category() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        let gas = store.create_category("Gas").await.unwrap();
        store.delete_category(gas.id).await.unwrap();
        assert_eq!(
            only_point(&store).await,
            (UndoKind::DeleteCategory, "Deleted category \"Gas\"".into())
        );
    }

    #[tokio::test]
    async fn edit_and_delete_repeat() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        let (repeat, _) = store.create_repeat(&rent_repeat(), today()).await.unwrap();
        store
            .update_repeat(repeat.id, &rent_repeat(), today())
            .await
            .unwrap();
        store.delete_repeat(repeat.id, today()).await.unwrap();
        let labels: Vec<(UndoKind, String)> = points(&store)
            .await
            .into_iter()
            .map(|p| (p.kind, p.label))
            .collect();
        assert_eq!(
            labels,
            [
                (UndoKind::DeleteRepeat, "Deleted repeat \"Rent\"".into()),
                (UndoKind::EditRepeat, "Edited repeat \"Rent\"".into()),
            ]
        );
    }

    #[tokio::test]
    async fn import_with_file_name() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        let batch = ImportBatch {
            transactions: vec![draft(date(11, 3), "Tea", 300, "Checking", "Cafe")],
            ..ImportBatch::default()
        }
        .with_file_name("C:\\Downloads\\bank.csv");
        store.import_transactions(&batch).await.unwrap();
        assert_eq!(
            only_point(&store).await,
            (
                UndoKind::Import,
                "Imported 1 transaction from \"bank.csv\"".into()
            )
        );
    }

    #[tokio::test]
    async fn import_without_file_name() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        let batch = ImportBatch {
            transactions: vec![draft(date(11, 3), "Tea", 300, "Checking", "Cafe")],
            ..ImportBatch::default()
        };
        store.import_transactions(&batch).await.unwrap();
        assert_eq!(only_point(&store).await.1, "Imported 1 transaction");
    }

    #[tokio::test]
    async fn failed_change_records_nothing() {
        let db = TestDb::new().await;
        let (store, rents) = alice(&db).await;
        let before = data(&store).await;
        // Copying To = Checking onto a payment from Checking fails inside the
        // transaction, after the restore point would have been taken.
        let bulk = BulkEdit {
            ids: vec![rents[1].id],
            to_account: Some("Checking".into()),
            ..BulkEdit::default()
        };
        let mut edited = draft_of(&rents[0]);
        edited.category = "Housing".into();
        let result = store
            .update_transaction_with_matching(rents[0].id, &edited, &bulk, BulkScope::All)
            .await;
        assert!(result.is_err());
        assert_eq!(points(&store).await, []);
        assert_eq!(data(&store).await, before);
    }

    #[tokio::test]
    async fn keeps_the_newest_ten() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        for i in 0..=UNDO_POINTS_KEPT {
            let category = store.create_category(&format!("C{i}")).await.unwrap();
            store.delete_category(category.id).await.unwrap();
        }
        let labels: Vec<String> = points(&store).await.into_iter().map(|p| p.label).collect();
        assert_eq!(labels.len(), UNDO_POINTS_KEPT);
        assert_eq!(labels[0], "Deleted category \"C10\"");
        assert_eq!(labels[UNDO_POINTS_KEPT - 1], "Deleted category \"C1\"");
    }

    #[tokio::test]
    async fn changes_since_counts_later_writes() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        let gas = store.create_category("Gas").await.unwrap();
        store.delete_category(gas.id).await.unwrap();
        assert_eq!(points(&store).await[0].changes_since, 0);
        store.create_category("Food").await.unwrap();
        store.create_category("Fun").await.unwrap();
        assert_eq!(points(&store).await[0].changes_since, 2);
    }

    #[tokio::test]
    async fn points_are_per_user() {
        let db = TestDb::new().await;
        let (alice, _) = alice(&db).await;
        let (_, bob) = db.user("bob").await;
        let gas = alice.create_category("Gas").await.unwrap();
        alice.delete_category(gas.id).await.unwrap();
        assert_eq!(points(&bob).await, []);
    }

    #[tokio::test]
    async fn restore_clears_points() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        let backup = store.backup().await.unwrap();
        let gas = store.create_category("Gas").await.unwrap();
        store.delete_category(gas.id).await.unwrap();
        store.restore(&backup).await.unwrap();
        assert_eq!(points(&store).await, []);
    }

    #[tokio::test]
    async fn delete_all_data_clears_points() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        let gas = store.create_category("Gas").await.unwrap();
        store.delete_category(gas.id).await.unwrap();
        store.reset_all().await.unwrap();
        assert_eq!(points(&store).await, []);
    }
}

mod this_and_later {
    use super::*;

    #[tokio::test]
    async fn copies_only_to_later_matches_with_the_amount() {
        let db = TestDb::new().await;
        let (store, rents) = alice(&db).await;
        let mut edited = draft_of(&rents[1]);
        edited.amount = Money::from_cents(160_000);
        // The server keeps only listed matches in scope, even if the
        // request lists an earlier one.
        let bulk = BulkEdit {
            ids: vec![rents[0].id, rents[2].id],
            amount: Some(Money::from_cents(160_000)),
            ..BulkEdit::default()
        };
        let (_, matching) = store
            .update_transaction_with_matching(rents[1].id, &edited, &bulk, BulkScope::ThisAndLater)
            .await
            .unwrap();
        assert_eq!(matching, 1);
        let amounts: Vec<i64> = store
            .transactions()
            .await
            .unwrap()
            .into_iter()
            .filter(|t| t.memo == "RENT")
            .map(|t| t.amount.cents())
            .collect();
        // Newest first: Dec, Nov, Oct.
        assert_eq!(amounts, [160_000, 160_000, 150_000]);
    }

    #[tokio::test]
    async fn uses_the_new_date() {
        let db = TestDb::new().await;
        let (store, rents) = alice(&db).await;
        let mut edited = draft_of(&rents[0]);
        edited.date = date(11, 15);
        edited.category = "Housing".into();
        let bulk = BulkEdit {
            ids: vec![rents[1].id, rents[2].id],
            category: Some("Housing".into()),
            ..BulkEdit::default()
        };
        let (_, matching) = store
            .update_transaction_with_matching(rents[0].id, &edited, &bulk, BulkScope::ThisAndLater)
            .await
            .unwrap();
        assert_eq!(matching, 1);
    }

    #[tokio::test]
    async fn all_never_copies_the_amount() {
        let db = TestDb::new().await;
        let (store, rents) = alice(&db).await;
        let mut edited = draft_of(&rents[0]);
        edited.category = "Housing".into();
        let bulk = BulkEdit {
            ids: vec![rents[1].id],
            category: Some("Housing".into()),
            amount: Some(Money::from_cents(1)),
            ..BulkEdit::default()
        };
        store
            .update_transaction_with_matching(rents[0].id, &edited, &bulk, BulkScope::All)
            .await
            .unwrap();
        let txns = store.transactions().await.unwrap();
        let nov = txns.iter().find(|t| t.id == rents[1].id).unwrap();
        assert_eq!(nov.amount, Money::from_cents(150_000));
    }
}

mod undo {
    use super::*;

    #[tokio::test]
    async fn lists_newest_first() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        for name in ["Gas", "Fun"] {
            let category = store.create_category(name).await.unwrap();
            store.delete_category(category.id).await.unwrap();
        }
        let points = points(&store).await;
        assert!(points[0].id > points[1].id);
        assert_eq!(points[0].label, "Deleted category \"Fun\"");
    }

    #[tokio::test]
    async fn puts_the_data_back_exactly() {
        let db = TestDb::new().await;
        let (store, rents) = alice(&db).await;
        store.create_repeat(&rent_repeat(), today()).await.unwrap();
        store
            .reconcile(
                rents[0].from.id,
                &ReconcileRequest {
                    statement_date: date(10, 31),
                    balance: Money::from_cents(-150_000),
                    transactions: vec![rents[0].id],
                },
            )
            .await
            .unwrap();
        let before = data(&store).await;
        let cafe = store
            .accounts()
            .await
            .unwrap()
            .into_iter()
            .find(|a| a.name == "Cafe")
            .unwrap();
        store.merge_accounts(cafe.id, rents[0].to.id).await.unwrap();
        assert_ne!(data(&store).await, before);
        let point = points(&store).await.remove(0);
        store.undo(point.id).await.unwrap();
        assert_eq!(data(&store).await, before);
    }

    #[tokio::test]
    async fn keeps_the_current_settings() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        let gas = store.create_category("Gas").await.unwrap();
        store.delete_category(gas.id).await.unwrap();
        let settings = UserSettings {
            start_page: StartPage::Lookahead,
            ..UserSettings::default()
        };
        store.save_settings(&settings).await.unwrap();
        let point = points(&store).await.remove(0);
        store.undo(point.id).await.unwrap();
        assert_eq!(store.settings().await.unwrap(), settings);
    }

    #[tokio::test]
    async fn undoes_later_changes_too() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        let gas = store.create_category("Gas").await.unwrap();
        let before = data(&store).await;
        store.delete_category(gas.id).await.unwrap();
        store.create_category("Food").await.unwrap();
        let point = points(&store).await.remove(0);
        let summary = store.undo(point.id).await.unwrap();
        assert_eq!(summary.point.changes_since, 1);
        assert_eq!(summary.point.label, "Deleted category \"Gas\"");
        assert_eq!(summary.restored, before.counts());
        assert_eq!(data(&store).await, before);
    }

    #[tokio::test]
    async fn removes_the_point_and_newer_ones_and_keeps_older() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        for name in ["A", "B", "C"] {
            let category = store.create_category(name).await.unwrap();
            store.delete_category(category.id).await.unwrap();
        }
        let middle = points(&store).await.remove(1);
        store.undo(middle.id).await.unwrap();
        let labels: Vec<String> = points(&store).await.into_iter().map(|p| p.label).collect();
        assert_eq!(labels, ["Deleted category \"A\""]);
    }

    #[tokio::test]
    async fn moves_the_version() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        let gas = store.create_category("Gas").await.unwrap();
        store.delete_category(gas.id).await.unwrap();
        let point = points(&store).await.remove(0);
        assert_bumps!(&store, store.undo(point.id).await.unwrap());
    }

    #[tokio::test]
    async fn can_undo_again() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        let gas = store.create_category("Gas").await.unwrap();
        let first = data(&store).await;
        store.delete_category(gas.id).await.unwrap();
        let fun = store.create_category("Fun").await.unwrap();
        store.delete_category(fun.id).await.unwrap();
        let newest = points(&store).await.remove(0);
        store.undo(newest.id).await.unwrap();
        let older = points(&store).await.remove(0);
        assert_eq!(older.changes_since, 3);
        store.undo(older.id).await.unwrap();
        assert_eq!(data(&store).await, first);
        assert_eq!(points(&store).await, []);
    }

    #[tokio::test]
    async fn another_users_point_is_not_found() {
        let db = TestDb::new().await;
        let (alice, _) = alice(&db).await;
        let (_, bob) = db.user("bob").await;
        let gas = alice.create_category("Gas").await.unwrap();
        alice.delete_category(gas.id).await.unwrap();
        let point = points(&alice).await.remove(0);
        assert!(matches!(
            bob.undo(point.id).await,
            Err(StoreError::NotFound { .. })
        ));
        assert_eq!(points(&alice).await.len(), 1);
    }

    #[tokio::test]
    async fn missing_point_is_not_found() {
        let db = TestDb::new().await;
        let (store, _) = alice(&db).await;
        assert!(matches!(
            store.undo(UndoId(999)).await,
            Err(StoreError::NotFound { .. })
        ));
    }
}
