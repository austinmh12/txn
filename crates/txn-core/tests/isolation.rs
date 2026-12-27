//! Integration tests that users never see or change each other's data, and
//! for per-user settings, against throwaway databases on the local test
//! server.

#![cfg(feature = "testing")]
#![expect(clippy::unwrap_used, reason = "test helpers panic on setup failure")]

use chrono::NaiveDate;
use txn_core::api::AccountUpdate;
use txn_core::bulk::BulkEdit;
use txn_core::colors::{Palette, Rgb};
use txn_core::import::ImportBatch;
use txn_core::testing::TestDb;
use txn_core::{
    Money, StartPage, StoreError, SummarySection, Theme, Transaction, TransactionDraft,
    UserSettings, UserStore,
};

fn draft(memo: &str) -> TransactionDraft {
    TransactionDraft {
        date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
        memo: memo.into(),
        amount: Money::from_cents(5000),
        category: "Food".into(),
        from_account: "Checking".into(),
        to_account: "Grocer".into(),
        from_cleared: false,
        to_cleared: false,
    }
}

/// Alice and Bob, each with one transaction using the same names.
async fn two_users(db: &TestDb) -> (UserStore, Transaction, UserStore, Transaction) {
    let (_, alice) = db.user("alice").await;
    let (_, bob) = db.user("bob").await;
    let alices = alice.create_transaction(&draft("Alice's")).await.unwrap();
    let bobs = bob.create_transaction(&draft("Bob's")).await.unwrap();
    (alice, alices, bob, bobs)
}

fn is_not_found(result: &Result<impl std::fmt::Debug, StoreError>) -> bool {
    matches!(result, Err(StoreError::NotFound { .. }))
}

mod names {
    use super::*;

    #[tokio::test]
    async fn same_names_are_allowed_for_different_users() {
        let db = TestDb::new().await;
        let (alice, _, bob, _) = two_users(&db).await;
        let names = |accounts: Vec<txn_core::Account>| -> Vec<String> {
            accounts.into_iter().map(|a| a.name).collect()
        };
        assert_eq!(
            names(alice.accounts().await.unwrap()),
            names(bob.accounts().await.unwrap())
        );
    }

    #[tokio::test]
    async fn same_names_are_different_rows() {
        let db = TestDb::new().await;
        let (_, alices, _, bobs) = two_users(&db).await;
        assert_ne!(
            (alices.from.id, alices.category.id),
            (bobs.from.id, bobs.category.id)
        );
    }

    #[tokio::test]
    async fn same_category_name_can_be_created_by_both() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let (_, bob) = db.user("bob").await;
        alice.create_category("Gas").await.unwrap();
        assert!(bob.create_category("gas").await.is_ok());
    }

    #[tokio::test]
    async fn each_user_has_their_own_built_ins() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let (_, bob) = db.user("bob").await;
        assert_ne!(
            alice.other_category().await.unwrap().id,
            bob.other_category().await.unwrap().id
        );
    }
}

mod reads {
    use super::*;

    #[tokio::test]
    async fn snapshot_shows_only_own_rows() {
        let db = TestDb::new().await;
        let (alice, _, _, _) = two_users(&db).await;
        let snapshot = alice.snapshot().await.unwrap();
        assert_eq!(
            (
                snapshot.transactions.len(),
                snapshot.accounts.len(),
                snapshot.categories.len()
            ),
            (1, 2, 3)
        );
    }

    #[tokio::test]
    async fn transactions_are_only_own() {
        let db = TestDb::new().await;
        let (alice, alices, _, _) = two_users(&db).await;
        assert_eq!(alice.transactions().await.unwrap(), [alices]);
    }

    #[tokio::test]
    async fn account_of_another_user_is_not_found() {
        let db = TestDb::new().await;
        let (alice, _, _, bobs) = two_users(&db).await;
        assert!(is_not_found(&alice.account(bobs.from.id).await));
    }
}

mod writes {
    use super::*;

    #[tokio::test]
    async fn updating_another_users_transaction_is_not_found() {
        let db = TestDb::new().await;
        let (alice, _, _, bobs) = two_users(&db).await;
        assert!(is_not_found(
            &alice.update_transaction(bobs.id, &draft("Mine now")).await
        ));
    }

