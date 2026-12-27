use serde_json::{Value, json};

use super::*;
use crate::model::fixtures::date;
use crate::money::Money;

/// The JSON of a request body, or `Value::Null` for none.
fn body_json(body: Option<&str>) -> Value {
    body.map_or(Value::Null, |text| serde_json::from_str(text).unwrap())
}

fn txn_draft() -> TransactionDraft {
    TransactionDraft {
        date: date(2026, 11, 24),
        memo: "Nat Grid".into(),
        amount: Money::from_cents(20_082),
        category: "Utilities".into(),
        from_account: "Empower Checking".into(),
        to_account: "Nat Grid".into(),
        from_cleared: false,
        to_cleared: true,
    }
}

fn route(request: &ApiRequest) -> (Method, &str) {
    (request.method, request.path.as_str())
}

mod reads {
    use super::*;

    #[test]
    fn snapshot_gets_snapshot() {
        assert_eq!(
            route(&ApiRequest::snapshot()),
            (Method::Get, "/api/snapshot")
        );
    }

    #[test]
    fn versions_gets_version() {
        assert_eq!(
            route(&ApiRequest::versions()),
            (Method::Get, "/api/version")
        );
    }

    #[test]
    fn versions_has_no_body() {
        assert_eq!(ApiRequest::versions().body, None);
    }

    #[test]
    fn categories_gets_categories() {
        assert_eq!(
            route(&ApiRequest::categories()),
            (Method::Get, "/api/categories")
        );
    }

    #[test]
    fn accounts_gets_accounts() {
        assert_eq!(
            route(&ApiRequest::accounts()),
            (Method::Get, "/api/accounts")
        );
    }

    #[test]
    fn transactions_gets_transactions() {
        assert_eq!(
            route(&ApiRequest::transactions()),
            (Method::Get, "/api/transactions")
        );
    }

    #[test]
    fn get_has_no_body() {
        assert_eq!(ApiRequest::snapshot().body, None);
    }
}

mod data {
    use super::*;

    use crate::backup::Backup;
    use crate::settings::UserSettings;

    fn backup() -> Backup {
        let created = chrono::DateTime::parse_from_rfc3339("2026-12-14T19:40:00Z")
            .unwrap()
            .to_utc();
        Backup::new(created, UserSettings::default())
    }

    #[test]
    fn delete_all_data_posts_the_password_to_data_reset() {
        let request = ApiRequest::delete_all_data("hunter2").unwrap();
        assert_eq!(
            (route(&request), body_json(request.body.as_deref())),
            (
                (Method::Post, "/api/data/reset"),
                json!({ "password": "hunter2" })
            )
        );
    }

    #[test]
    fn delete_all_data_body_reads_as_reset_request() {
        let request = ApiRequest::delete_all_data("hunter2").unwrap();
        let body: crate::api::ResetRequest =
            serde_json::from_str(request.body.as_deref().unwrap()).unwrap();
        assert_eq!(body.password, "hunter2");
    }

    #[test]
    fn backup_gets_backup() {
        assert_eq!(route(&ApiRequest::backup()), (Method::Get, "/api/backup"));
    }

    #[test]
    fn restore_posts_to_restore() {
        let request = ApiRequest::restore("hunter2", &backup()).unwrap();
        assert_eq!(route(&request), (Method::Post, "/api/restore"));
    }

    #[test]
    fn restore_body_reads_as_restore_request() {
        let request = ApiRequest::restore("hunter2", &backup()).unwrap();
        let body: crate::api::RestoreRequest =
            serde_json::from_str(request.body.as_deref().unwrap()).unwrap();
        assert_eq!((body.password.as_str(), body.backup), ("hunter2", backup()));
    }
}

mod categories {
    use super::*;

    #[test]
    fn create_posts_name() {
        let request = ApiRequest::create_category("Groceries").unwrap();
        assert_eq!(
            (route(&request), body_json(request.body.as_deref())),
            (
                (Method::Post, "/api/categories"),
                json!({ "name": "Groceries" })
            )
        );
    }

    #[test]
    fn rename_puts_name_to_category_path() {
        let request = ApiRequest::rename_category(CategoryId(4), "Food").unwrap();
        assert_eq!(
            (route(&request), body_json(request.body.as_deref())),
            (
                (Method::Put, "/api/categories/4"),
                json!({ "name": "Food" })
            )
        );
    }

