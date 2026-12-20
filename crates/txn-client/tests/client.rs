//! Tests of [`txn_client::Client`] against the real `txn-server` router,
//! served on a free local port over a throwaway [`TestDb`] (never the real
//! `transactions` database).

#![expect(clippy::unwrap_used, reason = "test helpers panic on setup failure")]

use chrono::NaiveDate;
use txn_client::{Client, ClientError, SignIn, SignInOptions};
use txn_core::api::{AccountUpdate, LowBalanceChange, SettingsResponse, Versions};
use txn_core::bulk::BulkEdit;
use txn_core::import::ImportBatch;
use txn_core::messages::{BAD_LOGIN, NOT_SIGNED_IN, server_unreachable};
use txn_core::testing::{TEST_PASSWORD, TestDb, test_secret_key};
use txn_core::{Credentials, Money, ServerUrl, StartPage, Theme, TransactionDraft, UserSettings};

/// A running server over its own test database. Keep it alive for the test.
struct Server {
    db: TestDb,
    url: ServerUrl,
}

impl Server {
    /// Starts `txn_server::router` on `127.0.0.1:0` with users "alice" and
    /// "bob".
    async fn start() -> Self {
        let db = TestDb::new().await;
        db.user("alice").await;
        db.user("bob").await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = ServerUrl::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let app = txn_server::router_with(
            txn_server::AppState::new(db.store()).with_secret_key(Some(test_secret_key())),
        );
        tokio::spawn(async move { axum::serve(listener, app).await });
        Self { db, url }
    }

    async fn sign_in(&self, username: &str) -> Client {
        sign_in(&self.url, &credentials(username, TEST_PASSWORD))
            .await
            .unwrap()
    }
}

/// Signs in with the default options, for users without two-factor sign-in.
async fn sign_in(server: &ServerUrl, credentials: &Credentials) -> Result<Client, ClientError> {
    Client::sign_in(server, credentials, SignInOptions::default())
        .await
        .and_then(SignIn::into_client)
}

fn credentials(username: &str, password: &str) -> Credentials {
    Credentials {
        username: username.to_owned(),
        password: password.to_owned(),
    }
}

fn date(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, day).unwrap()
}

fn txn_draft(memo: &str, category: &str) -> TransactionDraft {
    TransactionDraft {
        date: date(24),
        memo: memo.to_owned(),
        amount: Money::from_cents(2_500),
        category: category.to_owned(),
        from_account: "Checking".to_owned(),
        to_account: "Grocer".to_owned(),
        from_cleared: false,
        to_cleared: false,
    }
}

fn assert_send_sync_clone<T: Send + Sync + Clone>() {}

#[test]
fn client_is_send_sync_and_clone() {
    assert_send_sync_clone::<Client>();
}

mod sign_in {
    use super::*;

    #[tokio::test]
    async fn keeps_the_stored_username_and_server() {
        let server = Server::start().await;
        let client = sign_in(&server.url, &credentials("ALICE", TEST_PASSWORD))
            .await
            .unwrap();
        assert_eq!((client.username(), client.server()), ("alice", &server.url));
    }

    #[tokio::test]
    async fn wrong_password_is_bad_login() {
        let server = Server::start().await;
        let error = sign_in(&server.url, &credentials("alice", "wrong-password"))
            .await
            .unwrap_err();
        assert!(matches!(error, ClientError::BadLogin), "{error:?}");
    }

    #[tokio::test]
    async fn bad_login_reads_wrong_username_or_password() {
        let server = Server::start().await;
        let error = sign_in(&server.url, &credentials("nobody", TEST_PASSWORD))
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), BAD_LOGIN);
    }

    #[tokio::test]
    async fn closed_port_is_unreachable() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = ServerUrl::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        drop(listener);
        let error = sign_in(&url, &credentials("alice", TEST_PASSWORD))
            .await
            .unwrap_err();
        assert_eq!(
            (
                matches!(error, ClientError::Unreachable { .. }),
                error.to_string()
            ),
            (true, server_unreachable(url.as_str()))
        );
    }
}

mod session {
    use super::*;

    #[tokio::test]
    async fn sign_out_makes_other_clones_unauthorized() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let clone = client.clone();
        client.sign_out().await.unwrap();
        let error = clone.snapshot().await.unwrap_err();
        assert!(matches!(error, ClientError::Unauthorized), "{error:?}");
    }

    #[tokio::test]
    async fn unauthorized_reads_not_signed_in() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        client.clone().sign_out().await.unwrap();
        assert_eq!(
            client.categories().await.unwrap_err().to_string(),
            NOT_SIGNED_IN
        );
    }
}

