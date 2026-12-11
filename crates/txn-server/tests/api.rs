//! Integration tests for every `/api` route.
//!
//! Each test creates a throwaway, migrated database with
//! [`txn_core::testing::TestDb`] on the test server (never the real
//! `transactions` database) and keeps it alive for the whole test; it is
//! dropped afterwards. The router gets a test [`Connector`] that opens that
//! database when the password is [`PASSWORD`]; [`app`] signs in once and
//! sends the session cookie with every later request. Requests go straight
//! to the router via `tower::ServiceExt::oneshot`.

#![expect(clippy::unwrap_used, reason = "test helpers panic on setup failure")]

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderValue, Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;
use tower_http::set_header::SetRequestHeaderLayer;
use txn_core::testing::TestDb;
use txn_core::{ConnectError, Store};
use txn_server::{Connector, router};

/// The password the test connector accepts.
const PASSWORD: &str = "right";

/// Sends a request and returns the raw response.
async fn respond(
    app: &Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
    cookie: Option<&str>,
) -> axum::response::Response {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    let request = match body {
        Some(json) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json.to_string())),
        None => builder.body(Body::empty()),
    }
    .unwrap();
    app.clone().oneshot(request).await.unwrap()
}

/// Reads a response body as JSON (`Value::Null` for an empty body).
async fn json_body(response: axum::response::Response) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, value)
}

/// Sends a request with an optional JSON body and returns the status and the
/// decoded JSON response (`Value::Null` for an empty body).
async fn send(app: &Router, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    json_body(respond(app, method, uri, body, None).await).await
}

async fn get(app: &Router, uri: &str) -> Value {
    let (status, body) = send(app, Method::GET, uri, None).await;
    assert_eq!(status, StatusCode::OK, "GET {uri} failed: {body}");
    body
}

/// A connector that opens a fresh pool on `db` for the right password and
/// refuses any other. Each sign-in gets its own pool, so closing one session
/// leaves the others working.
fn test_connector(db: &TestDb) -> Connector {
    let options = (*db.pool().connect_options()).clone();
    Connector::new(move |credentials| {
        let options = options.clone();
        async move {
            if credentials.password == PASSWORD {
                Ok(Store::new(
                    PgPoolOptions::new()
                        .max_connections(2)
                        .connect_lazy_with(options),
                ))
            } else {
                Err(ConnectError::BadLogin)
            }
        }
    })
}

fn credentials(password: &str) -> Value {
    json!({ "host": "localhost", "username": "postgres", "password": password })
}

