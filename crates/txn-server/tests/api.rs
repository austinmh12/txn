//! Integration tests for every `/api` route.
//!
//! `#[sqlx::test]` creates a throwaway database per test from `DATABASE_URL`
//! and applies txn-core's migrations; requests go straight to the router via
//! `tower::ServiceExt::oneshot`.

#![expect(clippy::unwrap_used, reason = "test helpers panic on setup failure")]

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use txn_core::Store;
use txn_server::router;

/// Sends a request with an optional JSON body and returns the status and the
/// decoded JSON response (`Value::Null` for an empty body).
async fn send(app: &Router, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let builder = Request::builder().method(method).uri(uri);
    let request = match body {
        Some(json) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json.to_string())),
        None => builder.body(Body::empty()),
    }
    .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, value)
}

async fn get(app: &Router, uri: &str) -> Value {
    let (status, body) = send(app, Method::GET, uri, None).await;
    assert_eq!(status, StatusCode::OK, "GET {uri} failed: {body}");
    body
}

fn app(pool: PgPool) -> Router {
    router(Store::new(pool))
}

async fn other_id(app: &Router) -> i64 {
    let categories = get(app, "/api/categories").await;
    categories[0]["id"].as_i64().unwrap()
}

async fn create_category(app: &Router, name: &str) -> i64 {
    let (status, body) = send(
        app,
        Method::POST,
        "/api/categories",
        Some(json!({ "name": name })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["id"].as_i64().unwrap()
}

fn txn_body(category_id: i64) -> Value {
    json!({
        "date": "2026-11-24",
        "memo": "Nat Grid",
        "amount": 20082,
        "category_id": category_id,
        "from_account": "Empower Checking",
        "to_account": "Nat Grid",
    })
}

async fn create_transaction(app: &Router, category_id: i64) -> Value {
    let (status, body) = send(
        app,
        Method::POST,
        "/api/transactions",
        Some(txn_body(category_id)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body
}

fn bill_body(category_id: i64) -> Value {
    json!({
        "memo": "Spotify",
        "amount": 2199,
        "category_id": category_id,
        "from_account": "Empower Checking",
        "to_account": null,
    })
}

async fn create_bill(app: &Router, category_id: i64) -> Value {
    let (status, body) = send(
        app,
        Method::POST,
        "/api/bills",
        Some(bill_body(category_id)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body
}

mod categories {
    use super::*;

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn list_starts_with_protected_other(pool: PgPool) {
        let app = app(pool);
        let body = get(&app, "/api/categories").await;
        assert_eq!(
            (&body[0]["name"], &body[0]["is_protected"]),
            (&json!("Other"), &json!(true))
        );
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn create_returns_created_category(pool: PgPool) {
        let app = app(pool);
        let (status, body) = send(
            &app,
            Method::POST,
            "/api/categories",
            Some(json!({ "name": "Groceries" })),
        )
        .await;
        assert_eq!(
            (status, &body["name"]),
            (StatusCode::CREATED, &json!("Groceries"))
        );
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn create_blank_name_is_unprocessable(pool: PgPool) {
        let app = app(pool);
        let (status, _) = send(
            &app,
            Method::POST,
            "/api/categories",
            Some(json!({ "name": "  " })),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn create_duplicate_is_conflict_with_error_message(pool: PgPool) {
        let app = app(pool);
        create_category(&app, "Groceries").await;
        let (status, body) = send(
            &app,
            Method::POST,
            "/api/categories",
            Some(json!({ "name": "groceries" })),
        )
        .await;
        assert_eq!(
            (status, body),
            (
                StatusCode::CONFLICT,
                json!({ "error": "category \"groceries\" already exists" })
            )
        );
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn rename_returns_renamed_category(pool: PgPool) {
        let app = app(pool);
        let id = create_category(&app, "Groceries").await;
        let (status, body) = send(
            &app,
            Method::PUT,
            &format!("/api/categories/{id}"),
            Some(json!({ "name": "Food" })),
        )
        .await;
        assert_eq!((status, &body["name"]), (StatusCode::OK, &json!("Food")));
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn rename_other_is_forbidden(pool: PgPool) {
        let app = app(pool);
        let id = other_id(&app).await;
        let (status, _) = send(
            &app,
            Method::PUT,
            &format!("/api/categories/{id}"),
            Some(json!({ "name": "Misc" })),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn rename_missing_is_not_found(pool: PgPool) {
        let app = app(pool);
        let (status, _) = send(
            &app,
            Method::PUT,
            "/api/categories/999",
            Some(json!({ "name": "Misc" })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn delete_reports_moved_transactions(pool: PgPool) {
        let app = app(pool);
        let id = create_category(&app, "Utilities").await;
        create_transaction(&app, id).await;
        let (status, body) =
            send(&app, Method::DELETE, &format!("/api/categories/{id}"), None).await;
        assert_eq!((status, body), (StatusCode::OK, json!({ "moved": 1 })));
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn delete_moves_transactions_to_other(pool: PgPool) {
        let app = app(pool);
        let id = create_category(&app, "Utilities").await;
        create_transaction(&app, id).await;
        send(&app, Method::DELETE, &format!("/api/categories/{id}"), None).await;
        let txns = get(&app, "/api/transactions").await;
        assert_eq!(txns[0]["category"]["name"], json!("Other"));
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn delete_other_is_forbidden(pool: PgPool) {
        let app = app(pool);
        let id = other_id(&app).await;
        let (status, _) = send(&app, Method::DELETE, &format!("/api/categories/{id}"), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn delete_missing_is_not_found(pool: PgPool) {
        let app = app(pool);
        let (status, _) = send(&app, Method::DELETE, "/api/categories/999", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}

mod accounts {
    use super::*;

    async fn account_id(app: &Router) -> i64 {
        let other = other_id(app).await;
        let txn = create_transaction(app, other).await;
        txn["from"]["id"].as_i64().unwrap()
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn list_includes_accounts_created_by_transactions(pool: PgPool) {
        let app = app(pool);
        account_id(&app).await;
        let names: Vec<Value> = get(&app, "/api/accounts")
            .await
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["name"].clone())
            .collect();
        assert_eq!(names, [json!("Empower Checking"), json!("Nat Grid")]);
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn patch_sets_tracked(pool: PgPool) {
        let app = app(pool);
        let id = account_id(&app).await;
        let (status, body) = send(
            &app,
            Method::PATCH,
            &format!("/api/accounts/{id}"),
            Some(json!({ "tracked": false })),
        )
        .await;
        assert_eq!((status, &body["tracked"]), (StatusCode::OK, &json!(false)));
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn patch_renames(pool: PgPool) {
        let app = app(pool);
        let id = account_id(&app).await;
        let (status, body) = send(
            &app,
            Method::PATCH,
            &format!("/api/accounts/{id}"),
            Some(json!({ "name": "Empower" })),
        )
        .await;
        assert_eq!((status, &body["name"]), (StatusCode::OK, &json!("Empower")));
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn patch_with_both_fields_applies_both(pool: PgPool) {
        let app = app(pool);
        let id = account_id(&app).await;
        let (_, body) = send(
            &app,
            Method::PATCH,
            &format!("/api/accounts/{id}"),
            Some(json!({ "name": "Empower", "tracked": false })),
        )
        .await;
        assert_eq!(
            (&body["name"], &body["tracked"]),
            (&json!("Empower"), &json!(false))
        );
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn patch_without_fields_returns_account_unchanged(pool: PgPool) {
        let app = app(pool);
        let id = account_id(&app).await;
        let (status, body) = send(
            &app,
            Method::PATCH,
            &format!("/api/accounts/{id}"),
            Some(json!({})),
        )
        .await;
        assert_eq!(
            (status, body),
            (
                StatusCode::OK,
                json!({ "id": id, "name": "Empower Checking", "tracked": true })
            )
        );
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn patch_without_fields_on_missing_account_is_not_found(pool: PgPool) {
        let app = app(pool);
        let (status, _) = send(&app, Method::PATCH, "/api/accounts/999", Some(json!({}))).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn patch_rejected_rename_leaves_tracked_unchanged(pool: PgPool) {
        let app = app(pool);
        let id = account_id(&app).await;
        send(
            &app,
            Method::PATCH,
            &format!("/api/accounts/{id}"),
            Some(json!({ "name": "nat grid", "tracked": false })),
        )
        .await;
        let accounts = get(&app, "/api/accounts").await;
        assert_eq!(accounts[0]["tracked"], json!(true));
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn patch_blank_name_is_unprocessable(pool: PgPool) {
        let app = app(pool);
        let id = account_id(&app).await;
        let (status, _) = send(
            &app,
            Method::PATCH,
            &format!("/api/accounts/{id}"),
            Some(json!({ "name": "  " })),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn patch_duplicate_name_is_conflict(pool: PgPool) {
        let app = app(pool);
        let id = account_id(&app).await;
        let (status, _) = send(
            &app,
            Method::PATCH,
            &format!("/api/accounts/{id}"),
            Some(json!({ "name": "nat grid" })),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn patch_missing_is_not_found(pool: PgPool) {
        let app = app(pool);
        let (status, _) = send(
            &app,
            Method::PATCH,
            "/api/accounts/999",
            Some(json!({ "tracked": true })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}

mod bills {
    use super::*;

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn create_returns_bill_with_accounts(pool: PgPool) {
        let app = app(pool);
        let other = other_id(&app).await;
        let bill = create_bill(&app, other).await;
        assert_eq!(
            (&bill["from"]["name"], &bill["to"]),
            (&json!("Empower Checking"), &Value::Null)
        );
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn create_zero_amount_is_unprocessable(pool: PgPool) {
        let app = app(pool);
        let other = other_id(&app).await;
        let mut body = bill_body(other);
        body["amount"] = json!(0);
        let (status, _) = send(&app, Method::POST, "/api/bills", Some(body)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn create_duplicate_memo_is_conflict(pool: PgPool) {
        let app = app(pool);
        let other = other_id(&app).await;
        create_bill(&app, other).await;
        let (status, _) = send(&app, Method::POST, "/api/bills", Some(bill_body(other))).await;
        assert_eq!(status, StatusCode::CONFLICT);
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn list_returns_created_bills(pool: PgPool) {
        let app = app(pool);
        let other = other_id(&app).await;
        create_bill(&app, other).await;
        let bills = get(&app, "/api/bills").await;
        assert_eq!(bills[0]["memo"], json!("Spotify"));
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn update_replaces_fields(pool: PgPool) {
        let app = app(pool);
        let other = other_id(&app).await;
        let id = create_bill(&app, other).await["id"].as_i64().unwrap();
        let mut body = bill_body(other);
        body["amount"] = json!(2599);
        let (status, bill) = send(&app, Method::PUT, &format!("/api/bills/{id}"), Some(body)).await;
        assert_eq!((status, &bill["amount"]), (StatusCode::OK, &json!(2599)));
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn update_missing_is_not_found(pool: PgPool) {
        let app = app(pool);
        let other = other_id(&app).await;
        let (status, _) = send(&app, Method::PUT, "/api/bills/999", Some(bill_body(other))).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn delete_returns_no_content(pool: PgPool) {
        let app = app(pool);
        let other = other_id(&app).await;
        let id = create_bill(&app, other).await["id"].as_i64().unwrap();
        let (status, _) = send(&app, Method::DELETE, &format!("/api/bills/{id}"), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn delete_removes_bill(pool: PgPool) {
        let app = app(pool);
        let other = other_id(&app).await;
        let id = create_bill(&app, other).await["id"].as_i64().unwrap();
        send(&app, Method::DELETE, &format!("/api/bills/{id}"), None).await;
        assert_eq!(get(&app, "/api/bills").await, json!([]));
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn delete_missing_is_not_found(pool: PgPool) {
        let app = app(pool);
        let (status, _) = send(&app, Method::DELETE, "/api/bills/999", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}

mod transactions {
    use super::*;

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn create_returns_transaction_with_resolved_accounts(pool: PgPool) {
        let app = app(pool);
        let other = other_id(&app).await;
        let txn = create_transaction(&app, other).await;
        assert_eq!(
            (&txn["from"]["name"], &txn["to"]["name"], &txn["amount"]),
            (
                &json!("Empower Checking"),
                &json!("Nat Grid"),
                &json!(20082)
            )
        );
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn create_same_accounts_is_unprocessable_with_message(pool: PgPool) {
        let app = app(pool);
        let other = other_id(&app).await;
        let mut body = txn_body(other);
        body["to_account"] = json!("empower checking");
        let (status, body) = send(&app, Method::POST, "/api/transactions", Some(body)).await;
        assert_eq!(
            (status, body),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                json!({ "error": "from and to must be different accounts" })
            )
        );
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn create_unknown_category_is_not_found(pool: PgPool) {
        let app = app(pool);
        let (status, _) = send(&app, Method::POST, "/api/transactions", Some(txn_body(999))).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn list_returns_created_transactions(pool: PgPool) {
        let app = app(pool);
        let other = other_id(&app).await;
        create_transaction(&app, other).await;
        let txns = get(&app, "/api/transactions").await;
        assert_eq!(txns[0]["memo"], json!("Nat Grid"));
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn update_replaces_fields(pool: PgPool) {
        let app = app(pool);
        let other = other_id(&app).await;
        let id = create_transaction(&app, other).await["id"]
            .as_i64()
            .unwrap();
        let mut body = txn_body(other);
        body["date"] = json!("2026-12-01");
        let (status, txn) = send(
            &app,
            Method::PUT,
            &format!("/api/transactions/{id}"),
            Some(body),
        )
        .await;
        assert_eq!(
            (status, &txn["date"]),
            (StatusCode::OK, &json!("2026-12-01"))
        );
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn update_missing_is_not_found(pool: PgPool) {
        let app = app(pool);
        let other = other_id(&app).await;
        let (status, _) = send(
            &app,
            Method::PUT,
            "/api/transactions/999",
            Some(txn_body(other)),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn delete_returns_no_content(pool: PgPool) {
        let app = app(pool);
        let other = other_id(&app).await;
        let id = create_transaction(&app, other).await["id"]
            .as_i64()
            .unwrap();
        let (status, _) = send(
            &app,
            Method::DELETE,
            &format!("/api/transactions/{id}"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn delete_removes_transaction(pool: PgPool) {
        let app = app(pool);
        let other = other_id(&app).await;
        let id = create_transaction(&app, other).await["id"]
            .as_i64()
            .unwrap();
        send(
            &app,
            Method::DELETE,
            &format!("/api/transactions/{id}"),
            None,
        )
        .await;
        assert_eq!(get(&app, "/api/transactions").await, json!([]));
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn delete_missing_is_not_found(pool: PgPool) {
        let app = app(pool);
        let (status, _) = send(&app, Method::DELETE, "/api/transactions/999", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}

mod snapshot {
    use super::*;
    use txn_core::Snapshot;

    async fn snapshot(app: &Router) -> Snapshot {
        serde_json::from_value(get(app, "/api/snapshot").await).unwrap()
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn empty_database_has_only_other_category(pool: PgPool) {
        let app = app(pool);
        let names: Vec<String> = snapshot(&app)
            .await
            .categories
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(names, ["Other"]);
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn empty_database_has_no_rows(pool: PgPool) {
        let app = app(pool);
        let snap = snapshot(&app).await;
        assert_eq!(
            (
                snap.accounts.len(),
                snap.bills.len(),
                snap.transactions.len()
            ),
            (0, 0, 0)
        );
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn matches_the_individual_lists(pool: PgPool) {
        let app = app(pool);
        let other = other_id(&app).await;
        create_transaction(&app, other).await;
        create_bill(&app, other).await;
        assert_eq!(
            get(&app, "/api/snapshot").await,
            json!({
                "categories": get(&app, "/api/categories").await,
                "accounts": get(&app, "/api/accounts").await,
                "bills": get(&app, "/api/bills").await,
                "transactions": get(&app, "/api/transactions").await,
            })
        );
    }
}

mod request_errors {
    use super::*;

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn malformed_json_returns_error_body(pool: PgPool) {
        let app = app(pool);
        let request = Request::builder()
            .method(Method::POST)
            .uri("/api/categories")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{not json"))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            (status, body["error"].is_string()),
            (StatusCode::BAD_REQUEST, true)
        );
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn missing_field_is_unprocessable(pool: PgPool) {
        let app = app(pool);
        let (status, body) = send(&app, Method::POST, "/api/categories", Some(json!({}))).await;
        assert_eq!(
            (status, body["error"].is_string()),
            (StatusCode::UNPROCESSABLE_ENTITY, true)
        );
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn non_numeric_id_is_bad_request(pool: PgPool) {
        let app = app(pool);
        let (status, body) = send(&app, Method::DELETE, "/api/bills/abc", None).await;
        assert_eq!(
            (status, body["error"].is_string()),
            (StatusCode::BAD_REQUEST, true)
        );
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn wrong_method_is_method_not_allowed_with_error_body(pool: PgPool) {
        let app = app(pool);
        let (status, body) = send(&app, Method::GET, "/api/bills/1", None).await;
        assert_eq!(
            (status, body["error"].is_string()),
            (StatusCode::METHOD_NOT_ALLOWED, true)
        );
    }

    #[sqlx::test(migrations = "../txn-core/migrations")]
    async fn unknown_api_route_is_not_found(pool: PgPool) {
        let app = app(pool);
        let (status, _) = send(&app, Method::GET, "/api/nope", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}