    #[tokio::test]
    async fn updating_another_users_transaction_leaves_it_unchanged() {
        let db = TestDb::new().await;
        let (alice, _, bob, bobs) = two_users(&db).await;
        let _ = alice.update_transaction(bobs.id, &draft("Mine now")).await;
        assert_eq!(bob.transactions().await.unwrap(), [bobs]);
    }

    #[tokio::test]
    async fn deleting_another_users_transaction_is_not_found() {
        let db = TestDb::new().await;
        let (alice, _, bob, bobs) = two_users(&db).await;
        let result = alice.delete_transaction(bobs.id).await;
        assert_eq!(
            (
                is_not_found(&result),
                bob.transactions().await.unwrap().len()
            ),
            (true, 1)
        );
    }

    #[tokio::test]
    async fn another_users_category_is_not_found() {
        let db = TestDb::new().await;
        let (alice, _, _, bobs) = two_users(&db).await;
        assert_eq!(
            (
                is_not_found(&alice.rename_category(bobs.category.id, "Mine").await),
                is_not_found(&alice.delete_category(bobs.category.id).await)
            ),
            (true, true)
        );
    }

    #[tokio::test]
    async fn another_users_account_cannot_be_updated() {
        let db = TestDb::new().await;
        let (alice, _, _, bobs) = two_users(&db).await;
        let update = AccountUpdate {
            name: Some("Mine".into()),
            tracked: None,
        };
        assert!(is_not_found(
            &alice.update_account(bobs.from.id, &update).await
        ));
    }

    #[tokio::test]
    async fn another_users_accounts_cannot_be_merged_or_renamed() {
        let db = TestDb::new().await;
        let (alice, alices, _, bobs) = two_users(&db).await;
        assert_eq!(
            (
                is_not_found(&alice.merge_accounts(bobs.from.id, alices.from.id).await),
                is_not_found(&alice.merge_accounts(alices.to.id, bobs.from.id).await),
                is_not_found(&alice.rename_accounts(&[bobs.from.id], "Mine").await)
            ),
            (true, true, true)
        );
    }

    #[tokio::test]
    async fn tracking_ignores_another_users_accounts() {
        let db = TestDb::new().await;
        let (alice, _, bob, bobs) = two_users(&db).await;
        let changed = alice
            .set_accounts_tracked(&[bobs.from.id], false)
            .await
            .unwrap();
        assert_eq!(
            (changed, bob.account(bobs.from.id).await.unwrap().tracked),
            (0, true)
        );
    }

    #[tokio::test]
    async fn bulk_edit_ignores_another_users_transactions() {
        let db = TestDb::new().await;
        let (alice, _, bob, bobs) = two_users(&db).await;
        let changed = alice
            .bulk_edit(&BulkEdit {
                ids: vec![bobs.id],
                memo: Some("Mine".into()),
                ..BulkEdit::default()
            })
            .await
            .unwrap();
        assert_eq!(
            (changed, bob.transactions().await.unwrap()[0].memo.as_str()),
            (0, "Bob's")
        );
    }

    #[tokio::test]
    async fn import_creates_accounts_for_the_importing_user_only() {
        let db = TestDb::new().await;
        let (alice, _, bob, _) = two_users(&db).await;
        alice
            .import_transactions(&ImportBatch {
                transactions: vec![TransactionDraft {
                    to_account: "Cafe".into(),
                    ..draft("Coffee")
                }],
                untracked_accounts: vec!["Cafe".into()],
                cleared_account: None,
                file_name: None,
                replaces: Vec::new(),
            })
            .await
            .unwrap();
        assert!(
            bob.accounts()
                .await
                .unwrap()
                .iter()
                .all(|account| account.name != "Cafe")
        );
    }

    #[tokio::test]
    async fn database_refuses_a_row_pointing_at_another_users_account() {
        let db = TestDb::new().await;
        let (_, alices, _, bobs) = two_users(&db).await;
        let result = sqlx::query("UPDATE transactions SET from_account_id = $1 WHERE id = $2")
            .bind(bobs.from.id)
            .bind(alices.id)
            .execute(db.store().pool())
            .await;
        assert!(result.is_err(), "{result:?}");
    }
}