/// Signs in on `app` and returns the `name=value` part of the session cookie.
async fn sign_in(app: &Router) -> String {
    let response = respond(
        app,
        Method::POST,
        "/api/session",
        Some(credentials(PASSWORD)),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    session_cookie(&response)
}

/// The `name=value` part of a response's `Set-Cookie` header.
fn session_cookie(response: &axum::response::Response) -> String {
    set_cookie(response).split(';').next().unwrap().to_owned()
}

fn set_cookie(response: &axum::response::Response) -> String {
    response.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .to_owned()
}

/// A router over `db`, already signed in: every request carries the session
/// cookie.
async fn app(db: &TestDb) -> Router {
    let app = router(test_connector(db));
    let cookie = sign_in(&app).await;
    app.layer(SetRequestHeaderLayer::overriding(
        header::COOKIE,
        HeaderValue::from_str(&cookie).unwrap(),
    ))
}

mod session {
    use super::*;
    use txn_core::messages::NOT_SIGNED_IN;

    #[tokio::test]
    async fn sign_in_sets_an_http_only_strict_cookie() {
        let db = TestDb::new().await;
        let app = router(test_connector(&db));
        let response = respond(
            &app,
            Method::POST,
            "/api/session",
            Some(credentials(PASSWORD)),
            None,
        )
        .await;
        let cookie = set_cookie(&response);
        assert!(
            cookie.starts_with("txn_session=")
                && cookie.contains("HttpOnly")
                && cookie.contains("SameSite=Strict")
                && cookie.contains("Path=/"),
            "{cookie}"
        );
    }

    #[tokio::test]
    async fn signed_in_cookie_opens_the_snapshot() {
        let db = TestDb::new().await;
        let app = router(test_connector(&db));
        let cookie = sign_in(&app).await;
        let response = respond(&app, Method::GET, "/api/snapshot", None, Some(&cookie)).await;
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn routes_refuse_requests_without_a_session() {
        let app = router(Connector::new(|_| async { Err(ConnectError::BadLogin) }));
        let (status, body) = send(&app, Method::GET, "/api/snapshot", None).await;
        assert_eq!(
            (status, body),
            (StatusCode::UNAUTHORIZED, json!({ "error": NOT_SIGNED_IN }))
        );
    }

    #[tokio::test]
    async fn routes_refuse_an_unknown_session() {
        let app = router(Connector::new(|_| async { Err(ConnectError::BadLogin) }));
        let response = respond(
            &app,
            Method::POST,
            "/api/categories",
            Some(json!({ "name": "Groceries" })),
            Some("txn_session=made-up"),
        )
        .await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn sign_out_ends_the_session() {
        let db = TestDb::new().await;
        let app = router(test_connector(&db));
        let cookie = sign_in(&app).await;
        let out = respond(&app, Method::DELETE, "/api/session", None, Some(&cookie)).await;
        assert_eq!(out.status(), StatusCode::NO_CONTENT);
        let after = respond(&app, Method::GET, "/api/snapshot", None, Some(&cookie)).await;
        assert_eq!(after.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn sign_out_clears_the_cookie() {
        let db = TestDb::new().await;
        let app = router(test_connector(&db));
        let cookie = sign_in(&app).await;
        let out = respond(&app, Method::DELETE, "/api/session", None, Some(&cookie)).await;
        let cleared = set_cookie(&out);
        assert!(
            cleared.starts_with("txn_session=;") && cleared.contains("Max-Age=0"),
            "{cleared}"
        );
    }

    #[tokio::test]
    async fn sign_out_without_a_session_still_succeeds() {
        let app = router(Connector::new(|_| async { Err(ConnectError::BadLogin) }));
        let (status, _) = send(&app, Method::DELETE, "/api/session", None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn bad_login_is_unauthorized_with_its_message() {
        let db = TestDb::new().await;
        let app = router(test_connector(&db));
        let (status, body) = send(
            &app,
            Method::POST,
            "/api/session",
            Some(credentials("wrong")),
        )
        .await;
        assert_eq!(
            (status, body),
            (
                StatusCode::UNAUTHORIZED,
                json!({ "error": "Wrong username or password" })
            )
        );
    }

    #[tokio::test]
    async fn unreachable_server_is_bad_gateway_with_its_message() {
        let app = router(Connector::new(
            |credentials: txn_core::Credentials| async move {
                Err(ConnectError::Unreachable {
                    host: credentials.host,
                })
            },
        ));
        let (status, body) =
            send(&app, Method::POST, "/api/session", Some(credentials("any"))).await;
        assert_eq!(
            (status, body),
            (
                StatusCode::BAD_GATEWAY,
                json!({ "error": "Could not reach a Postgres server at localhost:5432" })
            )
        );
    }

    #[tokio::test]
    async fn sign_in_rejects_a_body_without_a_username() {
        let app = router(Connector::new(|_| async { Err(ConnectError::BadLogin) }));
        let (status, _) = send(
            &app,
            Method::POST,
            "/api/session",
            Some(json!({ "host": "localhost" })),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn signing_in_again_ends_the_old_session() {
        let db = TestDb::new().await;
        let app = router(test_connector(&db));
        let old = sign_in(&app).await;
        let again = respond(
            &app,
            Method::POST,
            "/api/session",
            Some(credentials(PASSWORD)),
            Some(&old),
        )
        .await;
        assert_eq!(again.status(), StatusCode::NO_CONTENT);
        let after = respond(&app, Method::GET, "/api/snapshot", None, Some(&old)).await;
        assert_eq!(after.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn signing_in_again_gives_a_working_new_session() {
        let db = TestDb::new().await;
        let app = router(test_connector(&db));
        let old = sign_in(&app).await;
        let again = respond(
            &app,
            Method::POST,
            "/api/session",
            Some(credentials(PASSWORD)),
            Some(&old),
        )
        .await;
        let new = session_cookie(&again);
        let after = respond(&app, Method::GET, "/api/snapshot", None, Some(&new)).await;
        assert_eq!(after.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn failed_sign_in_keeps_the_old_session() {
        let db = TestDb::new().await;
        let app = router(test_connector(&db));
        let old = sign_in(&app).await;
        respond(
            &app,
            Method::POST,
            "/api/session",
            Some(credentials("wrong")),
            Some(&old),
        )
        .await;
        let after = respond(&app, Method::GET, "/api/snapshot", None, Some(&old)).await;
        assert_eq!(after.status(), StatusCode::OK);
    }
}

async fn category_names(app: &Router) -> Vec<Value> {
    get(app, "/api/categories")
        .await
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].clone())
        .collect()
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

fn txn_body(category: &str) -> Value {
    json!({
        "date": "2026-11-24",
        "memo": "Nat Grid",
        "amount": 20082,
        "category": category,
        "from_account": "Empower Checking",
        "to_account": "Nat Grid",
    })
}

async fn create_transaction(app: &Router, category: &str) -> Value {
    let (status, body) = send(
        app,
        Method::POST,
        "/api/transactions",
        Some(txn_body(category)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body
}

fn bill_body(category: &str) -> Value {
    json!({
        "memo": "Spotify",
        "amount": 2199,
        "category": category,
        "from_account": "Empower Checking",
        "to_account": null,
    })
}

async fn create_bill(app: &Router, category: &str) -> Value {
    let (status, body) = send(app, Method::POST, "/api/bills", Some(bill_body(category))).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body
}

mod categories {
    use super::*;

    #[tokio::test]
    async fn list_starts_with_protected_other() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let body = get(&app, "/api/categories").await;
        assert_eq!(
            (&body[0]["name"], &body[0]["is_protected"]),
            (&json!("Other"), &json!(true))
        );
    }

    #[tokio::test]
    async fn create_returns_created_category() {
        let db = TestDb::new().await;
        let app = app(&db).await;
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

    #[tokio::test]
    async fn create_blank_name_is_unprocessable() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, _) = send(
            &app,
            Method::POST,
            "/api/categories",
            Some(json!({ "name": "  " })),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn create_duplicate_is_conflict_with_error_message() {
        let db = TestDb::new().await;
        let app = app(&db).await;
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

    #[tokio::test]
    async fn rename_returns_renamed_category() {
        let db = TestDb::new().await;
        let app = app(&db).await;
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

    #[tokio::test]
    async fn rename_other_is_forbidden() {
        let db = TestDb::new().await;
        let app = app(&db).await;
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

    #[tokio::test]
    async fn rename_missing_is_not_found() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, _) = send(
            &app,
            Method::PUT,
            "/api/categories/999",
            Some(json!({ "name": "Misc" })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn delete_reports_moved_transactions() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let id = create_category(&app, "Utilities").await;
        create_transaction(&app, "Utilities").await;
        let (status, body) =
            send(&app, Method::DELETE, &format!("/api/categories/{id}"), None).await;
        assert_eq!((status, body), (StatusCode::OK, json!({ "moved": 1 })));
    }

    #[tokio::test]
    async fn delete_moves_transactions_to_other() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let id = create_category(&app, "Utilities").await;
        create_transaction(&app, "Utilities").await;
        send(&app, Method::DELETE, &format!("/api/categories/{id}"), None).await;
        let txns = get(&app, "/api/transactions").await;
        assert_eq!(txns[0]["category"]["name"], json!("Other"));
    }

    #[tokio::test]
    async fn delete_other_is_forbidden() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let id = other_id(&app).await;
        let (status, _) = send(&app, Method::DELETE, &format!("/api/categories/{id}"), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn delete_missing_is_not_found() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, _) = send(&app, Method::DELETE, "/api/categories/999", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}

mod accounts {
    use super::*;

    async fn account_id(app: &Router) -> i64 {
        let txn = create_transaction(app, "Other").await;
        txn["from"]["id"].as_i64().unwrap()
    }

    #[tokio::test]
    async fn list_includes_accounts_created_by_transactions() {
        let db = TestDb::new().await;
        let app = app(&db).await;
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

    #[tokio::test]
    async fn patch_sets_tracked() {
        let db = TestDb::new().await;
        let app = app(&db).await;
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

    #[tokio::test]
    async fn patch_renames() {
        let db = TestDb::new().await;
        let app = app(&db).await;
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

    #[tokio::test]
    async fn patch_with_both_fields_applies_both() {
        let db = TestDb::new().await;
        let app = app(&db).await;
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

    #[tokio::test]
    async fn patch_without_fields_returns_account_unchanged() {
        let db = TestDb::new().await;
        let app = app(&db).await;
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

    #[tokio::test]
    async fn patch_without_fields_on_missing_account_is_not_found() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, _) = send(&app, Method::PATCH, "/api/accounts/999", Some(json!({}))).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn patch_rejected_rename_leaves_tracked_unchanged() {
        let db = TestDb::new().await;
        let app = app(&db).await;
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

    #[tokio::test]
    async fn patch_blank_name_is_unprocessable() {
        let db = TestDb::new().await;
        let app = app(&db).await;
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

    #[tokio::test]
    async fn patch_duplicate_name_is_conflict() {
        let db = TestDb::new().await;
        let app = app(&db).await;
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

    #[tokio::test]
    async fn patch_missing_is_not_found() {
        let db = TestDb::new().await;
        let app = app(&db).await;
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

    #[tokio::test]
    async fn create_returns_bill_with_accounts() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let bill = create_bill(&app, "Other").await;
        assert_eq!(
            (&bill["from"]["name"], &bill["to"]),
            (&json!("Empower Checking"), &Value::Null)
        );
    }

    #[tokio::test]
    async fn create_with_new_category_name_creates_the_category() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_bill(&app, "Subscription").await;
        assert_eq!(
            category_names(&app).await,
            [json!("Other"), json!("Start"), json!("Subscription")]
        );
    }

    #[tokio::test]
    async fn create_with_blank_category_saves_as_other() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let bill = create_bill(&app, "").await;
        assert_eq!(bill["category"]["name"], json!("Other"));
    }

    #[tokio::test]
    async fn create_without_category_field_saves_as_other() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let mut body = bill_body("Ignored");
        body.as_object_mut().unwrap().remove("category");
        let (status, bill) = send(&app, Method::POST, "/api/bills", Some(body)).await;
        assert_eq!(
            (status, &bill["category"]["name"]),
            (StatusCode::CREATED, &json!("Other"))
        );
    }

    #[tokio::test]
    async fn update_with_new_category_name_creates_the_category() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let id = create_bill(&app, "Other").await["id"].as_i64().unwrap();
        send(
            &app,
            Method::PUT,
            &format!("/api/bills/{id}"),
            Some(bill_body("Music")),
        )
        .await;
        assert_eq!(
            category_names(&app).await,
            [json!("Music"), json!("Other"), json!("Start")]
        );
    }

    #[tokio::test]
    async fn create_zero_amount_is_unprocessable() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let mut body = bill_body("Other");
        body["amount"] = json!(0);
        let (status, _) = send(&app, Method::POST, "/api/bills", Some(body)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn create_duplicate_memo_is_conflict() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_bill(&app, "Other").await;
        let (status, _) = send(&app, Method::POST, "/api/bills", Some(bill_body("Other"))).await;
        assert_eq!(status, StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn list_returns_created_bills() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_bill(&app, "Other").await;
        let bills = get(&app, "/api/bills").await;
        assert_eq!(bills[0]["memo"], json!("Spotify"));
    }

    #[tokio::test]
    async fn update_replaces_fields() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let id = create_bill(&app, "Other").await["id"].as_i64().unwrap();
        let mut body = bill_body("Other");
        body["amount"] = json!(2599);
        let (status, bill) = send(&app, Method::PUT, &format!("/api/bills/{id}"), Some(body)).await;
        assert_eq!((status, &bill["amount"]), (StatusCode::OK, &json!(2599)));
    }

    #[tokio::test]
    async fn update_missing_is_not_found() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, _) = send(
            &app,
            Method::PUT,
            "/api/bills/999",
            Some(bill_body("Other")),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn delete_returns_no_content() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let id = create_bill(&app, "Other").await["id"].as_i64().unwrap();
        let (status, _) = send(&app, Method::DELETE, &format!("/api/bills/{id}"), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn delete_removes_bill() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let id = create_bill(&app, "Other").await["id"].as_i64().unwrap();
        send(&app, Method::DELETE, &format!("/api/bills/{id}"), None).await;
        assert_eq!(get(&app, "/api/bills").await, json!([]));
    }

    #[tokio::test]
    async fn delete_missing_is_not_found() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, _) = send(&app, Method::DELETE, "/api/bills/999", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}

mod transactions {
    use super::*;

    #[tokio::test]
    async fn create_returns_transaction_with_resolved_accounts() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let txn = create_transaction(&app, "Other").await;
        assert_eq!(
            (&txn["from"]["name"], &txn["to"]["name"], &txn["amount"]),
            (
                &json!("Empower Checking"),
                &json!("Nat Grid"),
                &json!(20082)
            )
        );
    }

    #[tokio::test]
    async fn create_same_accounts_is_unprocessable_with_message() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let mut body = txn_body("Other");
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

    #[tokio::test]
    async fn create_with_new_category_name_creates_the_category() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_transaction(&app, "Groceries").await;
        assert_eq!(
            category_names(&app).await,
            [json!("Groceries"), json!("Other"), json!("Start")]
        );
    }

    #[tokio::test]
    async fn create_with_new_category_name_returns_that_category() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let txn = create_transaction(&app, "Groceries").await;
        assert_eq!(txn["category"]["name"], json!("Groceries"));
    }

    #[tokio::test]
    async fn create_with_existing_category_name_ignores_case() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_category(&app, "Groceries").await;
        create_transaction(&app, "  groceries ").await;
        assert_eq!(
            category_names(&app).await,
            [json!("Groceries"), json!("Other"), json!("Start")]
        );
    }

    #[tokio::test]
    async fn create_with_blank_category_saves_as_other() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let txn = create_transaction(&app, "  ").await;
        assert_eq!(txn["category"]["name"], json!("Other"));
    }

    #[tokio::test]
    async fn create_without_category_field_saves_as_other() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let mut body = txn_body("Ignored");
        body.as_object_mut().unwrap().remove("category");
        let (status, txn) = send(&app, Method::POST, "/api/transactions", Some(body)).await;
        assert_eq!(
            (status, &txn["category"]["name"]),
            (StatusCode::CREATED, &json!("Other"))
        );
    }

    #[tokio::test]
    async fn update_with_new_category_name_creates_the_category() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let id = create_transaction(&app, "Other").await["id"]
            .as_i64()
            .unwrap();
        let (status, txn) = send(
            &app,
            Method::PUT,
            &format!("/api/transactions/{id}"),
            Some(txn_body("Utilities")),
        )
        .await;
        assert_eq!(
            (status, &txn["category"]["name"]),
            (StatusCode::OK, &json!("Utilities"))
        );
    }

    #[tokio::test]
    async fn list_returns_created_transactions() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_transaction(&app, "Other").await;
        let txns = get(&app, "/api/transactions").await;
        assert_eq!(txns[0]["memo"], json!("Nat Grid"));
    }

    #[tokio::test]
    async fn update_replaces_fields() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let id = create_transaction(&app, "Other").await["id"]
            .as_i64()
            .unwrap();
        let mut body = txn_body("Other");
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

    #[tokio::test]
    async fn update_missing_is_not_found() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, _) = send(
            &app,
            Method::PUT,
            "/api/transactions/999",
            Some(txn_body("Other")),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn delete_returns_no_content() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let id = create_transaction(&app, "Other").await["id"]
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

    #[tokio::test]
    async fn delete_removes_transaction() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let id = create_transaction(&app, "Other").await["id"]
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

    #[tokio::test]
    async fn delete_missing_is_not_found() {
        let db = TestDb::new().await;
        let app = app(&db).await;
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

    #[tokio::test]
    async fn empty_database_has_only_built_in_categories() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let names: Vec<String> = snapshot(&app)
            .await
            .categories
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(names, ["Other", "Start"]);
    }

    #[tokio::test]
    async fn empty_database_has_no_rows() {
        let db = TestDb::new().await;
        let app = app(&db).await;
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

    #[tokio::test]
    async fn matches_the_individual_lists() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_transaction(&app, "Other").await;
        create_bill(&app, "Other").await;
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

    #[tokio::test]
    async fn malformed_json_returns_error_body() {
        let db = TestDb::new().await;
        let app = app(&db).await;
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

    #[tokio::test]
    async fn missing_field_is_unprocessable() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, body) = send(&app, Method::POST, "/api/categories", Some(json!({}))).await;
        assert_eq!(
            (status, body["error"].is_string()),
            (StatusCode::UNPROCESSABLE_ENTITY, true)
        );
    }

    #[tokio::test]
    async fn non_numeric_id_is_bad_request() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, body) = send(&app, Method::DELETE, "/api/bills/abc", None).await;
        assert_eq!(
            (status, body["error"].is_string()),
            (StatusCode::BAD_REQUEST, true)
        );
    }

    #[tokio::test]
    async fn wrong_method_is_method_not_allowed_with_error_body() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, body) = send(&app, Method::GET, "/api/bills/1", None).await;
        assert_eq!(
            (status, body["error"].is_string()),
            (StatusCode::METHOD_NOT_ALLOWED, true)
        );
    }

    #[tokio::test]
    async fn unknown_api_route_is_not_found() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, _) = send(&app, Method::GET, "/api/nope", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}

mod import {
    use super::*;

    fn batch() -> Value {
        json!({
            "transactions": [txn_body("Utilities"), txn_body("Groceries")],
            "untracked_accounts": ["Nat Grid"],
        })
    }

    #[tokio::test]
    async fn import_reports_saved_count() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, body) = send(
            &app,
            Method::POST,
            "/api/transactions/import",
            Some(batch()),
        )
        .await;
        assert_eq!(
            (status, body),
            (StatusCode::CREATED, json!({ "imported": 2 }))
        );
    }

    #[tokio::test]
    async fn imported_transactions_are_listed() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        send(
            &app,
            Method::POST,
            "/api/transactions/import",
            Some(batch()),
        )
        .await;
        let listed = get(&app, "/api/transactions").await;
        assert_eq!(listed.as_array().map(Vec::len), Some(2));
    }

    #[tokio::test]
    async fn untracked_accounts_are_created_untracked() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        send(
            &app,
            Method::POST,
            "/api/transactions/import",
            Some(batch()),
        )
        .await;
        let accounts = get(&app, "/api/accounts").await;
        let grid = accounts
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["name"] == "Nat Grid")
            .cloned();
        assert_eq!(grid.map(|a| a["tracked"].clone()), Some(json!(false)));
    }

    #[tokio::test]
    async fn invalid_row_is_unprocessable_and_saves_nothing() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let mut bad = txn_body("Utilities");
        bad["to_account"] = json!("empower checking");
        let body = json!({ "transactions": [txn_body("Utilities"), bad] });
        let (status, _) = send(&app, Method::POST, "/api/transactions/import", Some(body)).await;
        let listed = get(&app, "/api/transactions").await;
        assert_eq!(
            (status, listed.as_array().map(Vec::len)),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(0))
        );
    }
}

mod bulk_edit {
    use super::*;

    #[tokio::test]
    async fn updates_the_transaction_and_its_matches() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let first = create_transaction(&app, "Utilities").await;
        let second = create_transaction(&app, "Utilities").await;
        let mut draft = txn_body("Utilities");
        draft["to_account"] = json!("National Grid");
        let body = json!({
            "draft": draft,
            "bulk": { "ids": [second["id"]], "to_account": "National Grid" },
        });
        let uri = format!("/api/transactions/{}/matching", first["id"]);
        let (status, response) = send(&app, Method::PUT, &uri, Some(body)).await;
        assert_eq!(
            (
                status,
                response["matching"].clone(),
                response["transaction"]["to"]["name"].clone()
            ),
            (StatusCode::OK, json!(1), json!("National Grid"))
        );
    }

    #[tokio::test]
    async fn same_account_is_unprocessable() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let first = create_transaction(&app, "Utilities").await;
        let second = create_transaction(&app, "Utilities").await;
        let body = json!({
            "draft": txn_body("Utilities"),
            "bulk": { "ids": [second["id"]], "from_account": "Nat Grid" },
        });
        let uri = format!("/api/transactions/{}/matching", first["id"]);
        let (status, _) = send(&app, Method::PUT, &uri, Some(body)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }
}