mod settings {
    use super::*;

    #[tokio::test]
    async fn default_before_saving() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        assert_eq!(
            client.settings().await.unwrap(),
            SettingsResponse::default()
        );
    }

    #[tokio::test]
    async fn saved_settings_round_trip() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let saved = UserSettings {
            start_page: StartPage::Repeats,
            theme: Theme::Light,
            ..UserSettings::default()
        };
        client.save_settings(&saved).await.unwrap();
        assert_eq!(
            client.settings().await.unwrap(),
            SettingsResponse {
                settings: saved,
                settings_version: 1,
            }
        );
    }
}

mod versions {
    use super::*;

    #[tokio::test]
    async fn follow_data_and_settings_changes() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        client
            .create_transaction(&txn_draft("Coffee", "Food"))
            .await
            .unwrap();
        client
            .save_settings(&UserSettings::default())
            .await
            .unwrap();
        assert_eq!(
            client.versions().await.unwrap(),
            Versions {
                data: 1,
                settings: 1,
            }
        );
    }

    #[tokio::test]
    async fn snapshot_carries_the_data_version() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        client
            .create_transaction(&txn_draft("Coffee", "Food"))
            .await
            .unwrap();
        assert_eq!(client.snapshot().await.unwrap().data_version, 1);
    }

    #[tokio::test]
    async fn are_per_user() {
        let server = Server::start().await;
        let alice = server.sign_in("alice").await;
        let bob = server.sign_in("bob").await;
        alice
            .create_transaction(&txn_draft("Coffee", "Food"))
            .await
            .unwrap();
        assert_eq!(bob.versions().await.unwrap(), Versions::default());
    }

    #[tokio::test]
    async fn need_a_session() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let other = client.clone();
        client.sign_out().await.unwrap();
        assert!(other.versions().await.unwrap_err().is_unauthorized());
    }
}

mod password {
    use super::*;

    #[tokio::test]
    async fn change_lets_the_user_sign_in_with_the_new_password() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        client
            .change_password(TEST_PASSWORD, "a-new-password")
            .await
            .unwrap();
        let again = sign_in(&server.url, &credentials("alice", "a-new-password")).await;
        assert!(again.is_ok());
    }

    #[tokio::test]
    async fn wrong_current_password_is_bad_login_not_unauthorized() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let error = client
            .change_password("not-it-at-all", "a-new-password")
            .await
            .unwrap_err();
        assert!(matches!(error, ClientError::BadLogin), "{error:?}");
    }

    #[tokio::test]
    async fn too_short_is_a_server_error_with_status_422() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let error = client
            .change_password(TEST_PASSWORD, "short")
            .await
            .unwrap_err();
        assert!(
            matches!(error, ClientError::Server { status: 422, .. }),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn change_keeps_this_client_signed_in() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        client
            .change_password(TEST_PASSWORD, "a-new-password")
            .await
            .unwrap();
        assert!(client.snapshot().await.is_ok());
    }
}

mod categories {
    use super::*;

    #[tokio::test]
    async fn create_rename_list_and_delete() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let food = client.create_category("Food").await.unwrap();
        let renamed = client.rename_category(food.id, "Groceries").await.unwrap();
        client
            .create_transaction(&txn_draft("Shop", "Groceries"))
            .await
            .unwrap();
        let moved = client.delete_category(renamed.id).await.unwrap();
        let names: Vec<String> = client
            .categories()
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(
            (renamed.name.as_str(), moved, names),
            ("Groceries", 1, vec!["Other".to_owned(), "Start".to_owned()])
        );
    }

    #[tokio::test]
    async fn duplicate_is_a_server_error_with_its_message() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        client.create_category("Food").await.unwrap();
        let error = client.create_category("food").await.unwrap_err();
        assert_eq!(
            (
                matches!(error, ClientError::Server { status: 409, .. }),
                error.to_string()
            ),
            (true, "category \"food\" already exists".to_owned())
        );
    }

    #[tokio::test]
    async fn users_are_isolated() {
        let server = Server::start().await;
        let alice = server.sign_in("alice").await;
        let bob = server.sign_in("bob").await;
        alice.create_category("Food").await.unwrap();
        assert_eq!(bob.categories().await.unwrap().len(), 2);
    }
}