    #[test]
    fn delete_targets_category_path() {
        assert_eq!(
            route(&ApiRequest::delete_category(CategoryId(4))),
            (Method::Delete, "/api/categories/4")
        );
    }

    #[test]
    fn set_budget_puts_month_and_cents() {
        let request = ApiRequest::set_budget(
            CategoryId(4),
            &BudgetChange {
                from_month: date(2026, 6, 1),
                amount: Some(Money::from_cents(60_000)),
            },
        )
        .unwrap();
        assert_eq!(
            (route(&request), body_json(request.body.as_deref())),
            (
                (Method::Put, "/api/categories/4/budget"),
                json!({ "from_month": "2026-06-01", "amount": 60_000 })
            )
        );
    }

    #[test]
    fn set_budget_sends_null_to_remove() {
        let request = ApiRequest::set_budget(
            CategoryId(4),
            &BudgetChange {
                from_month: date(2026, 6, 1),
                amount: None,
            },
        )
        .unwrap();
        assert_eq!(
            body_json(request.body.as_deref()),
            json!({ "from_month": "2026-06-01", "amount": null })
        );
    }
}

mod groups {
    use super::*;
    use crate::api::CategoryGroupChange;
    use crate::model::CategoryGroupId;

    #[test]
    fn set_category_group_puts_the_name() {
        let request = ApiRequest::set_category_group(
            CategoryId(4),
            &CategoryGroupChange {
                group: Some("Food".into()),
            },
        )
        .unwrap();
        assert_eq!(
            (route(&request), body_json(request.body.as_deref())),
            (
                (Method::Put, "/api/categories/4/group"),
                json!({ "group": "Food" })
            )
        );
    }

    #[test]
    fn rename_category_group_puts_the_name() {
        let request = ApiRequest::rename_category_group(CategoryGroupId(2), "Eating").unwrap();
        assert_eq!(
            (route(&request), body_json(request.body.as_deref())),
            (
                (Method::Put, "/api/category-groups/2"),
                json!({ "name": "Eating" })
            )
        );
    }

    #[test]
    fn delete_category_group_targets_its_path() {
        assert_eq!(
            route(&ApiRequest::delete_category_group(CategoryGroupId(2))),
            (Method::Delete, "/api/category-groups/2")
        );
    }

    #[test]
    fn set_group_budget_targets_the_group() {
        let request = ApiRequest::set_group_budget(
            CategoryGroupId(2),
            &BudgetChange {
                from_month: date(2026, 6, 1),
                amount: Some(Money::from_cents(500)),
            },
        )
        .unwrap();
        assert_eq!(
            route(&request),
            (Method::Put, "/api/category-groups/2/budget")
        );
    }
}

mod accounts {
    use super::*;

    #[test]
    fn set_low_balance_limit_puts_cents() {
        let request = ApiRequest::set_low_balance_limit(
            AccountId(3),
            &LowBalanceChange {
                limit: Some(Money::from_cents(10_000)),
            },
        )
        .unwrap();
        assert_eq!(
            (route(&request), body_json(request.body.as_deref())),
            (
                (Method::Put, "/api/accounts/3/low-balance"),
                json!({ "limit": 10_000 })
            )
        );
    }

    #[test]
    fn set_low_balance_limit_sends_null_to_remove() {
        let request =
            ApiRequest::set_low_balance_limit(AccountId(3), &LowBalanceChange { limit: None })
                .unwrap();
        assert_eq!(body_json(request.body.as_deref()), json!({ "limit": null }));
    }

    #[test]
    fn update_patches_account_path_with_only_tracked() {
        let update = AccountUpdate {
            tracked: Some(false),
            ..AccountUpdate::default()
        };
        let request = ApiRequest::update_account(AccountId(3), &update).unwrap();
        assert_eq!(
            (route(&request), body_json(request.body.as_deref())),
            (
                (Method::Patch, "/api/accounts/3"),
                json!({ "tracked": false })
            )
        );
    }

    #[test]
    fn update_sends_only_name_when_renaming() {
        let update = AccountUpdate {
            name: Some("Grid".into()),
            ..AccountUpdate::default()
        };
        let request = ApiRequest::update_account(AccountId(3), &update).unwrap();
        assert_eq!(
            body_json(request.body.as_deref()),
            json!({ "name": "Grid" })
        );
    }
}