mod new_routes {
    use super::*;

    async fn account_id(app: &Router, name: &str) -> Value {
        get(app, "/api/accounts")
            .await
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["name"] == name)
            .map(|a| a["id"].clone())
            .unwrap()
    }

    #[tokio::test]
    async fn batch_creates_every_transaction() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let mut second = txn_body("Utilities");
        second["date"] = json!("2026-12-24");
        let body = json!([txn_body("Utilities"), second]);
        let (status, response) =
            send(&app, Method::POST, "/api/transactions/batch", Some(body)).await;
        let listed = get(&app, "/api/transactions").await;
        assert_eq!(
            (status, response, listed.as_array().unwrap().len()),
            (StatusCode::CREATED, json!({ "created": 2 }), 2)
        );
    }

    #[tokio::test]
    async fn bulk_changes_descriptions() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let txn = create_transaction(&app, "Utilities").await;
        let body = json!({ "ids": [txn["id"]], "memo": "National Grid" });
        let (status, response) =
            send(&app, Method::PUT, "/api/transactions/bulk", Some(body)).await;
        let listed = get(&app, "/api/transactions").await;
        assert_eq!(
            (status, response, listed[0]["memo"].clone()),
            (
                StatusCode::OK,
                json!({ "changed": 1 }),
                json!("National Grid")
            )
        );
    }

    #[tokio::test]
    async fn patch_accounts_tracks_listed_accounts() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_transaction(&app, "Utilities").await;
        let id = account_id(&app, "Nat Grid").await;
        let body = json!({ "ids": [id], "tracked": false });
        let (status, response) = send(&app, Method::PATCH, "/api/accounts", Some(body)).await;
        assert_eq!(
            (status, response),
            (StatusCode::OK, json!({ "changed": 1 }))
        );
    }

    #[tokio::test]
    async fn merge_moves_transactions_into_the_other_account() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_transaction(&app, "Utilities").await;
        let mut other = txn_body("Utilities");
        other["to_account"] = json!("National Grid");
        send(&app, Method::POST, "/api/transactions", Some(other)).await;
        let from = account_id(&app, "Nat Grid").await;
        let into = account_id(&app, "National Grid").await;
        let uri = format!("/api/accounts/{from}/merge");
        let (status, response) =
            send(&app, Method::POST, &uri, Some(json!({ "into": into }))).await;
        assert_eq!(
            (
                status,
                response["account"]["name"].clone(),
                response["moved"].clone()
            ),
            (StatusCode::OK, json!("National Grid"), json!(1))
        );
    }

    #[tokio::test]
    async fn rename_merges_accounts_under_the_new_name() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_transaction(&app, "Utilities").await;
        let mut other = txn_body("Utilities");
        other["to_account"] = json!("National Grid");
        send(&app, Method::POST, "/api/transactions", Some(other)).await;
        let ids = json!([
            account_id(&app, "Nat Grid").await,
            account_id(&app, "National Grid").await
        ]);
        let body = json!({ "ids": ids, "name": "Grid" });
        let (status, response) = send(&app, Method::POST, "/api/accounts/rename", Some(body)).await;
        assert_eq!(
            (
                status,
                response["account"]["name"].clone(),
                response["merged"].clone()
            ),
            (StatusCode::OK, json!("Grid"), json!(1))
        );
    }

    #[tokio::test]
    async fn merge_into_missing_account_is_not_found() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_transaction(&app, "Utilities").await;
        let from = account_id(&app, "Nat Grid").await;
        let uri = format!("/api/accounts/{from}/merge");
        let (status, _) = send(&app, Method::POST, &uri, Some(json!({ "into": 999 }))).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}

mod reset_data {
    use super::*;

    #[tokio::test]
    async fn delete_reports_what_was_removed() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_transaction(&app, "Utilities").await;
        create_bill(&app, "Utilities").await;
        let (status, body) = send(&app, Method::DELETE, "/api/data", None).await;
        assert_eq!(
            (status, body),
            (
                StatusCode::OK,
                json!({ "transactions": 1, "bills": 1, "accounts": 2, "categories": 1 })
            )
        );
    }

    #[tokio::test]
    async fn delete_leaves_an_empty_snapshot() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_transaction(&app, "Utilities").await;
        send(&app, Method::DELETE, "/api/data", None).await;
        let snapshot = get(&app, "/api/snapshot").await;
        assert_eq!(
            (
                snapshot["transactions"].as_array().unwrap().len(),
                snapshot["accounts"].as_array().unwrap().len(),
                category_names(&app).await.len(),
            ),
            (0, 0, 2)
        );
    }
}