mod budgets {
    use super::*;
    use txn_core::api::BudgetChange;

    fn change(cents: Option<i64>) -> BudgetChange {
        BudgetChange {
            from_month: date(1),
            amount: cents.map(Money::from_cents),
        }
    }

    #[tokio::test]
    async fn set_shows_in_the_snapshot_then_remove() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let food = client.create_category("Food").await.unwrap();
        let saved = client
            .set_budget(food.id, &change(Some(60_000)))
            .await
            .unwrap()
            .unwrap();
        let listed = client.snapshot().await.unwrap().budgets;
        let removed = client.set_budget(food.id, &change(None)).await.unwrap();
        assert_eq!(
            (listed, removed, saved.amount),
            (vec![saved.clone()], None, Money::from_cents(60_000))
        );
    }

    #[tokio::test]
    async fn removing_a_missing_entry_is_404() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let food = client.create_category("Food").await.unwrap();
        let error = client.set_budget(food.id, &change(None)).await.unwrap_err();
        assert!(
            matches!(error, ClientError::Server { status: 404, .. }),
            "{error:?}"
        );
    }
}

mod category_groups {
    use super::*;
    use txn_core::api::{BudgetChange, CategoryGroupChange};

    #[tokio::test]
    async fn group_rename_budget_and_delete() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let food = client.create_category("Food").await.unwrap();
        let group = client
            .set_category_group(
                food.id,
                &CategoryGroupChange {
                    group: Some("Eating".into()),
                },
            )
            .await
            .unwrap()
            .unwrap();
        let renamed = client
            .rename_category_group(group.id, "Meals")
            .await
            .unwrap();
        let budget = client
            .set_group_budget(
                group.id,
                &BudgetChange {
                    from_month: date(1),
                    amount: Some(Money::from_cents(500)),
                },
            )
            .await
            .unwrap();
        let listed = client.snapshot().await.unwrap();
        let deleted = client.delete_category_group(group.id).await.unwrap();
        assert_eq!(
            (
                renamed.name,
                budget.is_some(),
                listed.category_groups.len(),
                listed.group_budgets.len(),
                deleted.categories
            ),
            ("Meals".into(), true, 1, 1, vec![food.id])
        );
    }

    #[tokio::test]
    async fn another_users_group_is_404() {
        let server = Server::start().await;
        let alice = server.sign_in("alice").await;
        let bob = server.sign_in("bob").await;
        let food = alice.create_category("Food").await.unwrap();
        let group = alice
            .set_category_group(
                food.id,
                &CategoryGroupChange {
                    group: Some("Eating".into()),
                },
            )
            .await
            .unwrap()
            .unwrap();
        let error = bob.delete_category_group(group.id).await.unwrap_err();
        assert!(
            matches!(error, ClientError::Server { status: 404, .. }),
            "{error:?}"
        );
    }
}

mod import_profiles {
    use super::*;
    use txn_core::import::{ColumnMap, CsvOptions, Field};
    use txn_core::import_profiles::ImportProfileDraft;

    fn draft(name: &str) -> ImportProfileDraft {
        let mut columns = ColumnMap::default();
        columns.set(Field::Date, Some(0));
        columns.set(Field::Description, Some(1));
        columns.set(Field::Amount, Some(2));
        ImportProfileDraft::new(name, CsvOptions::default(), columns, "Checking")
    }

    #[tokio::test]
    async fn save_list_replace_and_delete() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let saved = client.save_import_profile(&draft("Chase")).await.unwrap();
        let replaced = client.save_import_profile(&draft("chase")).await.unwrap();
        let listed = client.import_profiles().await.unwrap();
        let deleted = client
            .delete_import_profile(saved.profile.id)
            .await
            .unwrap();
        assert_eq!(
            (
                saved.replaced,
                replaced.replaced,
                listed.len(),
                deleted.name
            ),
            (false, true, 1, "chase".to_owned())
        );
        assert_eq!(client.snapshot().await.unwrap().import_profiles.len(), 0);
    }

    #[tokio::test]
    async fn a_blank_name_is_422() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let error = client.save_import_profile(&draft(" ")).await.unwrap_err();
        assert!(
            matches!(error, ClientError::Server { status: 422, .. }),
            "{error:?}"
        );
    }
}

mod accounts {
    use super::*;