mod transactions {
    use super::*;

    #[test]
    fn create_posts_draft() {
        let request = ApiRequest::create_transaction(&txn_draft()).unwrap();
        assert_eq!(
            (route(&request), body_json(request.body.as_deref())),
            (
                (Method::Post, "/api/transactions"),
                json!({
                    "date": "2026-11-24",
                    "memo": "Nat Grid",
                    "amount": 20082,
                    "category": "Utilities",
                    "from_account": "Empower Checking",
                    "to_account": "Nat Grid",
                    "from_cleared": false,
                    "to_cleared": true,
                })
            )
        );
    }

    #[test]
    fn update_puts_to_transaction_path() {
        let request = ApiRequest::update_transaction(TransactionId(12), &txn_draft()).unwrap();
        assert_eq!(route(&request), (Method::Put, "/api/transactions/12"));
    }

    #[test]
    fn delete_targets_transaction_path() {
        assert_eq!(
            route(&ApiRequest::delete_transaction(TransactionId(12))),
            (Method::Delete, "/api/transactions/12")
        );
    }
}

mod from_response {
    use super::*;

    #[test]
    fn uses_error_field_of_json_body() {
        let error = ApiError::from_response(409, r#"{"error":"account \"Ally\" already exists"}"#);
        assert_eq!(error.to_string(), "account \"Ally\" already exists");
    }

    #[test]
    fn keeps_status() {
        let error = ApiError::from_response(404, r#"{"error":"transaction 9 not found"}"#);
        assert!(matches!(error, ApiError::Server { status: 404, .. }));
    }

    #[test]
    fn falls_back_to_plain_text_body() {
        let error = ApiError::from_response(502, "Bad Gateway");
        assert_eq!(error.to_string(), "Bad Gateway");
    }

    #[test]
    fn describes_status_when_body_empty() {
        let error = ApiError::from_response(500, "  ");
        assert_eq!(error.to_string(), "request failed with status 500");
    }
}

mod new_routes {
    use super::*;

    #[test]
    fn track_accounts_patches_the_collection() {
        let request = ApiRequest::track_accounts(&TrackAll {
            ids: vec![AccountId(2)],
            tracked: false,
        })
        .unwrap();
        assert_eq!(
            (
                request.method,
                request.path.as_str(),
                request.body.as_deref()
            ),
            (
                Method::Patch,
                "/api/accounts",
                Some(r#"{"ids":[2],"tracked":false}"#)
            )
        );
    }

    #[test]
    fn merge_posts_the_remaining_account() {
        let request = ApiRequest::merge_account(AccountId(2), AccountId(1)).unwrap();
        assert_eq!(
            (
                request.method,
                request.path.as_str(),
                request.body.as_deref()
            ),
            (Method::Post, "/api/accounts/2/merge", Some(r#"{"into":1}"#))
        );
    }

    #[test]
    fn bulk_edit_puts_the_edit() {
        let request = ApiRequest::bulk_edit(&BulkEdit {
            ids: vec![TransactionId(3)],
            memo: Some("Amazon".into()),
            ..BulkEdit::default()
        })
        .unwrap();
        assert_eq!(
            (request.method, request.path.as_str()),
            (Method::Put, "/api/transactions/bulk")
        );
    }
}

mod reconcile {
    use super::*;
    use crate::api::ReconcileRequest;

    fn body() -> ReconcileRequest {
        ReconcileRequest {
            statement_date: date(2026, 11, 30),
            balance: Money::from_cents(-123_456),
            transactions: vec![TransactionId(4), TransactionId(7)],
        }
    }

    #[test]
    fn posts_to_the_account_path() {
        let request = ApiRequest::reconcile(AccountId(3), &body()).unwrap();
        assert_eq!(route(&request), (Method::Post, "/api/accounts/3/reconcile"));
    }

    #[test]
    fn sends_the_statement_and_transactions() {
        let request = ApiRequest::reconcile(AccountId(3), &body()).unwrap();
        assert_eq!(
            body_json(request.body.as_deref()),
            json!({
                "statement_date": "2026-11-30",
                "balance": -123_456,
                "transactions": [4, 7],
            })
        );
    }
}

mod repeats {
    use super::*;
    use crate::schedule::{Interval, Schedule};

    fn draft() -> RepeatDraft {
        RepeatDraft {
            transaction: txn_draft(),
            rule: Schedule {
                every: 1,
                interval: Interval::Month,
                until: None,
            },
        }
    }

    #[test]
    fn create_repeat_posts_the_draft() {
        let request = ApiRequest::create_repeat(&draft()).unwrap();
        assert_eq!(route(&request), (Method::Post, "/api/repeats"));
    }

    #[test]
    fn create_repeat_body_has_the_transaction_and_rule() {
        let request = ApiRequest::create_repeat(&draft()).unwrap();
        assert_eq!(
            body_json(request.body.as_deref())["rule"],
            json!({ "every": 1, "interval": "month", "until": null })
        );
    }

    #[test]
    fn accept_suggestion_posts_the_repeat_and_transactions() {
        let accept = crate::suggest::AcceptSuggestion {
            repeat: draft(),
            transactions: vec![
                crate::model::TransactionId(3),
                crate::model::TransactionId(7),
            ],
        };
        let request = ApiRequest::accept_suggestion(&accept).unwrap();
        assert_eq!(route(&request), (Method::Post, "/api/repeats/suggestions"));
        assert_eq!(
            body_json(request.body.as_deref())["transactions"],
            json!([3, 7])
        );
    }

    #[test]
    fn dismiss_suggestion_posts_the_key() {
        let key = crate::suggest::SuggestionKey::new("Rent", crate::money::Money::from_cents(500));
        let request = ApiRequest::dismiss_suggestion(&key).unwrap();
        assert_eq!(
            route(&request),
            (Method::Post, "/api/repeats/suggestions/dismissed")
        );
        assert_eq!(
            body_json(request.body.as_deref()),
            json!({ "memo": "rent", "amount": 500 })
        );
    }

    #[test]
    fn update_repeat_puts_to_its_id() {
        let request = ApiRequest::update_repeat(RepeatId(4), &draft()).unwrap();
        assert_eq!(route(&request), (Method::Put, "/api/repeats/4"));
    }

    #[test]
    fn delete_repeat_has_no_body() {
        let request = ApiRequest::delete_repeat(RepeatId(4));
        assert_eq!(
            (route(&request), request.body.as_deref()),
            ((Method::Delete, "/api/repeats/4"), None)
        );
    }
}

mod session {
    use super::*;

    fn credentials() -> Credentials {
        Credentials {
            username: "alice".into(),
            password: "secret123".into(),
        }
    }

    #[test]
    fn sign_in_posts_to_session() {
        let request = ApiRequest::sign_in(&credentials()).unwrap();
        assert_eq!(route(&request), (Method::Post, "/api/session"));
    }

    #[test]
    fn sign_in_sends_the_credentials() {
        let request = ApiRequest::sign_in(&credentials()).unwrap();
        assert_eq!(
            body_json(request.body.as_deref()),
            json!({ "username": "alice", "password": "secret123" })
        );
    }

    #[test]
    fn sign_out_deletes_the_session() {
        assert_eq!(
            route(&ApiRequest::sign_out()),
            (Method::Delete, "/api/session")
        );
    }
}

mod settings {
    use super::*;
    use crate::settings::{StartPage, Theme};

    #[test]
    fn settings_gets_settings() {
        assert_eq!(
            route(&ApiRequest::settings()),
            (Method::Get, "/api/settings")
        );
    }

    #[test]
    fn save_settings_puts_the_settings() {
        let request = ApiRequest::save_settings(&UserSettings {
            start_page: StartPage::Repeats,
            theme: Theme::Dark,
            ..UserSettings::default()
        })
        .unwrap();
        assert_eq!(
            (route(&request), body_json(request.body.as_deref())),
            (
                (Method::Put, "/api/settings"),
                json!({
                    "start_page": "repeats",
                    "pie_slices": 5,
                    "theme": "dark",
                    "colors": {},
                    "amount_words": ["PayPal"],
                    "folded": [],
                    "checklist_hidden": false,
                    "upcoming_days": null,
                    "track_new_accounts": true,
                })
            )
        );
    }

    #[test]
    fn change_password_puts_current_and_new() {
        let request = ApiRequest::change_password(&PasswordChange {
            current: "old-password".into(),
            new: "new-password".into(),
        })
        .unwrap();
        assert_eq!(
            (route(&request), body_json(request.body.as_deref())),
            (
                (Method::Put, "/api/password"),
                json!({ "current": "old-password", "new": "new-password" })
            )
        );
    }
}

mod is_unauthorized {
    use super::*;

    #[test]
    fn status_401_is_unauthorized() {
        assert!(ApiError::from_response(401, r#"{"error":"Not signed in."}"#).is_unauthorized());
    }

    #[test]
    fn other_statuses_are_not() {
        assert!(!ApiError::from_response(403, "").is_unauthorized());
    }

    #[test]
    fn network_errors_are_not() {
        assert!(!ApiError::Network("offline".into()).is_unauthorized());
    }
}

mod automatic_backups {
    use super::*;
    use crate::auto_backup::AutoBackupId;

    #[test]
    fn list_gets_backups_automatic() {
        assert_eq!(
            route(&ApiRequest::automatic_backups()),
            (Method::Get, "/api/backups/automatic")
        );
    }

    #[test]
    fn one_gets_it_by_id_without_a_body() {
        let request = ApiRequest::automatic_backup(AutoBackupId(4));
        assert_eq!(
            (route(&request), request.body.as_deref()),
            ((Method::Get, "/api/backups/automatic/4"), None)
        );
    }
}

mod undo {
    use super::*;
    use crate::undo::UndoId;

    #[test]
    fn undo_points_gets_undo() {
        assert_eq!(
            route(&ApiRequest::undo_points()),
            (Method::Get, "/api/undo")
        );
    }

    #[test]
    fn undo_posts_to_the_point_without_a_body() {
        let request = ApiRequest::undo(UndoId(7));
        assert_eq!(
            (route(&request), request.body.as_deref()),
            ((Method::Post, "/api/undo/7"), None)
        );
    }
}

mod matching {
    use super::*;
    use crate::bulk::BulkScope;

    #[test]
    fn update_with_matching_sends_the_scope() {
        let body = UpdateWithMatching {
            draft: txn_draft(),
            bulk: BulkEdit {
                ids: vec![TransactionId(3)],
                amount: Some(Money::from_cents(100)),
                ..BulkEdit::default()
            },
            scope: BulkScope::ThisAndLater,
        };
        let request =
            ApiRequest::update_transaction_with_matching(TransactionId(2), &body).unwrap();
        let json = body_json(request.body.as_deref());
        assert_eq!(
            (route(&request), &json["scope"], &json["bulk"]["amount"]),
            (
                (Method::Put, "/api/transactions/2/matching"),
                &json!("this_and_later"),
                &json!(100)
            )
        );
    }
}

mod two_factor {
    use super::*;
    use crate::api::{SignInRequest, TwoFactorVerify};
    use crate::model::DeviceId;
    use crate::signin::Credentials;

    fn credentials() -> Credentials {
        Credentials {
            username: "alice".into(),
            password: "hunter2hunter2".into(),
        }
    }

    #[test]
    fn sign_in_with_device_posts_session() {
        let request = ApiRequest::sign_in_with_device(&credentials(), Some("dev")).unwrap();
        assert_eq!(route(&request), (Method::Post, "/api/session"));
    }

    #[test]
    fn sign_in_with_device_sends_the_token() {
        let request = ApiRequest::sign_in_with_device(&credentials(), Some("dev")).unwrap();
        assert_eq!(
            body_json(request.body.as_deref()),
            json!({ "username": "alice", "password": "hunter2hunter2", "device": "dev" })
        );
    }

    #[test]
    fn sign_in_without_device_is_plain_credentials() {
        let request = ApiRequest::sign_in_with_device(&credentials(), None).unwrap();
        assert_eq!(
            request.body,
            ApiRequest::sign_in(&credentials()).unwrap().body
        );
    }

    #[test]
    fn sign_in_body_reads_as_sign_in_request() {
        let request = ApiRequest::sign_in_with_device(&credentials(), Some("dev")).unwrap();
        let body: SignInRequest = serde_json::from_str(&request.body.unwrap()).unwrap();
        assert_eq!(body.device.as_deref(), Some("dev"));
    }

    #[test]
    fn plain_credentials_read_as_sign_in_request_without_device() {
        let request = ApiRequest::sign_in(&credentials()).unwrap();
        let body: SignInRequest = serde_json::from_str(&request.body.unwrap()).unwrap();
        assert_eq!(body.device, None);
    }

    #[test]
    fn verify_posts_the_code() {
        let body = TwoFactorVerify {
            challenge: "ch".into(),
            code: "123456".into(),
            remember: true,
        };
        let request = ApiRequest::verify_two_factor(&body).unwrap();
        assert_eq!(
            (route(&request), body_json(request.body.as_deref())),
            (
                (Method::Post, "/api/session/two-factor"),
                json!({ "challenge": "ch", "code": "123456", "remember": true })
            )
        );
    }

    #[test]
    fn status_gets_two_factor() {
        assert_eq!(
            route(&ApiRequest::two_factor_status()),
            (Method::Get, "/api/two-factor")
        );
    }

    #[test]
    fn setup_posts_the_password() {
        let request = ApiRequest::start_two_factor_setup("pw").unwrap();
        assert_eq!(
            (route(&request), body_json(request.body.as_deref())),
            (
                (Method::Post, "/api/two-factor/setup"),
                json!({ "password": "pw" })
            )
        );
    }

    #[test]
    fn enable_posts_the_code() {
        let request = ApiRequest::enable_two_factor("123456").unwrap();
        assert_eq!(
            (route(&request), body_json(request.body.as_deref())),
            (
                (Method::Post, "/api/two-factor/enable"),
                json!({ "code": "123456" })
            )
        );
    }

    #[test]
    fn disable_posts_the_password() {
        let request = ApiRequest::disable_two_factor("pw").unwrap();
        assert_eq!(
            (route(&request), body_json(request.body.as_deref())),
            (
                (Method::Post, "/api/two-factor/disable"),
                json!({ "password": "pw" })
            )
        );
    }

    #[test]
    fn new_recovery_codes_posts_the_password() {
        let request = ApiRequest::new_recovery_codes("pw").unwrap();
        assert_eq!(
            (route(&request), body_json(request.body.as_deref())),
            (
                (Method::Post, "/api/two-factor/recovery-codes"),
                json!({ "password": "pw" })
            )
        );
    }

    #[test]
    fn forget_device_deletes_it() {
        assert_eq!(
            route(&ApiRequest::forget_device(DeviceId(7))),
            (Method::Delete, "/api/two-factor/devices/7")
        );
    }

    #[test]
    fn forget_all_devices_deletes_them() {
        assert_eq!(
            route(&ApiRequest::forget_all_devices()),
            (Method::Delete, "/api/two-factor/devices")
        );
    }
}

mod signed_in_devices {
    use super::*;

    #[test]
    fn listing_gets_the_sessions() {
        assert_eq!(
            route(&ApiRequest::signed_in_devices()),
            (Method::Get, "/api/sessions")
        );
    }

    #[test]
    fn signing_out_the_others_deletes_the_sessions() {
        assert_eq!(
            route(&ApiRequest::sign_out_other_devices()),
            (Method::Delete, "/api/sessions")
        );
    }
}

mod import_profiles {
    use super::*;
    use crate::import::{ColumnMap, CsvOptions, Field};
    use crate::import_profiles::ImportProfileDraft;
    use crate::model::ImportProfileId;

    #[test]
    fn list_gets_the_collection() {
        assert_eq!(
            route(&ApiRequest::import_profiles()),
            (Method::Get, "/api/import-profiles")
        );
    }

    #[test]
    fn save_puts_the_draft() {
        let mut columns = ColumnMap::default();
        columns.set(Field::Date, Some(0));
        let draft = ImportProfileDraft::new("Chase", CsvOptions::default(), columns, "Checking");
        let request = ApiRequest::save_import_profile(&draft).unwrap();
        assert_eq!(
            (route(&request), body_json(request.body.as_deref())),
            (
                (Method::Put, "/api/import-profiles"),
                json!({
                    "name": "Chase",
                    "options": { "has_header": true, "skip_rows": 0 },
                    "columns": {
                        "date": 0, "description": null, "amount": null,
                        "category": null, "from": null, "to": null
                    },
                    "default_account": "Checking"
                })
            )
        );
    }

    #[test]
    fn delete_names_the_id() {
        assert_eq!(
            route(&ApiRequest::delete_import_profile(ImportProfileId(7))),
            (Method::Delete, "/api/import-profiles/7")
        );
    }
}
