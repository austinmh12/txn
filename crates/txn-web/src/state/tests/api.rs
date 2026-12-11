use serde_json::json;
use txn_core::api::AccountUpdate;
use txn_core::{AccountId, BillDraft, BillId, CategoryId, Money, TransactionDraft, TransactionId};

use super::*;
use crate::state::tests::fixtures::{body_json, date};

fn txn_draft() -> TransactionDraft {
    TransactionDraft {
        date: date(2026, 11, 24),
        memo: "Nat Grid".into(),
        amount: Money::from_cents(20_082),
        category: "Utilities".into(),
        from_account: "Empower Checking".into(),
        to_account: "Nat Grid".into(),
    }
}

fn bill_draft() -> BillDraft {
    BillDraft {
        memo: "Spotify".into(),
        amount: Money::from_cents(2199),
        category: "Subscription".into(),
        from_account: Some("Empower Checking".into()),
        to_account: None,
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
    fn get_has_no_body() {
        assert_eq!(ApiRequest::snapshot().body, None);
    }
}

mod data {
    use super::*;

    #[test]
    fn delete_all_data_deletes_data_path() {
        assert_eq!(
            route(&ApiRequest::delete_all_data()),
            (Method::Delete, "/api/data")
        );
    }

    #[test]
    fn delete_all_data_has_no_body() {
        assert_eq!(ApiRequest::delete_all_data().body, None);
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
}

mod accounts {
    use super::*;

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

mod bills {
    use super::*;

    #[test]
    fn create_posts_draft() {
        let request = ApiRequest::create_bill(&bill_draft()).unwrap();
        assert_eq!(
            (route(&request), body_json(request.body.as_deref())),
            (
                (Method::Post, "/api/bills"),
                json!({
                    "memo": "Spotify",
                    "amount": 2199,
                    "category": "Subscription",
                    "from_account": "Empower Checking",
                    "to_account": null,
                })
            )
        );
    }

    #[test]
    fn update_puts_to_bill_path() {
        let request = ApiRequest::update_bill(BillId(9), &bill_draft()).unwrap();
        assert_eq!(route(&request), (Method::Put, "/api/bills/9"));
    }

    #[test]
    fn delete_targets_bill_path() {
        assert_eq!(
            route(&ApiRequest::delete_bill(BillId(9))),
            (Method::Delete, "/api/bills/9")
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
        let error = ApiError::from_response(409, r#"{"error":"bill \"Spotify\" already exists"}"#);
        assert_eq!(error.to_string(), "bill \"Spotify\" already exists");
    }

    #[test]
    fn keeps_status() {
        let error = ApiError::from_response(404, r#"{"error":"bill 9 not found"}"#);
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
    use txn_core::accounts::TrackAll;
    use txn_core::bulk::BulkEdit;
    use txn_core::{AccountId, TransactionId};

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

    #[test]
    fn create_transactions_posts_a_batch() {
        let request = ApiRequest::create_transactions(&[]).unwrap();
        assert_eq!(
            (
                request.method,
                request.path.as_str(),
                request.body.as_deref()
            ),
            (Method::Post, "/api/transactions/batch", Some("[]"))
        );
    }
}

mod session {
    use super::*;
    use txn_core::Credentials;

    fn credentials() -> Credentials {
        Credentials {
            host: "localhost".into(),
            username: "postgres".into(),
            password: "secret".into(),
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
            json!({ "host": "localhost", "username": "postgres", "password": "secret" })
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