    #[tokio::test]
    async fn set_and_remove_a_low_balance_limit() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let txn = client
            .create_transaction(&txn_draft("Shop", "Food"))
            .await
            .unwrap();
        let change = |cents: Option<i64>| LowBalanceChange {
            limit: cents.map(Money::from_cents),
        };
        let saved = client
            .set_low_balance_limit(txn.from.id, &change(Some(5_000)))
            .await
            .unwrap();
        let listed = client.snapshot().await.unwrap().low_balance_limits;
        let removed = client
            .set_low_balance_limit(txn.from.id, &change(None))
            .await
            .unwrap();
        assert_eq!(
            (saved.into_iter().collect::<Vec<_>>(), removed),
            (listed, None)
        );
    }

    #[tokio::test]
    async fn update_track_merge_and_rename() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        client
            .create_transaction(&txn_draft("Shop", "Food"))
            .await
            .unwrap();
        client
            .create_transaction(&TransactionDraft {
                to_account: "Grocer 2".to_owned(),
                ..txn_draft("Shop", "Food")
            })
            .await
            .unwrap();
        let accounts = client.accounts().await.unwrap();
        let id = |name: &str| accounts.iter().find(|a| a.name == name).unwrap().id;
        let updated = client
            .update_account(
                id("Checking"),
                &AccountUpdate {
                    name: Some("Main".to_owned()),
                    tracked: None,
                },
            )
            .await
            .unwrap();
        let merged = client
            .merge_accounts(id("Grocer 2"), id("Grocer"))
            .await
            .unwrap();
        let renamed = client
            .rename_accounts(&[id("Grocer")], "Supermarket")
            .await
            .unwrap();
        let mut names: Vec<String> = client
            .accounts()
            .await
            .unwrap()
            .into_iter()
            .map(|a| a.name)
            .collect();
        names.sort();
        assert_eq!(
            (
                updated.name.as_str(),
                merged.moved,
                renamed.account.name.as_str(),
                names
            ),
            (
                "Main",
                1,
                "Supermarket",
                vec!["Main".to_owned(), "Supermarket".to_owned()]
            )
        );
    }

    #[tokio::test]
    async fn untracking_then_tracking_all_changes_each_account() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        client
            .create_transaction(&txn_draft("Shop", "Food"))
            .await
            .unwrap();
        let ids: Vec<_> = client
            .accounts()
            .await
            .unwrap()
            .iter()
            .map(|a| a.id)
            .collect();
        client.set_accounts_tracked(&ids, false).await.unwrap();
        assert_eq!(client.set_accounts_tracked(&ids, true).await.unwrap(), 2);
    }
}

mod reconcile {
    use txn_core::api::ReconcileRequest;

    use super::*;

    #[tokio::test]
    async fn clears_and_saves() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let txn = client
            .create_transaction(&txn_draft("Shop", "Food"))
            .await
            .unwrap();
        let (saved, cleared) = client
            .reconcile(
                txn.from.id,
                &ReconcileRequest {
                    statement_date: date(30),
                    balance: Money::from_cents(-2_500),
                    transactions: vec![txn.id],
                },
            )
            .await
            .unwrap();
        assert_eq!(
            (saved.account, saved.balance, cleared),
            (txn.from.id, Money::from_cents(-2_500), 1)
        );
    }

    #[tokio::test]
    async fn a_mismatch_is_a_server_error() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let txn = client
            .create_transaction(&txn_draft("Shop", "Food"))
            .await
            .unwrap();
        let err = client
            .reconcile(
                txn.from.id,
                &ReconcileRequest {
                    statement_date: date(30),
                    balance: Money::ZERO,
                    transactions: vec![txn.id],
                },
            )
            .await
            .unwrap_err();
        assert!(
            matches!(err, ClientError::Server { status: 422, .. }),
            "{err:?}"
        );
    }
}

mod transactions {
    use super::*;