mod repeats {
    use txn_core::schedule::{Interval, Schedule};
    use txn_core::{Repeat, RepeatDraft};

    use super::*;

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 14).unwrap()
    }

    fn monthly(memo: &str) -> RepeatDraft {
        RepeatDraft {
            transaction: draft(memo),
            rule: Schedule {
                every: 1,
                interval: Interval::Month,
                until: None,
            },
        }
    }

    /// Alice and Bob, each with a monthly repeat using the same names.
    async fn two_repeats(db: &TestDb) -> (UserStore, Repeat, UserStore, Repeat) {
        let (_, alice) = db.user("alice").await;
        let (_, bob) = db.user("bob").await;
        let alices = alice.create_repeat(&monthly("Alice's"), today()).await;
        let bobs = bob.create_repeat(&monthly("Bob's"), today()).await;
        (alice, alices.unwrap().0, bob, bobs.unwrap().0)
    }

    #[tokio::test]
    async fn snapshot_shows_only_own_repeats() {
        let db = TestDb::new().await;
        let (alice, _, _, _) = two_repeats(&db).await;
        let memos: Vec<String> = alice
            .snapshot()
            .await
            .unwrap()
            .repeats
            .into_iter()
            .map(|r| r.memo)
            .collect();
        assert_eq!(memos, ["Alice's"]);
    }

    #[tokio::test]
    async fn updating_another_users_repeat_is_not_found() {
        let db = TestDb::new().await;
        let (alice, _, _, bobs) = two_repeats(&db).await;
        let result = alice
            .update_repeat(bobs.id, &monthly("Mine now"), today())
            .await;
        assert!(is_not_found(&result), "{result:?}");
    }

    #[tokio::test]
    async fn updating_another_users_repeat_leaves_their_rows() {
        let db = TestDb::new().await;
        let (alice, _, bob, bobs) = two_repeats(&db).await;
        let _ = alice
            .update_repeat(bobs.id, &monthly("Mine now"), today())
            .await;
        let txns = bob.transactions().await.unwrap();
        assert!(
            txns.len() == 13 && txns.iter().all(|t| t.memo == "Bob's"),
            "{txns:?}"
        );
    }

    #[tokio::test]
    async fn deleting_another_users_repeat_is_not_found() {
        let db = TestDb::new().await;
        let (alice, _, bob, bobs) = two_repeats(&db).await;
        let result = alice.delete_repeat(bobs.id, today()).await;
        assert!(
            is_not_found(&result) && bob.transactions().await.unwrap().len() == 13,
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn extend_tops_up_only_own_repeats() {
        let db = TestDb::new().await;
        let (alice, _, bob, _) = two_repeats(&db).await;
        let later = NaiveDate::from_ymd_opt(2027, 3, 1).unwrap();
        alice.extend_repeats(later).await.unwrap();
        assert_eq!(
            (
                alice.transactions().await.unwrap().len(),
                bob.transactions().await.unwrap().len()
            ),
            (16, 13)
        );
    }

    #[tokio::test]
    async fn reset_keeps_another_users_repeats() {
        let db = TestDb::new().await;
        let (alice, _, bob, _) = two_repeats(&db).await;
        alice.reset_all().await.unwrap();
        assert_eq!(bob.repeats().await.unwrap().len(), 1);
    }
}

mod reconcile {
    use txn_core::api::ReconcileRequest;

    use super::*;

    /// Balances Alice's or Bob's Checking with their one -$50.00 transaction.
    fn request(txn: &Transaction) -> ReconcileRequest {
        ReconcileRequest {
            statement_date: txn.date,
            balance: Money::from_cents(-5000),
            transactions: vec![txn.id],
        }
    }

    #[tokio::test]
    async fn another_users_account_is_not_found() {
        let db = TestDb::new().await;
        let (alice, _, _, bobs) = two_users(&db).await;
        let result = alice.reconcile(bobs.from.id, &request(&bobs)).await;
        assert!(is_not_found(&result), "{result:?}");
    }

    #[tokio::test]
    async fn another_users_transaction_is_refused() {
        let db = TestDb::new().await;
        let (alice, alices, _, bobs) = two_users(&db).await;
        let result = alice
            .reconcile(
                alices.from.id,
                &ReconcileRequest {
                    transactions: vec![alices.id, bobs.id],
                    ..request(&alices)
                },
            )
            .await;
        assert!(
            matches!(result, Err(StoreError::Validation(_))),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn another_users_transaction_stays_uncleared() {
        let db = TestDb::new().await;
        let (alice, alices, bob, bobs) = two_users(&db).await;
        let _ = alice
            .reconcile(
                alices.from.id,
                &ReconcileRequest {
                    transactions: vec![bobs.id],
                    ..request(&alices)
                },
            )
            .await;
        assert!(!bob.transactions().await.unwrap()[0].from_cleared);
    }

    #[tokio::test]
    async fn reconciliations_are_only_own() {
        let db = TestDb::new().await;
        let (alice, alices, bob, _) = two_users(&db).await;
        alice
            .reconcile(alices.from.id, &request(&alices))
            .await
            .unwrap();
        assert_eq!(bob.snapshot().await.unwrap().reconciliations.len(), 0);
    }
}

mod reset_all {
    use super::*;

    #[tokio::test]
    async fn clears_only_the_users_own_data() {
        let db = TestDb::new().await;
        let (alice, _, bob, bobs) = two_users(&db).await;
        alice.reset_all().await.unwrap();
        assert_eq!(bob.transactions().await.unwrap(), [bobs]);
    }

    #[tokio::test]
    async fn keeps_the_users_built_ins() {
        let db = TestDb::new().await;
        let (alice, _, _, _) = two_users(&db).await;
        alice.reset_all().await.unwrap();
        let names: Vec<_> = alice
            .categories()
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(names, ["Other", "Start"]);
    }

    #[tokio::test]
    async fn counts_only_the_users_rows() {
        let db = TestDb::new().await;
        let (alice, _, _, _) = two_users(&db).await;
        let reset = alice.reset_all().await.unwrap();
        assert_eq!(
            (reset.transactions, reset.accounts, reset.categories),
            (1, 2, 1)
        );
    }
}

mod settings {
    use super::*;

    fn custom() -> UserSettings {
        UserSettings {
            start_page: StartPage::Lookahead,
            pie_slices: 3,
            theme: Theme::Dark,
            colors: Palette {
                accent: Some(Rgb::from_u32(0x00b7_e1cd)),
                ..Palette::default()
            },
            amount_words: vec!["Venmo".into(), "Square".into()],
            folded: vec![SummarySection::Chart, SummarySection::Year],
            checklist_hidden: true,
            upcoming_days: Some(30),
            track_new_accounts: false,
        }
    }

    #[tokio::test]
    async fn default_when_never_saved() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        assert_eq!(alice.settings().await.unwrap(), UserSettings::default());
    }

    #[tokio::test]
    async fn round_trip() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        alice.save_settings(&custom()).await.unwrap();
        assert_eq!(alice.settings().await.unwrap(), custom());
    }

    #[tokio::test]
    async fn saving_again_replaces() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        alice.save_settings(&custom()).await.unwrap();
        alice.save_settings(&UserSettings::default()).await.unwrap();
        assert_eq!(alice.settings().await.unwrap(), UserSettings::default());
    }

    #[tokio::test]
    async fn are_per_user() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let (_, bob) = db.user("bob").await;
        alice.save_settings(&custom()).await.unwrap();
        assert_eq!(bob.settings().await.unwrap(), UserSettings::default());
    }

    #[tokio::test]
    async fn pie_slices_are_clamped_when_saved() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        alice
            .save_settings(&UserSettings {
                pie_slices: 500,
                ..UserSettings::default()
            })
            .await
            .unwrap();
        assert_eq!(alice.settings().await.unwrap().pie_slices, 8);
    }

    #[tokio::test]
    async fn stored_sync_minutes_still_load() {
        let db = TestDb::new().await;
        let (alice_user, alice) = db.user("alice").await;
        sqlx::query(
            r#"INSERT INTO user_settings (user_id, settings)
               VALUES ($1, '{"start_page": "lookahead", "sync_minutes": 15, "theme": "dark"}')"#,
        )
        .bind(alice_user.id)
        .execute(db.store().pool())
        .await
        .unwrap();
        assert_eq!(
            alice.settings().await.unwrap(),
            UserSettings {
                start_page: StartPage::Lookahead,
                theme: Theme::Dark,
                ..UserSettings::default()
            }
        );
    }

    #[tokio::test]
    async fn stored_settings_without_amount_words_load_paypal() {
        let db = TestDb::new().await;
        let (alice_user, alice) = db.user("alice").await;
        sqlx::query(
            r#"INSERT INTO user_settings (user_id, settings)
               VALUES ($1, '{"start_page": "lookahead", "pie_slices": 3, "theme": "dark"}')"#,
        )
        .bind(alice_user.id)
        .execute(db.store().pool())
        .await
        .unwrap();
        assert_eq!(alice.settings().await.unwrap().amount_words, ["PayPal"]);
    }

    #[tokio::test]
    async fn stored_settings_without_folded_or_checklist_load_the_defaults() {
        let db = TestDb::new().await;
        let (alice_user, alice) = db.user("alice").await;
        sqlx::query(
            r#"INSERT INTO user_settings (user_id, settings)
               VALUES ($1, '{"start_page": "lookahead", "amount_words": ["Venmo"]}')"#,
        )
        .bind(alice_user.id)
        .execute(db.store().pool())
        .await
        .unwrap();
        let settings = alice.settings().await.unwrap();
        assert_eq!(
            (settings.folded, settings.checklist_hidden),
            (Vec::new(), false)
        );
    }

    #[tokio::test]
    async fn stored_folded_drops_unknown_and_repeated_sections() {
        let db = TestDb::new().await;
        let (alice_user, alice) = db.user("alice").await;
        sqlx::query(
            r#"INSERT INTO user_settings (user_id, settings)
               VALUES ($1, '{"folded": ["year", "pies", "chart", "year"]}')"#,
        )
        .bind(alice_user.id)
        .execute(db.store().pool())
        .await
        .unwrap();
        assert_eq!(
            alice.settings().await.unwrap().folded,
            [SummarySection::Chart, SummarySection::Year]
        );
    }

    #[tokio::test]
    async fn folded_is_deduplicated_when_saved() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        alice
            .save_settings(&UserSettings {
                folded: vec![
                    SummarySection::Year,
                    SummarySection::Month,
                    SummarySection::Year,
                ],
                ..UserSettings::default()
            })
            .await
            .unwrap();
        assert_eq!(
            alice.settings().await.unwrap().folded,
            [SummarySection::Month, SummarySection::Year]
        );
    }

    #[tokio::test]
    async fn an_empty_amount_words_list_round_trips() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        alice
            .save_settings(&UserSettings {
                amount_words: Vec::new(),
                ..UserSettings::default()
            })
            .await
            .unwrap();
        assert_eq!(
            alice.settings().await.unwrap().amount_words,
            Vec::<String>::new()
        );
    }

    #[tokio::test]
    async fn amount_words_are_cleaned_when_saved() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        alice
            .save_settings(&UserSettings {
                amount_words: vec![" Venmo ".into(), String::new(), "VENMO".into()],
                ..UserSettings::default()
            })
            .await
            .unwrap();
        assert_eq!(alice.settings().await.unwrap().amount_words, ["Venmo"]);
    }

    #[tokio::test]
    async fn unreadable_fields_fall_back_to_defaults() {
        let db = TestDb::new().await;
        let (alice_user, alice) = db.user("alice").await;
        sqlx::query(
            r#"INSERT INTO user_settings (user_id, settings)
               VALUES ($1, '{"theme": "dark", "start_page": 7, "extra": true}')"#,
        )
        .bind(alice_user.id)
        .execute(db.store().pool())
        .await
        .unwrap();
        assert_eq!(
            alice.settings().await.unwrap(),
            UserSettings {
                theme: Theme::Dark,
                ..UserSettings::default()
            }
        );
    }
}