    #[tokio::test]
    async fn create_update_list_and_delete() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let txn = client
            .create_transaction(&txn_draft("Shop", "Food"))
            .await
            .unwrap();
        let updated = client
            .update_transaction(txn.id, &txn_draft("Market", "Food"))
            .await
            .unwrap();
        let listed = client.transactions().await.unwrap();
        client.delete_transaction(txn.id).await.unwrap();
        assert_eq!(
            (
                updated.memo.as_str(),
                listed.len(),
                client.transactions().await.unwrap().len()
            ),
            ("Market", 1, 0)
        );
    }

    #[tokio::test]
    async fn import_bulk_and_matching() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        for _ in 0..2 {
            client
                .create_transaction(&txn_draft("Shop", "Food"))
                .await
                .unwrap();
        }
        let imported = client
            .import_transactions(&ImportBatch {
                transactions: vec![txn_draft("Imported", "Food")],
                untracked_accounts: Vec::new(),
                cleared_account: None,
                file_name: None,
                replaces: Vec::new(),
            })
            .await
            .unwrap();
        let ids: Vec<_> = client
            .transactions()
            .await
            .unwrap()
            .iter()
            .filter(|t| t.memo == "Shop")
            .map(|t| t.id)
            .collect();
        let changed = client
            .bulk_edit(&BulkEdit {
                ids: ids.clone(),
                memo: Some("Store".to_owned()),
                ..BulkEdit::default()
            })
            .await
            .unwrap();
        let (saved, matching) = client
            .update_transaction_with_matching(
                ids[0],
                &txn_draft("Corner Store", "Food"),
                &BulkEdit {
                    ids: vec![ids[1]],
                    memo: Some("Corner Store".to_owned()),
                    ..BulkEdit::default()
                },
                txn_core::bulk::BulkScope::All,
            )
            .await
            .unwrap();
        assert_eq!(
            (imported, changed, saved.memo.as_str(), matching),
            (1, 2, "Corner Store", 1)
        );
    }
}

mod repeats {
    use txn_core::schedule::{Interval, Schedule};
    use txn_core::{RepeatDraft, RepeatId};

    use super::*;

    /// Yearly from 2020 through 2022: three past transactions.
    fn yearly(memo: &str) -> RepeatDraft {
        RepeatDraft {
            transaction: TransactionDraft {
                date: NaiveDate::from_ymd_opt(2020, 1, 1).unwrap(),
                ..txn_draft(memo, "Housing")
            },
            rule: Schedule {
                every: 1,
                interval: Interval::Year,
                until: NaiveDate::from_ymd_opt(2022, 1, 1),
            },
        }
    }

    #[tokio::test]
    async fn create_update_and_delete() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let (repeat, created) = client.create_repeat(&yearly("Rent")).await.unwrap();
        let (updated, regenerated) = client
            .update_repeat(repeat.id, &yearly("Rent 2"))
            .await
            .unwrap();
        let removed = client.delete_repeat(repeat.id).await.unwrap();
        let snapshot = client.snapshot().await.unwrap();
        assert_eq!(
            (
                created,
                updated.memo.as_str(),
                regenerated,
                removed,
                snapshot.transactions.len(),
                snapshot.repeats.len()
            ),
            (3, "Rent 2", 0, 0, 3, 0)
        );
    }

    #[tokio::test]
    async fn another_users_repeat_is_not_found() {
        let server = Server::start().await;
        let alice = server.sign_in("alice").await;
        let bob = server.sign_in("bob").await;
        let (repeat, _) = alice.create_repeat(&yearly("Rent")).await.unwrap();
        let err = bob.delete_repeat(repeat.id).await.unwrap_err();
        assert!(
            matches!(err, ClientError::Server { status: 404, .. }),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn missing_repeat_is_not_found() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let err = client
            .update_repeat(RepeatId(999), &yearly("Rent"))
            .await
            .unwrap_err();
        assert!(
            matches!(err, ClientError::Server { status: 404, .. }),
            "{err:?}"
        );
    }
}

mod data {
    use super::*;

    #[tokio::test]
    async fn snapshot_and_reset_all() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        client
            .create_transaction(&txn_draft("Shop", "Food"))
            .await
            .unwrap();
        let before = client.snapshot().await.unwrap();
        let reset = client.reset_all(TEST_PASSWORD).await.unwrap();
        let after = client.snapshot().await.unwrap();
        assert_eq!(
            (
                before.transactions.len(),
                reset.transactions,
                after.transactions.len()
            ),
            (1, 1, 0)
        );
    }

    #[tokio::test]
    async fn reset_all_with_a_wrong_password_is_bad_login_not_signed_out() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let err = client.reset_all("not-my-password").await.unwrap_err();
        assert_eq!(
            (err, client.snapshot().await.is_ok()),
            (ClientError::BadLogin, true)
        );
    }

    #[tokio::test]
    async fn backup_and_restore_into_another_user() {
        let server = Server::start().await;
        let alice = server.sign_in("alice").await;
        let bob = server.sign_in("bob").await;
        alice
            .create_transaction(&txn_draft("Shop", "Food"))
            .await
            .unwrap();
        let backup = alice.backup().await.unwrap();
        let summary = bob.restore(TEST_PASSWORD, &backup).await.unwrap();
        let again = bob.backup().await.unwrap();
        assert_eq!(
            (
                summary.restored,
                txn_core::Backup {
                    created_at: backup.created_at,
                    ..again
                }
            ),
            (backup.counts(), backup)
        );
    }

    #[tokio::test]
    async fn restore_with_a_wrong_password_is_bad_login() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let backup = client.backup().await.unwrap();
        let err = client
            .restore("not-my-password", &backup)
            .await
            .unwrap_err();
        assert_eq!(err, ClientError::BadLogin);
    }

    #[tokio::test]
    async fn the_test_database_is_used() {
        let server = Server::start().await;
        assert!(server.db.name().starts_with("txn_test_"));
    }
}

mod undo {
    use txn_core::bulk::BulkScope;
    use txn_core::undo::{UndoId, UndoKind};

    use super::*;

    #[tokio::test]
    async fn lists_and_undoes_a_bulk_change() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let gas = client.create_category("Gas").await.unwrap();
        client.delete_category(gas.id).await.unwrap();
        let points = client.undo_points().await.unwrap();
        assert_eq!(points[0].kind, UndoKind::DeleteCategory);
        let summary = client.undo(points[0].id).await.unwrap();
        assert_eq!(summary.point.label, "Deleted category \"Gas\"");
        assert_eq!(client.undo_points().await.unwrap(), []);
        assert!(
            client
                .categories()
                .await
                .unwrap()
                .iter()
                .any(|c| c.name == "Gas")
        );
    }

    #[tokio::test]
    async fn missing_point_is_a_404() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        assert!(matches!(
            client.undo(UndoId(999)).await,
            Err(ClientError::Server { status: 404, .. })
        ));
    }

    #[tokio::test]
    async fn this_and_later_copies_the_amount() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let first = client
            .create_transaction(&txn_draft("Rent", "Housing"))
            .await
            .unwrap();
        let later = client
            .create_transaction(&TransactionDraft {
                date: date(30),
                ..txn_draft("Rent", "Housing")
            })
            .await
            .unwrap();
        let mut edited = txn_draft("Rent", "Housing");
        edited.amount = Money::from_cents(3_000);
        let (_, matching) = client
            .update_transaction_with_matching(
                first.id,
                &edited,
                &BulkEdit {
                    ids: vec![later.id],
                    amount: Some(Money::from_cents(3_000)),
                    ..BulkEdit::default()
                },
                BulkScope::ThisAndLater,
            )
            .await
            .unwrap();
        let amounts: Vec<i64> = client
            .transactions()
            .await
            .unwrap()
            .iter()
            .map(|t| t.amount.cents())
            .collect();
        assert_eq!((matching, amounts), (1, vec![3_000, 3_000]));
    }
}

mod two_factor {
    use super::*;
    use txn_core::messages::{TWO_FACTOR_NOT_SUPPORTED, WRONG_CODE};
    use txn_core::testing::{TwoFactorFixture, totp_code};

    async fn alice_with_2fa(server: &Server) -> TwoFactorFixture {
        let alice = server
            .db
            .store()
            .users()
            .await
            .unwrap()
            .into_iter()
            .find(|user| user.username == "alice")
            .unwrap();
        server.db.enable_two_factor(alice.id).await
    }

    async fn password_step(server: &Server, device: Option<&txn_client::DeviceToken>) -> SignIn {
        let options = SignInOptions {
            user_agent: "txn-tui/test",
            device,
        };
        Client::sign_in(&server.url, &credentials("alice", TEST_PASSWORD), options)
            .await
            .unwrap()
    }

    fn challenge(sign_in: SignIn) -> txn_client::Challenge {
        match sign_in {
            SignIn::TwoFactor(challenge) => challenge,
            SignIn::Signed(client) => panic!("signed in without a code: {client:?}"),
        }
    }

    fn now_code(fixture: &TwoFactorFixture) -> String {
        totp_code(&fixture.secret, chrono::Utc::now())
    }

    #[tokio::test]
    async fn without_two_factor_signs_in() {
        let server = Server::start().await;
        assert!(matches!(
            password_step(&server, None).await,
            SignIn::Signed(_)
        ));
    }

    #[tokio::test]
    async fn with_two_factor_asks_for_a_code() {
        let server = Server::start().await;
        alice_with_2fa(&server).await;
        assert!(matches!(
            password_step(&server, None).await,
            SignIn::TwoFactor(_)
        ));
    }

    #[tokio::test]
    async fn into_client_refuses_a_challenge() {
        let server = Server::start().await;
        alice_with_2fa(&server).await;
        let error = password_step(&server, None)
            .await
            .into_client()
            .unwrap_err();
        assert_eq!(
            (error.clone(), error.to_string()),
            (
                ClientError::TwoFactorRequired,
                TWO_FACTOR_NOT_SUPPORTED.to_owned()
            )
        );
    }

    #[tokio::test]
    async fn the_right_code_signs_in() {
        let server = Server::start().await;
        let fixture = alice_with_2fa(&server).await;
        let challenge = challenge(password_step(&server, None).await);
        let verified = challenge.verify(&now_code(&fixture), false).await.unwrap();
        assert_eq!(
            (
                verified.client.versions().await.is_ok(),
                verified.device.is_none()
            ),
            (true, true)
        );
    }

    #[tokio::test]
    async fn a_wrong_code_can_be_retried() {
        let server = Server::start().await;
        let fixture = alice_with_2fa(&server).await;
        let challenge = challenge(password_step(&server, None).await);
        let error = challenge.verify("000000", false).await.unwrap_err();
        assert_eq!(
            (
                error.to_string(),
                challenge.verify(&now_code(&fixture), false).await.is_ok()
            ),
            (WRONG_CODE.to_owned(), true)
        );
    }

    #[tokio::test]
    async fn a_used_up_challenge_signs_in_again() {
        let server = Server::start().await;
        alice_with_2fa(&server).await;
        let challenge = challenge(password_step(&server, None).await);
        // Each wrong code also counts toward the username limit (5), so the
        // fifth answer is refused as used up or as locked.
        for _ in 0..4 {
            let _ = challenge.verify("000000", false).await;
        }
        let _ = challenge.verify("000000", false).await;
        let error = challenge.verify("000000", false).await.unwrap_err();
        assert!(
            matches!(
                error,
                ClientError::SignInAgain | ClientError::Server { status: 429, .. }
            ),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn a_recovery_code_says_how_many_are_left() {
        let server = Server::start().await;
        let fixture = alice_with_2fa(&server).await;
        let challenge = challenge(password_step(&server, None).await);
        let verified = challenge
            .verify(&fixture.recovery_codes[0], false)
            .await
            .unwrap();
        assert_eq!(verified.recovery_codes_left, Some(9));
    }

    #[tokio::test]
    async fn a_remembered_device_skips_the_code() {
        let server = Server::start().await;
        let fixture = alice_with_2fa(&server).await;
        let challenge = challenge(password_step(&server, None).await);
        let device = challenge
            .verify(&now_code(&fixture), true)
            .await
            .unwrap()
            .device
            .unwrap();
        assert!(matches!(
            password_step(&server, Some(&device)).await,
            SignIn::Signed(_)
        ));
    }

    #[tokio::test]
    async fn the_device_is_labelled_from_the_user_agent() {
        let server = Server::start().await;
        let fixture = alice_with_2fa(&server).await;
        let challenge = challenge(password_step(&server, None).await);
        let verified = challenge.verify(&now_code(&fixture), true).await.unwrap();
        let status = verified.client.two_factor().await.unwrap();
        assert_eq!(
            (status.devices[0].label.as_str(), status.devices[0].current),
            ("Terminal (txn-tui)", true)
        );
    }

    #[tokio::test]
    async fn setup_enable_and_disable() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let setup = client.start_two_factor_setup(TEST_PASSWORD).await.unwrap();
        let codes = client
            .enable_two_factor(&totp_code(&setup.secret, chrono::Utc::now()))
            .await
            .unwrap();
        let on = client.two_factor().await.unwrap().enabled;
        client.disable_two_factor(TEST_PASSWORD).await.unwrap();
        let off = client.two_factor().await.unwrap().enabled;
        assert_eq!((codes.len(), on, off), (10, true, false));
    }

    #[tokio::test]
    async fn setup_with_a_wrong_password_is_bad_login() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let error = client.start_two_factor_setup("wrong-pw").await.unwrap_err();
        assert_eq!(error, ClientError::BadLogin);
    }

    #[tokio::test]
    async fn new_recovery_codes() {
        let server = Server::start().await;
        let fixture = alice_with_2fa(&server).await;
        let challenge = challenge(password_step(&server, None).await);
        let client = challenge
            .verify(&now_code(&fixture), false)
            .await
            .unwrap()
            .client;
        let codes = client.new_recovery_codes(TEST_PASSWORD).await.unwrap();
        assert_eq!(codes.len(), 10);
    }

    #[tokio::test]
    async fn forget_devices() {
        let server = Server::start().await;
        let fixture = alice_with_2fa(&server).await;
        let challenge = challenge(password_step(&server, None).await);
        let verified = challenge.verify(&now_code(&fixture), true).await.unwrap();
        let client = verified.client;
        let id = client.two_factor().await.unwrap().devices[0].id;
        client.forget_device(id).await.unwrap();
        client.forget_all_devices().await.unwrap();
        let missing = client.forget_device(id).await.unwrap_err();
        assert!(
            matches!(missing, ClientError::Server { status: 404, .. }),
            "{missing:?}"
        );
    }
}

mod signed_in_devices {
    use super::*;

    #[tokio::test]
    async fn lists_this_device_first_with_its_label() {
        let server = Server::start().await;
        let _other = server.sign_in("alice").await;
        let client = Client::sign_in(
            &server.url,
            &credentials("alice", TEST_PASSWORD),
            SignInOptions {
                user_agent: "txn-desktop/test",
                ..SignInOptions::default()
            },
        )
        .await
        .and_then(SignIn::into_client)
        .unwrap();
        let devices = client.signed_in_devices().await.unwrap();
        let rows: Vec<_> = devices
            .iter()
            .map(|d| (d.label.as_str(), d.current))
            .collect();
        assert_eq!(
            rows,
            [
                ("Desktop (txn-desktop)", true),
                (txn_client::DEFAULT_USER_AGENT, false)
            ]
        );
    }

    #[tokio::test]
    async fn signing_out_the_others_ends_their_sessions() {
        let server = Server::start().await;
        let other = server.sign_in("alice").await;
        let client = server.sign_in("alice").await;
        let ended = client.sign_out_other_devices().await.unwrap();
        let lost = other.signed_in_devices().await.unwrap_err();
        assert_eq!(
            (ended, matches!(lost, ClientError::Unauthorized)),
            (1, true)
        );
    }
}

mod automatic_backups {
    use txn_core::auto_backup::AutoBackupId;

    use super::*;

    #[tokio::test]
    async fn lists_downloads_and_restores_one() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        client.create_category("Gas").await.unwrap();
        server
            .db
            .store()
            .take_automatic_backups(chrono::Utc::now())
            .await
            .unwrap();
        let listed = client.automatic_backups().await.unwrap();
        let backup = client.automatic_backup(listed[0].id).await.unwrap();
        client.reset_all(TEST_PASSWORD).await.unwrap();
        let summary = client.restore(TEST_PASSWORD, &backup).await.unwrap();
        assert_eq!(
            (listed.len(), summary.restored, listed[0].counts),
            (1, backup.counts(), backup.counts())
        );
    }

    #[tokio::test]
    async fn a_missing_one_is_a_404() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        assert!(matches!(
            client.automatic_backup(AutoBackupId(999)).await,
            Err(ClientError::Server { status: 404, .. })
        ));
    }
}

mod repeat_suggestions {
    use chrono::{Datelike, Months};
    use txn_core::SuggestionKey;

    use super::*;

    #[tokio::test]
    async fn accept_and_dismiss() {
        let server = Server::start().await;
        let client = server.sign_in("alice").await;
        let today = chrono::Local::now().date_naive();
        let first = NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap();
        for back in 0..3 {
            client
                .create_transaction(&TransactionDraft {
                    date: first - Months::new(back),
                    ..txn_draft("Gym", "Health")
                })
                .await
                .unwrap();
        }
        let suggestion = client
            .snapshot()
            .await
            .unwrap()
            .repeat_suggestions(today)
            .remove(0);
        let (repeat, attached, _) = client
            .accept_suggestion(&suggestion.accept())
            .await
            .unwrap();
        let key = client
            .dismiss_suggestion(&SuggestionKey::new("Coffee", Money::from_cents(450)))
            .await
            .unwrap();
        let snapshot = client.snapshot().await.unwrap();
        assert_eq!(
            (
                repeat.memo.as_str(),
                attached,
                snapshot.dismissed_suggestions
            ),
            ("Gym", 3, vec![key])
        );
    }
}
