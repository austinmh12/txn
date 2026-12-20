//! Integration tests for every `/api` route.
//!
//! Each test creates a throwaway, migrated database with
//! [`txn_core::testing::TestDb`] on the test server (never the real
//! `transactions` database) and keeps it alive for the whole test; it is
//! dropped afterwards. Users are made with [`TestDb::user`] (password
//! [`TEST_PASSWORD`]) and sign in through `POST /api/session`; [`app`] does
//! that once and sends the bearer token with every later request. Requests
//! go straight to the router via `tower::ServiceExt::oneshot`.

#![expect(clippy::unwrap_used, reason = "test helpers panic on setup failure")]

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderValue, Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use tower_http::set_header::SetRequestHeaderLayer;
use txn_core::testing::{TEST_PASSWORD, TestDb};
use txn_server::{AppState, router, router_with};

/// Sends a request with optional JSON body and extra headers and returns the
/// raw response.
async fn respond_with(
    app: &Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
    headers: &[(header::HeaderName, &str)],
) -> axum::response::Response {
    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        builder = builder.header(name, *value);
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

/// Sends a request, with `cookie` as the `Cookie` header if given.
async fn respond(
    app: &Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
    cookie: Option<&str>,
) -> axum::response::Response {
    match cookie {
        Some(cookie) => respond_with(app, method, uri, body, &[(header::COOKIE, cookie)]).await,
        None => respond_with(app, method, uri, body, &[]).await,
    }
}

/// Sends a request with `Authorization: Bearer <token>`.
async fn respond_bearer(
    app: &Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
    token: &str,
) -> axum::response::Response {
    let auth = format!("Bearer {token}");
    respond_with(app, method, uri, body, &[(header::AUTHORIZATION, &auth)]).await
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

fn credentials(username: &str, password: &str) -> Value {
    json!({ "username": username, "password": password })
}

/// Signs `username` in (password [`TEST_PASSWORD`]) and returns the raw
/// response.
async fn sign_in_response(app: &Router, username: &str) -> axum::response::Response {
    respond(
        app,
        Method::POST,
        "/api/session",
        Some(credentials(username, TEST_PASSWORD)),
        None,
    )
    .await
}

/// Signs `username` in and returns the session token.
async fn sign_in(app: &Router, username: &str) -> String {
    let (status, body) = json_body(sign_in_response(app, username).await).await;
    assert_eq!(status, StatusCode::OK, "sign in failed: {body}");
    body["token"].as_str().unwrap().to_owned()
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

/// Layers `Authorization: Bearer <token>` onto every request to `app`.
fn with_token(app: Router, token: &str) -> Router {
    app.layer(SetRequestHeaderLayer::overriding(
        header::AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
    ))
}

/// A router over `db` with user "alice" signed in: every request carries her
/// bearer token.
async fn app(db: &TestDb) -> Router {
    db.user("alice").await;
    let app = router(db.store());
    let token = sign_in(&app, "alice").await;
    with_token(app, &token)
}

mod session {
    use super::*;
    use txn_core::messages::{BAD_LOGIN, NOT_SIGNED_IN};

    #[tokio::test]
    async fn sign_in_returns_the_token_and_stored_username() {
        let db = TestDb::new().await;
        db.user("Alice").await;
        let app = router(db.store());
        let response = respond(
            &app,
            Method::POST,
            "/api/session",
            Some(credentials("alice", TEST_PASSWORD)),
            None,
        )
        .await;
        let (status, body) = json_body(response).await;
        assert_eq!(
            (
                status,
                &body["username"],
                body["token"].as_str().map(str::len)
            ),
            (StatusCode::OK, &json!("Alice"), Some(64))
        );
    }

    #[tokio::test]
    async fn sign_in_sets_an_http_only_strict_cookie() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let response = sign_in_response(&router(db.store()), "alice").await;
        let cookie = set_cookie(&response);
        assert!(
            cookie.starts_with("txn_session=")
                && cookie.contains("HttpOnly")
                && cookie.contains("SameSite=Strict")
                && cookie.contains("Path=/")
                && !cookie.contains("Secure"),
            "{cookie}"
        );
    }

    #[tokio::test]
    async fn secure_cookies_add_secure() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router_with(AppState::new(db.store()).with_secure_cookies(true));
        let cookie = set_cookie(&sign_in_response(&app, "alice").await);
        assert!(cookie.ends_with("; Secure"), "{cookie}");
    }

    #[tokio::test]
    async fn cookie_holds_the_same_token_as_the_body() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let response = sign_in_response(&router(db.store()), "alice").await;
        let cookie = session_cookie(&response);
        let (_, body) = json_body(response).await;
        assert_eq!(
            cookie,
            format!("txn_session={}", body["token"].as_str().unwrap())
        );
    }

    #[tokio::test]
    async fn bearer_token_opens_the_snapshot() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        let token = sign_in(&app, "alice").await;
        let response = respond_bearer(&app, Method::GET, "/api/snapshot", None, &token).await;
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn cookie_opens_the_snapshot() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        let cookie = session_cookie(&sign_in_response(&app, "alice").await);
        let response = respond(&app, Method::GET, "/api/snapshot", None, Some(&cookie)).await;
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn routes_refuse_requests_without_a_session() {
        let db = TestDb::new().await;
        let app = router(db.store());
        let (status, body) = send(&app, Method::GET, "/api/snapshot", None).await;
        assert_eq!(
            (status, body),
            (StatusCode::UNAUTHORIZED, json!({ "error": NOT_SIGNED_IN }))
        );
    }

    #[tokio::test]
    async fn routes_refuse_an_unknown_cookie() {
        let db = TestDb::new().await;
        let app = router(db.store());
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
    async fn routes_refuse_an_unknown_bearer_token() {
        let db = TestDb::new().await;
        let app = router(db.store());
        let response = respond_bearer(&app, Method::GET, "/api/snapshot", None, "made-up").await;
        assert_eq!(
            json_body(response).await,
            (StatusCode::UNAUTHORIZED, json!({ "error": NOT_SIGNED_IN }))
        );
    }

    #[tokio::test]
    async fn routes_refuse_an_expired_session() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        let token = sign_in(&app, "alice").await;
        sqlx::query("UPDATE sessions SET last_used_at = now() - interval '31 days'")
            .execute(&db.pool())
            .await
            .unwrap();
        let response = respond_bearer(&app, Method::GET, "/api/snapshot", None, &token).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn sign_in_purges_expired_sessions() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        sign_in(&app, "alice").await;
        sqlx::query("UPDATE sessions SET last_used_at = now() - interval '31 days'")
            .execute(&db.pool())
            .await
            .unwrap();
        sign_in(&app, "alice").await;
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions")
            .fetch_one(&db.pool())
            .await
            .unwrap();
        assert_eq!(count, 1);
    }

    #[tokio::test]
    async fn sign_out_invalidates_the_token() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        let token = sign_in(&app, "alice").await;
        let out = respond_bearer(&app, Method::DELETE, "/api/session", None, &token).await;
        assert_eq!(out.status(), StatusCode::NO_CONTENT);
        let after = respond_bearer(&app, Method::GET, "/api/snapshot", None, &token).await;
        assert_eq!(after.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn sign_out_by_cookie_ends_the_session() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        let cookie = session_cookie(&sign_in_response(&app, "alice").await);
        respond(&app, Method::DELETE, "/api/session", None, Some(&cookie)).await;
        let after = respond(&app, Method::GET, "/api/snapshot", None, Some(&cookie)).await;
        assert_eq!(after.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn sign_out_clears_the_cookie() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        let cookie = session_cookie(&sign_in_response(&app, "alice").await);
        let out = respond(&app, Method::DELETE, "/api/session", None, Some(&cookie)).await;
        assert!(set_cookie(&out).contains("Max-Age=0"));
    }

    #[tokio::test]
    async fn sign_out_without_a_session_still_succeeds() {
        let db = TestDb::new().await;
        let app = router(db.store());
        let (status, _) = send(&app, Method::DELETE, "/api/session", None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn wrong_password_is_unauthorized_with_bad_login() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        let (status, body) = send(
            &app,
            Method::POST,
            "/api/session",
            Some(credentials("alice", "wrong-password")),
        )
        .await;
        assert_eq!(
            (status, body),
            (StatusCode::UNAUTHORIZED, json!({ "error": BAD_LOGIN }))
        );
    }

    #[tokio::test]
    async fn unknown_user_is_unauthorized_with_bad_login() {
        let db = TestDb::new().await;
        let app = router(db.store());
        let (status, body) = send(
            &app,
            Method::POST,
            "/api/session",
            Some(credentials("nobody", TEST_PASSWORD)),
        )
        .await;
        assert_eq!(
            (status, body),
            (StatusCode::UNAUTHORIZED, json!({ "error": BAD_LOGIN }))
        );
    }

    #[tokio::test]
    async fn sign_in_rejects_a_body_without_a_username() {
        let db = TestDb::new().await;
        let app = router(db.store());
        let (status, _) = send(
            &app,
            Method::POST,
            "/api/session",
            Some(json!({ "password": TEST_PASSWORD })),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn signing_in_again_ends_the_old_cookie_session() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        let old = session_cookie(&sign_in_response(&app, "alice").await);
        respond(
            &app,
            Method::POST,
            "/api/session",
            Some(credentials("alice", TEST_PASSWORD)),
            Some(&old),
        )
        .await;
        let after = respond(&app, Method::GET, "/api/snapshot", None, Some(&old)).await;
        assert_eq!(after.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn failed_sign_in_keeps_the_old_session() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        let old = session_cookie(&sign_in_response(&app, "alice").await);
        respond(
            &app,
            Method::POST,
            "/api/session",
            Some(credentials("alice", "wrong-password")),
            Some(&old),
        )
        .await;
        let after = respond(&app, Method::GET, "/api/snapshot", None, Some(&old)).await;
        assert_eq!(after.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn sessions_survive_a_new_router_over_the_same_database() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let token = sign_in(&router(db.store()), "alice").await;
        let restarted = router(db.store());
        let response = respond_bearer(&restarted, Method::GET, "/api/snapshot", None, &token).await;
        assert_eq!(response.status(), StatusCode::OK);
    }
}

mod isolation {
    use super::*;

    async fn two_users(db: &TestDb) -> (Router, Router) {
        db.user("alice").await;
        db.user("bob").await;
        let app = router(db.store());
        let alice = sign_in(&app, "alice").await;
        let bob = sign_in(&app, "bob").await;
        (with_token(app.clone(), &alice), with_token(app, &bob))
    }

    #[tokio::test]
    async fn users_do_not_see_each_others_categories() {
        let db = TestDb::new().await;
        let (alice, bob) = two_users(&db).await;
        create_category(&alice, "Groceries").await;
        assert_eq!(category_names(&bob).await, [json!("Other"), json!("Start")]);
    }

    #[tokio::test]
    async fn users_can_use_the_same_names() {
        let db = TestDb::new().await;
        let (alice, bob) = two_users(&db).await;
        create_category(&alice, "Groceries").await;
        let (status, _) = send(
            &bob,
            Method::POST,
            "/api/categories",
            Some(json!({ "name": "groceries" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
    }

    #[tokio::test]
    async fn a_user_cannot_delete_anothers_transaction() {
        let db = TestDb::new().await;
        let (alice, bob) = two_users(&db).await;
        let txn = create_transaction(&alice, "Food").await;
        let uri = format!("/api/transactions/{}", txn["id"]);
        let (status, _) = send(&bob, Method::DELETE, &uri, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn a_user_cannot_rename_anothers_category() {
        let db = TestDb::new().await;
        let (alice, bob) = two_users(&db).await;
        let id = create_category(&alice, "Groceries").await;
        let (status, _) = send(
            &bob,
            Method::PUT,
            &format!("/api/categories/{id}"),
            Some(json!({ "name": "Mine" })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn a_user_cannot_edit_or_delete_anothers_repeat() {
        let db = TestDb::new().await;
        let (alice, bob) = two_users(&db).await;
        let (_, saved) = send(
            &alice,
            Method::POST,
            "/api/repeats",
            Some(repeats::body("2020-01-01", "2022-01-01")),
        )
        .await;
        let uri = format!("/api/repeats/{}", saved["repeat"]["id"]);
        let (put, _) = send(
            &bob,
            Method::PUT,
            &uri,
            Some(repeats::body("2020-01-01", "2021-01-01")),
        )
        .await;
        let (delete, _) = send(&bob, Method::DELETE, &uri, None).await;
        assert_eq!(
            (put, delete),
            (StatusCode::NOT_FOUND, StatusCode::NOT_FOUND)
        );
    }

    #[tokio::test]
    async fn resetting_data_leaves_other_users_alone() {
        let db = TestDb::new().await;
        let (alice, bob) = two_users(&db).await;
        create_transaction(&alice, "Food").await;
        reset(&bob, TEST_PASSWORD).await;
        assert_eq!(
            get(&alice, "/api/transactions")
                .await
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }
}

mod settings {
    use super::*;
    use txn_core::api::SettingsResponse;
    use txn_core::{StartPage, Theme, UserSettings};

    #[tokio::test]
    async fn defaults_when_never_saved() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let settings: UserSettings =
            serde_json::from_value(get(&app, "/api/settings").await).unwrap();
        assert_eq!(settings, UserSettings::default());
    }

    #[tokio::test]
    async fn saved_settings_are_returned() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let saved = UserSettings {
            start_page: StartPage::Lookahead,
            theme: Theme::Dark,
            amount_words: vec!["Venmo".into()],
            ..UserSettings::default()
        };
        let (status, _) = send(
            &app,
            Method::PUT,
            "/api/settings",
            Some(serde_json::to_value(&saved).unwrap()),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let loaded: UserSettings =
            serde_json::from_value(get(&app, "/api/settings").await).unwrap();
        assert_eq!(loaded, saved);
    }

    #[tokio::test]
    async fn settings_need_a_session() {
        let db = TestDb::new().await;
        let (status, _) = send(&router(db.store()), Method::GET, "/api/settings", None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn carry_their_version() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let dark = UserSettings {
            theme: Theme::Dark,
            ..UserSettings::default()
        };
        send(
            &app,
            Method::PUT,
            "/api/settings",
            Some(serde_json::to_value(&dark).unwrap()),
        )
        .await;
        let loaded: SettingsResponse =
            serde_json::from_value(get(&app, "/api/settings").await).unwrap();
        assert_eq!(
            loaded,
            SettingsResponse {
                settings: dark,
                settings_version: 1,
            }
        );
    }

    #[tokio::test]
    async fn never_saved_are_at_version_zero() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        assert_eq!(
            get(&app, "/api/settings").await["settings_version"],
            json!(0)
        );
    }
}

mod version {
    use super::*;
    use txn_core::UserSettings;
    use txn_core::api::Versions;

    async fn versions(app: &Router) -> Versions {
        serde_json::from_value(get(app, "/api/version").await).unwrap()
    }

    async fn save_settings(app: &Router) {
        let (status, _) = send(
            app,
            Method::PUT,
            "/api/settings",
            Some(serde_json::to_value(UserSettings::default()).unwrap()),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn starts_at_zero() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        assert_eq!(
            get(&app, "/api/version").await,
            json!({ "data": 0, "settings": 0 })
        );
    }

    #[tokio::test]
    async fn data_moves_on_data_writes() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_category(&app, "Gas").await;
        create_transaction(&app, "Gas").await;
        assert_eq!(
            versions(&app).await,
            Versions {
                data: 2,
                settings: 0,
            }
        );
    }

    #[tokio::test]
    async fn settings_move_on_settings_saves() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        save_settings(&app).await;
        assert_eq!(
            versions(&app).await,
            Versions {
                data: 0,
                settings: 1,
            }
        );
    }

    #[tokio::test]
    async fn restore_moves_both() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let backup = get(&app, "/api/backup").await;
        let (status, body) = restore(&app, TEST_PASSWORD, &backup).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            versions(&app).await,
            Versions {
                data: 1,
                settings: 1,
            }
        );
    }

    #[tokio::test]
    async fn reads_leave_both() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_transaction(&app, "Other").await;
        save_settings(&app).await;
        let before = versions(&app).await;
        for uri in [
            "/api/snapshot",
            "/api/settings",
            "/api/categories",
            "/api/transactions",
            "/api/backup",
            "/api/undo",
        ] {
            get(&app, uri).await;
        }
        assert_eq!(versions(&app).await, before);
    }

    #[tokio::test]
    async fn snapshot_tops_up_repeats_without_moving_it() {
        let db = TestDb::new().await;
        let (_, alice) = db.user("alice").await;
        let start = chrono::Local::now().date_naive() - chrono::Months::new(2);
        let repeat = txn_core::RepeatDraft {
            transaction: txn_core::TransactionDraft {
                date: start,
                memo: "Rent".into(),
                amount: txn_core::Money::from_cents(100_000),
                category: "Other".into(),
                from_account: "Checking".into(),
                to_account: "Landlord".into(),
                from_cleared: false,
                to_cleared: false,
            },
            rule: txn_core::schedule::Schedule {
                every: 1,
                interval: txn_core::schedule::Interval::Month,
                until: None,
            },
        };
        // Made a year ago, so the snapshot has months to top up.
        alice
            .create_repeat(&repeat, start - chrono::Months::new(12))
            .await
            .unwrap();
        let app = router(db.store());
        let app = with_token(app.clone(), &sign_in(&app, "alice").await);
        let before = versions(&app).await;
        let snapshot: txn_core::Snapshot =
            serde_json::from_value(get(&app, "/api/snapshot").await).unwrap();
        assert_eq!(
            (versions(&app).await, snapshot.data_version),
            (before, before.data)
        );
    }

    #[tokio::test]
    async fn snapshot_carries_the_data_version() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_transaction(&app, "Other").await;
        assert_eq!(get(&app, "/api/snapshot").await["data_version"], json!(1));
    }

    #[tokio::test]
    async fn needs_a_session() {
        let db = TestDb::new().await;
        let (status, body) = send(&router(db.store()), Method::GET, "/api/version", None).await;
        assert_eq!(
            (status, body["error"].clone()),
            (
                StatusCode::UNAUTHORIZED,
                json!(txn_core::messages::NOT_SIGNED_IN)
            )
        );
    }

    #[tokio::test]
    async fn is_per_user() {
        let db = TestDb::new().await;
        let alice = app(&db).await;
        db.user("bob").await;
        let bob = router(db.store());
        let bob = with_token(bob.clone(), &sign_in(&bob, "bob").await);
        create_transaction(&alice, "Other").await;
        save_settings(&alice).await;
        assert_eq!(versions(&bob).await, Versions::default());
    }
}

mod password {
    use super::*;
    use txn_core::messages::BAD_LOGIN;

    fn change(current: &str, new: &str) -> Value {
        json!({ "current": current, "new": new })
    }

    async fn put_password(app: &Router, token: &str, body: Value) -> (StatusCode, Value) {
        json_body(respond_bearer(app, Method::PUT, "/api/password", Some(body), token).await).await
    }

    #[tokio::test]
    async fn change_lets_the_user_sign_in_with_the_new_password() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        let token = sign_in(&app, "alice").await;
        let (status, _) = put_password(&app, &token, change(TEST_PASSWORD, "brand-new-pw")).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (status, _) = send(
            &app,
            Method::POST,
            "/api/session",
            Some(credentials("alice", "brand-new-pw")),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test]
    async fn wrong_current_password_is_unauthorized() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        let token = sign_in(&app, "alice").await;
        assert_eq!(
            put_password(&app, &token, change("not-my-password", "brand-new-pw")).await,
            (StatusCode::UNAUTHORIZED, json!({ "error": BAD_LOGIN }))
        );
    }

    #[tokio::test]
    async fn too_short_new_password_is_unprocessable() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        let token = sign_in(&app, "alice").await;
        let (status, _) = put_password(&app, &token, change(TEST_PASSWORD, "short")).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn change_ends_the_users_other_sessions() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        let other = sign_in(&app, "alice").await;
        let current = sign_in(&app, "alice").await;
        put_password(&app, &current, change(TEST_PASSWORD, "brand-new-pw")).await;
        let response = respond_bearer(&app, Method::GET, "/api/snapshot", None, &other).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn change_keeps_the_current_session() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        let current = sign_in(&app, "alice").await;
        put_password(&app, &current, change(TEST_PASSWORD, "brand-new-pw")).await;
        let response = respond_bearer(&app, Method::GET, "/api/snapshot", None, &current).await;
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn change_leaves_other_users_sessions_alone() {
        let db = TestDb::new().await;
        db.user("alice").await;
        db.user("bob").await;
        let app = router(db.store());
        let bob = sign_in(&app, "bob").await;
        let alice = sign_in(&app, "alice").await;
        put_password(&app, &alice, change(TEST_PASSWORD, "brand-new-pw")).await;
        let response = respond_bearer(&app, Method::GET, "/api/snapshot", None, &bob).await;
        assert_eq!(response.status(), StatusCode::OK);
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

mod import_profiles {
    use super::*;

    fn chase() -> Value {
        json!({
            "name": "Chase checking",
            "options": { "has_header": true, "skip_rows": 2 },
            "columns": { "date": 0, "description": 2, "amount": 3 },
            "default_account": "Checking"
        })
    }

    #[tokio::test]
    async fn put_saves_and_get_lists_it() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, body) = send(&app, Method::PUT, "/api/import-profiles", Some(chase())).await;
        assert_eq!(
            (status, &body["replaced"], &body["profile"]["name"]),
            (StatusCode::OK, &json!(false), &json!("Chase checking"))
        );
        let listed = get(&app, "/api/import-profiles").await;
        assert_eq!(
            (
                &listed[0]["options"]["skip_rows"],
                &listed[0]["default_account"]
            ),
            (&json!(2), &json!("Checking"))
        );
    }

    #[tokio::test]
    async fn the_same_name_replaces_it() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        send(&app, Method::PUT, "/api/import-profiles", Some(chase())).await;
        let mut again = chase();
        again["name"] = json!("CHASE CHECKING");
        let (_, body) = send(&app, Method::PUT, "/api/import-profiles", Some(again)).await;
        assert_eq!(body["replaced"], json!(true));
        let snapshot = get(&app, "/api/snapshot").await;
        assert_eq!(
            snapshot["import_profiles"].as_array().map(Vec::len),
            Some(1)
        );
    }

    #[tokio::test]
    async fn a_blank_name_is_refused_with_the_message() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let mut blank = chase();
        blank["name"] = json!(" ");
        let (status, body) = send(&app, Method::PUT, "/api/import-profiles", Some(blank)).await;
        assert_eq!(
            (status, body),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                json!({ "error": txn_core::messages::PROFILE_NAME_MISSING })
            )
        );
    }

    #[tokio::test]
    async fn delete_answers_the_profile_then_not_found() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (_, saved) = send(&app, Method::PUT, "/api/import-profiles", Some(chase())).await;
        let path = format!("/api/import-profiles/{}", saved["profile"]["id"]);
        let (status, body) = send(&app, Method::DELETE, &path, None).await;
        assert_eq!(
            (status, &body["name"]),
            (StatusCode::OK, &json!("Chase checking"))
        );
        let (status, _) = send(&app, Method::DELETE, &path, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}

mod low_balance {
    use super::*;

    async fn checking_id(app: &Router) -> i64 {
        let body = create_transaction(app, "Utilities").await;
        body["from"]["id"].as_i64().unwrap()
    }

    async fn put_limit(app: &Router, id: i64, body: Value) -> (StatusCode, Value) {
        send(
            app,
            Method::PUT,
            &format!("/api/accounts/{id}/low-balance"),
            Some(body),
        )
        .await
    }

    #[tokio::test]
    async fn set_answers_the_saved_limit_and_snapshot_lists_it() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let id = checking_id(&app).await;
        let (status, body) = put_limit(&app, id, json!({ "limit": 10000 })).await;
        let snapshot = get(&app, "/api/snapshot").await;
        assert_eq!(
            (status, body, &snapshot["low_balance_limits"]),
            (
                StatusCode::OK,
                json!({ "limit": { "account": id, "limit": 10000 } }),
                &json!([{ "account": id, "limit": 10000 }])
            )
        );
    }

    #[tokio::test]
    async fn null_removes_and_answers_null() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let id = checking_id(&app).await;
        put_limit(&app, id, json!({ "limit": 10000 })).await;
        let (status, body) = put_limit(&app, id, json!({ "limit": null })).await;
        assert_eq!((status, body), (StatusCode::OK, json!({ "limit": null })));
    }

    #[tokio::test]
    async fn missing_account_is_not_found() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, _) = put_limit(&app, 999_999, json!({ "limit": 1 })).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}

mod category_groups {
    use super::*;

    async fn put_group(app: &Router, id: i64, group: Value) -> (StatusCode, Value) {
        send(
            app,
            Method::PUT,
            &format!("/api/categories/{id}/group"),
            Some(json!({ "group": group })),
        )
        .await
    }

    #[tokio::test]
    async fn grouping_answers_the_group_and_fills_the_snapshot() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let id = create_category(&app, "Groceries").await;
        let (status, body) = put_group(&app, id, json!("Food")).await;
        let snapshot = get(&app, "/api/snapshot").await;
        assert_eq!(
            (
                status,
                &body["group"]["name"],
                &snapshot["category_groups"][0]["categories"]
            ),
            (StatusCode::OK, &json!("Food"), &json!([id]))
        );
    }

    #[tokio::test]
    async fn rename_budget_and_delete() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let id = create_category(&app, "Groceries").await;
        let (_, body) = put_group(&app, id, json!("Food")).await;
        let group = body["group"]["id"].as_i64().unwrap();
        let (renamed, _) = send(
            &app,
            Method::PUT,
            &format!("/api/category-groups/{group}"),
            Some(json!({ "name": "Eating" })),
        )
        .await;
        let (budget, saved) = send(
            &app,
            Method::PUT,
            &format!("/api/category-groups/{group}/budget"),
            Some(json!({ "from_month": "2026-06-10", "amount": 500 })),
        )
        .await;
        let (deleted, gone) = send(
            &app,
            Method::DELETE,
            &format!("/api/category-groups/{group}"),
            None,
        )
        .await;
        assert_eq!(
            (
                renamed,
                budget,
                &saved["budget"]["start_month"],
                deleted,
                &gone["name"]
            ),
            (
                StatusCode::OK,
                StatusCode::OK,
                &json!("2026-06-01"),
                StatusCode::OK,
                &json!("Eating")
            )
        );
    }

    #[tokio::test]
    async fn a_missing_group_is_not_found() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, _) = send(&app, Method::DELETE, "/api/category-groups/999999", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn a_taken_group_name_conflicts() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let a = create_category(&app, "Groceries").await;
        let b = create_category(&app, "Fuel").await;
        put_group(&app, a, json!("Food")).await;
        let (_, body) = put_group(&app, b, json!("Car")).await;
        let car = body["group"]["id"].as_i64().unwrap();
        let (status, _) = send(
            &app,
            Method::PUT,
            &format!("/api/category-groups/{car}"),
            Some(json!({ "name": "FOOD" })),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
    }
}

mod budgets {
    use super::*;

    async fn put_budget(app: &Router, id: i64, body: Value) -> (StatusCode, Value) {
        send(
            app,
            Method::PUT,
            &format!("/api/categories/{id}/budget"),
            Some(body),
        )
        .await
    }

    #[tokio::test]
    async fn set_answers_the_saved_entry() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let id = create_category(&app, "Groceries").await;
        let (status, body) = put_budget(
            &app,
            id,
            json!({ "from_month": "2026-06-15", "amount": 60000 }),
        )
        .await;
        assert_eq!(
            (
                status,
                &body["budget"]["category"]["name"],
                &body["budget"]["start_month"],
                &body["budget"]["amount"]
            ),
            (
                StatusCode::OK,
                &json!("Groceries"),
                &json!("2026-06-01"),
                &json!(60000)
            )
        );
    }

    #[tokio::test]
    async fn snapshot_lists_budgets() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let id = create_category(&app, "Groceries").await;
        put_budget(
            &app,
            id,
            json!({ "from_month": "2026-06-01", "amount": 100 }),
        )
        .await;
        let snapshot = get(&app, "/api/snapshot").await;
        assert_eq!(snapshot["budgets"][0]["amount"], json!(100));
    }

    #[tokio::test]
    async fn null_amount_removes_and_answers_null() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let id = create_category(&app, "Groceries").await;
        put_budget(
            &app,
            id,
            json!({ "from_month": "2026-06-01", "amount": 100 }),
        )
        .await;
        let (status, body) = put_budget(
            &app,
            id,
            json!({ "from_month": "2026-06-01", "amount": null }),
        )
        .await;
        assert_eq!((status, body), (StatusCode::OK, json!({ "budget": null })));
    }

    #[tokio::test]
    async fn removing_a_missing_entry_is_not_found() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let id = create_category(&app, "Groceries").await;
        let (status, _) = put_budget(&app, id, json!({ "from_month": "2026-06-01" })).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn start_is_refused_with_the_message() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let categories = get(&app, "/api/categories").await;
        let start = categories
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == json!("Start"))
            .unwrap()["id"]
            .as_i64()
            .unwrap();
        let (status, body) = put_budget(
            &app,
            start,
            json!({ "from_month": "2026-06-01", "amount": 1 }),
        )
        .await;
        assert_eq!(
            (status, body),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                json!({ "error": txn_core::messages::START_NO_BUDGET })
            )
        );
    }

    #[tokio::test]
    async fn negative_is_refused() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let id = create_category(&app, "Groceries").await;
        let (status, _) = put_budget(
            &app,
            id,
            json!({ "from_month": "2026-06-01", "amount": -1 }),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn another_users_category_is_not_found() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let id = create_category(&app, "Groceries").await;
        db.user("bob").await;
        let bob_app = with_token(
            router(db.store()),
            &sign_in(&router(db.store()), "bob").await,
        );
        let (status, _) = put_budget(
            &bob_app,
            id,
            json!({ "from_month": "2026-06-01", "amount": 1 }),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn backup_includes_budgets() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let id = create_category(&app, "Groceries").await;
        put_budget(
            &app,
            id,
            json!({ "from_month": "2026-06-01", "amount": 100 }),
        )
        .await;
        let backup = get(&app, "/api/backup").await;
        assert_eq!(
            backup["budgets"],
            json!([{ "category": "Groceries", "start_month": "2026-06-01", "amount": 100 }])
        );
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
        assert_eq!((snap.accounts.len(), snap.transactions.len()), (0, 0));
    }

    #[tokio::test]
    async fn matches_the_individual_lists() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_transaction(&app, "Other").await;
        assert_eq!(
            get(&app, "/api/snapshot").await,
            json!({
                "categories": get(&app, "/api/categories").await,
                "accounts": get(&app, "/api/accounts").await,
                "transactions": get(&app, "/api/transactions").await,
                "repeats": [],
                "reconciliations": [],
                "budgets": [],
                "category_groups": [],
                "group_budgets": [],
                "import_profiles": [],
                "low_balance_limits": [],
                "dismissed_suggestions": [],
                "data_version": 1,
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
        let (status, body) = send(&app, Method::DELETE, "/api/transactions/abc", None).await;
        assert_eq!(
            (status, body["error"].is_string()),
            (StatusCode::BAD_REQUEST, true)
        );
    }

    #[tokio::test]
    async fn wrong_method_is_method_not_allowed_with_error_body() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, body) = send(&app, Method::GET, "/api/transactions/1", None).await;
        assert_eq!(
            (status, body["error"].is_string()),
            (StatusCode::METHOD_NOT_ALLOWED, true)
        );
    }

    #[tokio::test]
    async fn bills_routes_are_gone() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, _) = send(&app, Method::GET, "/api/bills", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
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

mod repeats {
    use super::*;

    /// A yearly rent repeat from `start` until `until` (dates as
    /// `YYYY-MM-DD`; `until` may be JSON null for no end).
    pub fn body(start: &str, until: impl Into<Value>) -> Value {
        json!({
            "transaction": {
                "date": start,
                "memo": "Rent",
                "amount": 120_000,
                "category": "Housing",
                "from_account": "Checking",
                "to_account": "Landlord",
            },
            "rule": { "every": 1, "interval": "year", "until": until.into() },
        })
    }

    fn tomorrow() -> String {
        (chrono::Local::now().date_naive() + chrono::Days::new(1)).to_string()
    }

    async fn create(app: &Router, body: Value) -> Value {
        let (status, saved) = send(app, Method::POST, "/api/repeats", Some(body)).await;
        assert_eq!(status, StatusCode::CREATED, "{saved}");
        saved
    }

    #[tokio::test]
    async fn create_saves_the_repeat_and_its_transactions() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let saved = create(&app, body("2020-01-01", "2022-01-01")).await;
        let listed = get(&app, "/api/transactions").await;
        assert_eq!(
            (
                saved["created"].clone(),
                saved["repeat"]["memo"].clone(),
                listed.as_array().unwrap().len()
            ),
            (json!(3), json!("Rent"), 3)
        );
    }

    #[tokio::test]
    async fn created_transactions_are_linked() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let saved = create(&app, body("2020-01-01", "2022-01-01")).await;
        let listed = get(&app, "/api/transactions").await;
        assert!(
            listed
                .as_array()
                .unwrap()
                .iter()
                .all(|t| t["repeat"] == saved["repeat"]["id"]),
            "{listed}"
        );
    }

    #[tokio::test]
    async fn create_rejects_a_zero_period() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let mut bad = body("2020-01-01", Value::Null);
        bad["rule"]["every"] = json!(0);
        let (status, _) = send(&app, Method::POST, "/api/repeats", Some(bad)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn update_replaces_upcoming_transactions() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let day = tomorrow();
        let saved = create(&app, body(&day, day.clone())).await;
        let mut pricier = body(&day, day.clone());
        pricier["transaction"]["amount"] = json!(150_000);
        let uri = format!("/api/repeats/{}", saved["repeat"]["id"]);
        let (status, updated) = send(&app, Method::PUT, &uri, Some(pricier)).await;
        let listed = get(&app, "/api/transactions").await;
        assert_eq!(
            (
                status,
                updated["created"].clone(),
                updated["repeat"]["amount"].clone(),
                listed[0]["amount"].clone()
            ),
            (StatusCode::OK, json!(1), json!(150_000), json!(150_000))
        );
    }

    #[tokio::test]
    async fn update_missing_is_not_found() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, _) = send(
            &app,
            Method::PUT,
            "/api/repeats/999",
            Some(body("2020-01-01", Value::Null)),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn delete_removes_upcoming_and_keeps_past_transactions() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create(&app, body("2020-01-01", "2022-01-01")).await;
        let day = tomorrow();
        let upcoming = create(&app, body(&day, day.clone())).await;
        let uri = format!("/api/repeats/{}", upcoming["repeat"]["id"]);
        let (status, deleted) = send(&app, Method::DELETE, &uri, None).await;
        let listed = get(&app, "/api/transactions").await;
        assert_eq!(
            (status, deleted, listed.as_array().unwrap().len()),
            (StatusCode::OK, json!({ "removed": 1 }), 3)
        );
    }

    #[tokio::test]
    async fn delete_missing_is_not_found() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, _) = send(&app, Method::DELETE, "/api/repeats/999", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn snapshot_lists_repeats() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create(&app, body("2020-01-01", "2022-01-01")).await;
        let snapshot = get(&app, "/api/snapshot").await;
        assert_eq!(snapshot["repeats"][0]["memo"], json!("Rent"));
    }

    #[tokio::test]
    async fn snapshot_tops_up_repeats_first() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create(&app, body("2020-01-01", "2022-01-01")).await;
        // As if it had been created before any occurrence was generated.
        let pool = db.store().pool().clone();
        sqlx::query("DELETE FROM transactions")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE repeats SET generated_through = '2019-12-31'")
            .execute(&pool)
            .await
            .unwrap();
        let snapshot = get(&app, "/api/snapshot").await;
        assert_eq!(snapshot["transactions"].as_array().unwrap().len(), 3);
    }
}

/// `POST /api/data/reset` with `password`.
async fn reset(app: &Router, password: &str) -> (StatusCode, Value) {
    send(
        app,
        Method::POST,
        "/api/data/reset",
        Some(json!({ "password": password })),
    )
    .await
}

/// `POST /api/restore` with `password` and `backup`.
async fn restore(app: &Router, password: &str, backup: &Value) -> (StatusCode, Value) {
    send(
        app,
        Method::POST,
        "/api/restore",
        Some(json!({ "password": password, "backup": backup })),
    )
    .await
}

mod reset_data {
    use super::*;
    use txn_core::messages::BAD_LOGIN;

    #[tokio::test]
    async fn reset_reports_what_was_removed() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_transaction(&app, "Utilities").await;
        assert_eq!(
            reset(&app, TEST_PASSWORD).await,
            (
                StatusCode::OK,
                json!({ "transactions": 1, "accounts": 2, "categories": 1 })
            )
        );
    }

    #[tokio::test]
    async fn reset_leaves_an_empty_snapshot() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_transaction(&app, "Utilities").await;
        reset(&app, TEST_PASSWORD).await;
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

    #[tokio::test]
    async fn wrong_password_is_bad_login_and_deletes_nothing() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_transaction(&app, "Utilities").await;
        let answer = reset(&app, "not-my-password").await;
        let left = get(&app, "/api/transactions")
            .await
            .as_array()
            .unwrap()
            .len();
        assert_eq!(
            (answer, left),
            ((StatusCode::UNAUTHORIZED, json!({ "error": BAD_LOGIN })), 1)
        );
    }

    #[tokio::test]
    async fn wrong_password_keeps_the_session() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        reset(&app, "not-my-password").await;
        let (status, _) = send(&app, Method::GET, "/api/settings", None).await;
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test]
    async fn needs_a_session() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        let (status, _) = reset(&app, TEST_PASSWORD).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn the_old_delete_route_is_gone() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_transaction(&app, "Utilities").await;
        let (status, _) = send(&app, Method::DELETE, "/api/data", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}

mod backup_restore {
    use super::*;
    use txn_core::api::RestoreSummary;
    use txn_core::backup::Backup;
    use txn_core::messages::BAD_LOGIN;

    async fn two_users(db: &TestDb) -> (Router, Router) {
        db.user("alice").await;
        db.user("bob").await;
        let app = router(db.store());
        let alice = sign_in(&app, "alice").await;
        let bob = sign_in(&app, "bob").await;
        (with_token(app.clone(), &alice), with_token(app, &bob))
    }

    fn without_created_at(mut backup: Value) -> Value {
        backup["created_at"] = Value::Null;
        backup
    }

    #[tokio::test]
    async fn backup_reads_as_a_backup() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_transaction(&app, "Utilities").await;
        let backup = get(&app, "/api/backup").await;
        let parsed = Backup::from_json(&backup.to_string()).unwrap();
        assert_eq!(parsed.transactions.len(), 1);
    }

    #[tokio::test]
    async fn backup_needs_a_session() {
        let db = TestDb::new().await;
        let (status, _) = send(&router(db.store()), Method::GET, "/api/backup", None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn restore_copies_one_users_backup_to_another() {
        let db = TestDb::new().await;
        let (alice, bob) = two_users(&db).await;
        create_transaction(&alice, "Utilities").await;
        let backup = get(&alice, "/api/backup").await;
        let (status, _) = restore(&bob, TEST_PASSWORD, &backup).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            without_created_at(get(&bob, "/api/backup").await),
            without_created_at(backup)
        );
    }

    #[tokio::test]
    async fn restore_answers_the_summary() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_transaction(&app, "Utilities").await;
        let backup = get(&app, "/api/backup").await;
        let (status, body) = restore(&app, TEST_PASSWORD, &backup).await;
        let summary: RestoreSummary = serde_json::from_value(body).unwrap();
        assert_eq!(
            (
                status,
                summary.deleted.transactions,
                summary.restored.transactions
            ),
            (StatusCode::OK, 1, 1)
        );
    }

    #[tokio::test]
    async fn restore_with_a_wrong_password_is_bad_login_and_changes_nothing() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let empty = get(&app, "/api/backup").await;
        create_transaction(&app, "Utilities").await;
        let answer = restore(&app, "not-my-password", &empty).await;
        let left = get(&app, "/api/transactions")
            .await
            .as_array()
            .unwrap()
            .len();
        assert_eq!(
            (answer, left),
            ((StatusCode::UNAUTHORIZED, json!({ "error": BAD_LOGIN })), 1)
        );
    }

    #[tokio::test]
    async fn restore_of_an_invalid_backup_is_unprocessable_with_the_message() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_transaction(&app, "Utilities").await;
        let mut backup = get(&app, "/api/backup").await;
        backup["transactions"][0]["from"] = json!("Chekcing");
        assert_eq!(
            restore(&app, TEST_PASSWORD, &backup).await,
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                json!({
                    "error": "Transaction 1 refers to account \"Chekcing\", which isn't in the backup"
                })
            )
        );
    }

    #[tokio::test]
    async fn restore_accepts_bodies_over_two_megabytes() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_transaction(&app, "Utilities").await;
        let mut backup = get(&app, "/api/backup").await;
        backup["transactions"][0]["memo"] = json!("x".repeat(3 * 1024 * 1024));
        let (status, body) = restore(&app, TEST_PASSWORD, &backup).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    #[tokio::test]
    async fn other_routes_keep_the_default_body_limit() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, _) = send(
            &app,
            Method::POST,
            "/api/categories",
            Some(json!({ "name": "x".repeat(3 * 1024 * 1024) })),
        )
        .await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[tokio::test]
    async fn restore_needs_a_session() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let backup = get(&app, "/api/backup").await;
        let (status, _) = restore(&router(db.store()), TEST_PASSWORD, &backup).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
}

mod reconcile {
    use super::*;

    /// Saves the "Nat Grid" transaction ($200.82 out of Empower Checking)
    /// and returns its id and the Checking account's id.
    async fn seeded(app: &Router) -> (i64, i64) {
        let txn = create_transaction(app, "Utilities").await;
        (
            txn["id"].as_i64().unwrap(),
            txn["from"]["id"].as_i64().unwrap(),
        )
    }

    fn body(balance: i64, ids: &[i64]) -> Value {
        json!({ "statement_date": "2026-11-30", "balance": balance, "transactions": ids })
    }

    #[tokio::test]
    async fn clears_and_saves_the_reconciliation() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (txn, checking) = seeded(&app).await;
        let uri = format!("/api/accounts/{checking}/reconcile");
        let (status, response) = send(&app, Method::POST, &uri, Some(body(-20_082, &[txn]))).await;
        assert_eq!(
            (
                status,
                response["cleared"].clone(),
                response["reconciliation"]["balance"].clone(),
                response["reconciliation"]["account"].clone()
            ),
            (StatusCode::OK, json!(1), json!(-20_082), json!(checking)),
            "{response}"
        );
    }

    #[tokio::test]
    async fn the_snapshot_shows_the_mark_and_reconciliation() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (txn, checking) = seeded(&app).await;
        let uri = format!("/api/accounts/{checking}/reconcile");
        send(&app, Method::POST, &uri, Some(body(-20_082, &[txn]))).await;
        let snapshot = get(&app, "/api/snapshot").await;
        assert_eq!(
            (
                snapshot["transactions"][0]["from_cleared"].clone(),
                snapshot["transactions"][0]["to_cleared"].clone(),
                snapshot["reconciliations"].as_array().unwrap().len()
            ),
            (json!(true), json!(false), 1)
        );
    }

    #[tokio::test]
    async fn a_mismatch_is_422_with_the_message() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (txn, checking) = seeded(&app).await;
        let uri = format!("/api/accounts/{checking}/reconcile");
        let (status, response) = send(&app, Method::POST, &uri, Some(body(0, &[txn]))).await;
        assert_eq!(
            (status, response["error"].clone()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                json!(
                    "The cleared balance -$200.82 doesn't match the statement balance $0.00 \
                     (difference $200.82)"
                )
            )
        );
    }

    #[tokio::test]
    async fn a_transaction_not_on_the_account_is_422() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (txn, checking) = seeded(&app).await;
        let uri = format!("/api/accounts/{checking}/reconcile");
        let (status, _) = send(
            &app,
            Method::POST,
            &uri,
            Some(body(-20_082, &[txn, txn + 1000])),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn another_users_account_is_404() {
        let db = TestDb::new().await;
        let alice = app(&db).await;
        let (txn, checking) = seeded(&alice).await;
        db.user("bob").await;
        let bob = with_token(
            router(db.store()),
            &sign_in(&router(db.store()), "bob").await,
        );
        let uri = format!("/api/accounts/{checking}/reconcile");
        let (status, _) = send(&bob, Method::POST, &uri, Some(body(-20_082, &[txn]))).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}
mod limits {
    use super::*;
    use axum::extract::ConnectInfo;
    use std::net::SocketAddr;
    use txn_core::messages::{BAD_LOGIN, too_many_sign_ins};

    /// Signs in as `username` with `password`, from peer `ip` and with an
    /// optional `X-Forwarded-For` header.
    async fn attempt(
        app: &Router,
        username: &str,
        password: &str,
        ip: &str,
        forwarded: Option<&str>,
    ) -> axum::response::Response {
        let addr: SocketAddr = format!("{ip}:4000").parse().unwrap();
        let mut builder = Request::builder()
            .method(Method::POST)
            .uri("/api/session")
            .header(header::CONTENT_TYPE, "application/json")
            .extension(ConnectInfo(addr));
        if let Some(forwarded) = forwarded {
            builder = builder.header("x-forwarded-for", forwarded);
        }
        let body = Body::from(credentials(username, password).to_string());
        app.clone()
            .oneshot(builder.body(body).unwrap())
            .await
            .unwrap()
    }

    async fn wrong(app: &Router, username: &str, ip: &str) -> StatusCode {
        attempt(app, username, "wrong-password", ip, None)
            .await
            .status()
    }

    async fn right(app: &Router, username: &str, ip: &str) -> StatusCode {
        attempt(app, username, TEST_PASSWORD, ip, None)
            .await
            .status()
    }

    #[tokio::test]
    async fn five_wrong_passwords_lock_the_username_with_retry_after() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        for _ in 0..5 {
            assert_eq!(
                wrong(&app, "alice", "192.0.2.1").await,
                StatusCode::UNAUTHORIZED
            );
        }
        let response = attempt(&app, "alice", TEST_PASSWORD, "192.0.2.1", None).await;
        assert_eq!(response.headers()[header::RETRY_AFTER], "60");
        let (status, body) = json_body(response).await;
        assert_eq!(
            (status, body),
            (
                StatusCode::TOO_MANY_REQUESTS,
                json!({ "error": too_many_sign_ins(60) })
            )
        );
    }

    #[tokio::test]
    async fn four_wrong_passwords_do_not_lock() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        for _ in 0..4 {
            wrong(&app, "alice", "192.0.2.1").await;
        }
        assert_eq!(right(&app, "alice", "192.0.2.1").await, StatusCode::OK);
    }

    #[tokio::test]
    async fn a_lock_is_the_same_for_every_address_and_case() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        for _ in 0..5 {
            wrong(&app, "alice", "192.0.2.1").await;
        }
        assert_eq!(
            right(&app, "ALICE", "192.0.2.77").await,
            StatusCode::TOO_MANY_REQUESTS
        );
    }

    #[tokio::test]
    async fn another_user_from_another_address_still_signs_in() {
        let db = TestDb::new().await;
        db.user("alice").await;
        db.user("bob").await;
        let app = router(db.store());
        for _ in 0..5 {
            wrong(&app, "alice", "192.0.2.1").await;
        }
        assert_eq!(right(&app, "bob", "192.0.2.2").await, StatusCode::OK);
    }

    #[tokio::test]
    async fn unknown_usernames_lock_the_same_way() {
        let db = TestDb::new().await;
        let app = router(db.store());
        for _ in 0..5 {
            wrong(&app, "nobody", "192.0.2.1").await;
        }
        let (status, body) =
            json_body(attempt(&app, "nobody", TEST_PASSWORD, "192.0.2.1", None).await).await;
        assert_eq!(
            (status, body),
            (
                StatusCode::TOO_MANY_REQUESTS,
                json!({ "error": too_many_sign_ins(60) })
            )
        );
    }

    #[tokio::test]
    async fn a_refused_request_does_not_change_the_wrong_password_answer() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        for _ in 0..5 {
            wrong(&app, "alice", "192.0.2.1").await;
        }
        assert_eq!(
            wrong(&app, "alice", "192.0.2.1").await,
            StatusCode::TOO_MANY_REQUESTS
        );
    }

    #[tokio::test]
    async fn a_successful_sign_in_clears_the_failures() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        for _ in 0..4 {
            wrong(&app, "alice", "192.0.2.1").await;
        }
        right(&app, "alice", "192.0.2.1").await;
        for _ in 0..4 {
            wrong(&app, "alice", "192.0.2.1").await;
        }
        assert_eq!(right(&app, "alice", "192.0.2.1").await, StatusCode::OK);
    }

    #[tokio::test]
    async fn twenty_failures_from_one_address_lock_it_for_every_username() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        for n in 0..20 {
            wrong(&app, &format!("nobody{n}"), "192.0.2.1").await;
        }
        assert_eq!(
            right(&app, "alice", "192.0.2.1").await,
            StatusCode::TOO_MANY_REQUESTS
        );
        assert_eq!(right(&app, "alice", "192.0.2.2").await, StatusCode::OK);
    }

    #[tokio::test]
    async fn forwarded_for_is_ignored_without_trust_proxy() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        for n in 0..20 {
            let forwarded = format!("203.0.113.{n}");
            attempt(
                &app,
                &format!("nobody{n}"),
                "x",
                "192.0.2.1",
                Some(&forwarded),
            )
            .await;
        }
        let response = attempt(
            &app,
            "alice",
            TEST_PASSWORD,
            "192.0.2.1",
            Some("203.0.113.200"),
        )
        .await;
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    }

    #[tokio::test]
    async fn forwarded_for_names_the_client_with_trust_proxy() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router_with(AppState::new(db.store()).with_trust_proxy(true));
        for n in 0..20 {
            let forwarded = "6.6.6.6, 203.0.113.9";
            attempt(
                &app,
                &format!("nobody{n}"),
                "x",
                "192.0.2.1",
                Some(forwarded),
            )
            .await;
        }
        let blocked = attempt(
            &app,
            "alice",
            TEST_PASSWORD,
            "192.0.2.1",
            Some("1.1.1.1, 203.0.113.9"),
        )
        .await;
        let other = attempt(
            &app,
            "alice",
            TEST_PASSWORD,
            "192.0.2.1",
            Some("1.1.1.1, 203.0.113.10"),
        )
        .await;
        assert_eq!(
            (blocked.status(), other.status()),
            (StatusCode::TOO_MANY_REQUESTS, StatusCode::OK)
        );
    }

    #[tokio::test]
    async fn wrong_current_passwords_lock_change_password() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        let token = sign_in(&app, "alice").await;
        for _ in 0..5 {
            let response = respond_bearer(
                &app,
                Method::PUT,
                "/api/password",
                Some(json!({ "current": "nope", "new": "brand-new-pw" })),
                &token,
            )
            .await;
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        }
        let response = respond_bearer(
            &app,
            Method::PUT,
            "/api/password",
            Some(json!({ "current": TEST_PASSWORD, "new": "brand-new-pw" })),
            &token,
        )
        .await;
        assert_eq!(response.headers()[header::RETRY_AFTER], "60");
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    }

    #[tokio::test]
    async fn wrong_current_passwords_also_lock_sign_in_for_that_user() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        let token = sign_in(&app, "alice").await;
        for _ in 0..5 {
            respond_bearer(
                &app,
                Method::PUT,
                "/api/password",
                Some(json!({ "current": "nope", "new": "brand-new-pw" })),
                &token,
            )
            .await;
        }
        assert_eq!(
            right(&app, "alice", "192.0.2.1").await,
            StatusCode::TOO_MANY_REQUESTS
        );
    }

    #[tokio::test]
    async fn below_the_limit_a_wrong_password_still_says_bad_login() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        let (_, body) =
            json_body(attempt(&app, "alice", "wrong-password", "192.0.2.1", None).await).await;
        assert_eq!(body, json!({ "error": BAD_LOGIN }));
    }

    async fn post_with_password(
        app: &Router,
        token: &str,
        uri: &str,
        password: &str,
    ) -> axum::response::Response {
        let body = if uri == "/api/restore" {
            let backup =
                json_body(respond_bearer(app, Method::GET, "/api/backup", None, token).await)
                    .await
                    .1;
            json!({ "password": password, "backup": backup })
        } else {
            json!({ "password": password })
        };
        respond_bearer(app, Method::POST, uri, Some(body), token).await
    }

    async fn wrong_passwords_lock(uri: &str) -> (StatusCode, StatusCode) {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        let token = sign_in(&app, "alice").await;
        for _ in 0..5 {
            let response = post_with_password(&app, &token, uri, "nope").await;
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        }
        let locked = post_with_password(&app, &token, uri, TEST_PASSWORD).await;
        (locked.status(), right(&app, "alice", "192.0.2.1").await)
    }

    #[tokio::test]
    async fn wrong_passwords_lock_reset_and_sign_in() {
        assert_eq!(
            wrong_passwords_lock("/api/data/reset").await,
            (StatusCode::TOO_MANY_REQUESTS, StatusCode::TOO_MANY_REQUESTS)
        );
    }

    #[tokio::test]
    async fn wrong_passwords_lock_restore_and_sign_in() {
        assert_eq!(
            wrong_passwords_lock("/api/restore").await,
            (StatusCode::TOO_MANY_REQUESTS, StatusCode::TOO_MANY_REQUESTS)
        );
    }

    #[tokio::test]
    async fn a_right_reset_password_clears_the_count() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        let token = sign_in(&app, "alice").await;
        for _ in 0..4 {
            post_with_password(&app, &token, "/api/data/reset", "nope").await;
        }
        post_with_password(&app, &token, "/api/data/reset", TEST_PASSWORD).await;
        for _ in 0..4 {
            post_with_password(&app, &token, "/api/data/reset", "nope").await;
        }
        assert_eq!(right(&app, "alice", "192.0.2.1").await, StatusCode::OK);
    }
}

mod undo {
    use super::*;

    /// Creates and deletes category "Gas", taking one restore point.
    async fn delete_gas(app: &Router) {
        let id = create_category(app, "Gas").await;
        let (status, body) =
            send(app, Method::DELETE, &format!("/api/categories/{id}"), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    #[tokio::test]
    async fn lists_restore_points_newest_first() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        delete_gas(&app).await;
        create_category(&app, "Food").await;
        let points = get(&app, "/api/undo").await;
        assert_eq!(
            (
                points.as_array().unwrap().len(),
                points[0]["kind"].clone(),
                points[0]["label"].clone(),
                points[0]["changes_since"].clone()
            ),
            (
                1,
                json!("delete_category"),
                json!("Deleted category \"Gas\""),
                json!(1)
            )
        );
    }

    #[tokio::test]
    async fn empty_list_without_bulk_changes() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_category(&app, "Food").await;
        assert_eq!(get(&app, "/api/undo").await, json!([]));
    }

    #[tokio::test]
    async fn undo_puts_the_data_back() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        delete_gas(&app).await;
        let points = get(&app, "/api/undo").await;
        let uri = format!("/api/undo/{}", points[0]["id"]);
        let (status, summary) = send(&app, Method::POST, &uri, None).await;
        assert_eq!(
            (status, summary["point"]["label"].clone()),
            (StatusCode::OK, json!("Deleted category \"Gas\""))
        );
        let names: Vec<Value> = get(&app, "/api/categories")
            .await
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].clone())
            .collect();
        assert_eq!(names, [json!("Gas"), json!("Other"), json!("Start")]);
        assert_eq!(get(&app, "/api/undo").await, json!([]));
    }

    #[tokio::test]
    async fn missing_point_is_not_found() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, _) = send(&app, Method::POST, "/api/undo/999", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn another_users_point_is_not_found() {
        let db = TestDb::new().await;
        db.user("bob").await;
        let alice = app(&db).await;
        let bob = with_token(
            router(db.store()),
            &sign_in(&router(db.store()), "bob").await,
        );
        delete_gas(&alice).await;
        let points = get(&alice, "/api/undo").await;
        let uri = format!("/api/undo/{}", points[0]["id"]);
        let (status, _) = send(&bob, Method::POST, &uri, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(get(&bob, "/api/undo").await, json!([]));
    }

    #[tokio::test]
    async fn needs_a_session() {
        let db = TestDb::new().await;
        let app = router(db.store());
        let (status, _) = send(&app, Method::GET, "/api/undo", None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn import_label_uses_the_file_name() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let batch = json!({
            "transactions": [txn_body("Utilities")],
            "file_name": "bank.csv",
        });
        let (status, body) =
            send(&app, Method::POST, "/api/transactions/import", Some(batch)).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        let points = get(&app, "/api/undo").await;
        assert_eq!(
            points[0]["label"],
            json!("Imported 1 transaction from \"bank.csv\"")
        );
    }
}

mod this_and_later {
    use super::*;

    async fn on(app: &Router, date: &str) -> Value {
        let mut body = txn_body("Utilities");
        body["date"] = json!(date);
        let (status, txn) = send(app, Method::POST, "/api/transactions", Some(body)).await;
        assert_eq!(status, StatusCode::CREATED, "{txn}");
        txn
    }

    #[tokio::test]
    async fn copies_the_amount_to_later_matches_only() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let october = on(&app, "2026-10-24").await;
        let november = on(&app, "2026-11-24").await;
        let december = on(&app, "2026-12-24").await;
        let mut draft = txn_body("Utilities");
        draft["amount"] = json!(30_000);
        let body = json!({
            "draft": draft,
            "bulk": { "ids": [october["id"], december["id"]], "amount": 30_000 },
            "scope": "this_and_later",
        });
        let uri = format!("/api/transactions/{}/matching", november["id"]);
        let (status, response) = send(&app, Method::PUT, &uri, Some(body)).await;
        assert_eq!(
            (status, response["matching"].clone()),
            (StatusCode::OK, json!(1))
        );
        let amounts: Vec<Value> = get(&app, "/api/transactions")
            .await
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["amount"].clone())
            .collect();
        assert_eq!(amounts, [json!(30_000), json!(30_000), json!(20_082)]);
    }

    #[tokio::test]
    async fn without_a_scope_the_amount_is_not_copied() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let first = on(&app, "2026-10-24").await;
        let second = on(&app, "2026-11-24").await;
        let body = json!({
            "draft": txn_body("Utilities"),
            "bulk": { "ids": [second["id"]], "amount": 1, "category": "Power" },
        });
        let uri = format!("/api/transactions/{}/matching", first["id"]);
        let (status, _) = send(&app, Method::PUT, &uri, Some(body)).await;
        assert_eq!(status, StatusCode::OK);
        let txns = get(&app, "/api/transactions").await;
        assert_eq!(
            (
                txns[0]["amount"].clone(),
                txns[0]["category"]["name"].clone()
            ),
            (json!(20_082), json!("Power"))
        );
    }
}

mod signed_in_devices {
    use super::*;

    /// Signs "alice" in with `agent` as the `User-Agent` and returns the token.
    async fn sign_in_as(app: &Router, agent: &str) -> String {
        let response = respond_with(
            app,
            Method::POST,
            "/api/session",
            Some(credentials("alice", TEST_PASSWORD)),
            &[(header::USER_AGENT, agent)],
        )
        .await;
        let (status, body) = json_body(response).await;
        assert_eq!(status, StatusCode::OK, "sign in failed: {body}");
        body["token"].as_str().unwrap().to_owned()
    }

    async fn list(app: &Router, token: &str) -> (StatusCode, Value) {
        json_body(respond_bearer(app, Method::GET, "/api/sessions", None, token).await).await
    }

    #[tokio::test]
    async fn lists_each_session_labelled_from_its_user_agent() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        sign_in_as(&app, "txn-tui/0.1.0").await;
        let token = sign_in_as(
            &app,
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:133.0) Gecko/20100101 Firefox/133.0",
        )
        .await;
        let (_, body) = list(&app, &token).await;
        let rows: Vec<(String, bool)> = body
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["label"].as_str().unwrap().to_owned(),
                    row["current"].as_bool().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("Firefox on Windows".to_owned(), true),
                ("Terminal (txn-tui)".to_owned(), false)
            ]
        );
    }

    #[tokio::test]
    async fn listing_needs_a_session() {
        let db = TestDb::new().await;
        let app = router(db.store());
        let (status, _) = send(&app, Method::GET, "/api/sessions", None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn signing_out_the_others_keeps_this_one() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = router(db.store());
        let other = sign_in_as(&app, "txn-tui/0.1.0").await;
        let current = sign_in_as(&app, "txn-desktop/0.1.0").await;
        let (status, body) =
            json_body(respond_bearer(&app, Method::DELETE, "/api/sessions", None, &current).await)
                .await;
        let (other_status, _) = list(&app, &other).await;
        let (current_status, _) = list(&app, &current).await;
        assert_eq!(
            (status, body, other_status, current_status),
            (
                StatusCode::OK,
                json!({ "ended": 1 }),
                StatusCode::UNAUTHORIZED,
                StatusCode::OK
            )
        );
    }

    #[tokio::test]
    async fn signing_out_the_others_leaves_other_users_alone() {
        let db = TestDb::new().await;
        db.user("alice").await;
        db.user("bob").await;
        let app = router(db.store());
        let bobs = sign_in(&app, "bob").await;
        let current = sign_in_as(&app, "txn-tui/0.1.0").await;
        respond_bearer(&app, Method::DELETE, "/api/sessions", None, &current).await;
        let (status, _) = list(&app, &bobs).await;
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test]
    async fn signing_out_the_others_needs_a_session() {
        let db = TestDb::new().await;
        let app = router(db.store());
        let (status, _) = send(&app, Method::DELETE, "/api/sessions", None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
}

mod automatic_backups {
    use super::*;
    use chrono::Utc;

    /// Runs the server's background check once, now.
    async fn take(db: &TestDb) -> txn_core::AutoBackupRun {
        txn_server::auto_backups::run_once(&db.store(), Utc::now())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn the_background_check_backs_up_every_user_once_a_day() {
        let db = TestDb::new().await;
        db.user("alice").await;
        db.user("bob").await;
        let first = take(&db).await.taken;
        let again = take(&db).await.taken;
        assert_eq!((first, again), (2, 0));
    }

    #[tokio::test]
    async fn lists_them_with_their_counts() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_category(&app, "Food").await;
        take(&db).await;
        let list = get(&app, "/api/backups/automatic").await;
        assert_eq!(
            (
                list.as_array().unwrap().len(),
                list[0]["counts"]["categories"].clone()
            ),
            (1, json!(3))
        );
    }

    #[tokio::test]
    async fn downloads_one_as_a_backup_that_restores() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        create_category(&app, "Food").await;
        take(&db).await;
        let list = get(&app, "/api/backups/automatic").await;
        let backup = get(&app, &format!("/api/backups/automatic/{}", list[0]["id"])).await;
        let (status, _) = send(
            &app,
            Method::POST,
            "/api/data/reset",
            Some(json!({ "password": TEST_PASSWORD })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, summary) = send(
            &app,
            Method::POST,
            "/api/restore",
            Some(json!({ "password": TEST_PASSWORD, "backup": backup })),
        )
        .await;
        assert_eq!(
            (status, summary["restored"]["categories"].clone()),
            (StatusCode::OK, json!(3))
        );
        assert_eq!(
            get(&app, "/api/backups/automatic")
                .await
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn another_users_is_not_found() {
        let db = TestDb::new().await;
        db.user("bob").await;
        let alice = app(&db).await;
        let bob = with_token(
            router(db.store()),
            &sign_in(&router(db.store()), "bob").await,
        );
        take(&db).await;
        let list = get(&alice, "/api/backups/automatic").await;
        let uri = format!("/api/backups/automatic/{}", list[0]["id"]);
        let (status, _) = send(&bob, Method::GET, &uri, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(
            get(&bob, "/api/backups/automatic")
                .await
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn a_missing_one_is_not_found() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, _) = send(&app, Method::GET, "/api/backups/automatic/999", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn needs_a_session() {
        let db = TestDb::new().await;
        let app = router(db.store());
        let (status, _) = send(&app, Method::GET, "/api/backups/automatic", None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn reading_them_leaves_the_versions() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let before = get(&app, "/api/version").await;
        take(&db).await;
        get(&app, "/api/backups/automatic").await;
        assert_eq!(get(&app, "/api/version").await, before);
    }
}

mod repeat_suggestions {
    use super::*;
    use chrono::{Datelike, Months, NaiveDate};

    /// The 1st of this month and the two before, oldest first.
    fn months() -> Vec<String> {
        let today = chrono::Local::now().date_naive();
        let first = NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap();
        (0..3)
            .rev()
            .map(|back| (first - Months::new(back)).to_string())
            .collect()
    }

    /// Rent paid on the 1st of the last three months.
    async fn pay_rent(app: &Router) {
        for date in months() {
            let body = json!({
                "date": date,
                "memo": "Rent",
                "amount": 120_000,
                "category": "Housing",
                "from_account": "Checking",
                "to_account": "Landlord",
            });
            let (status, saved) = send(app, Method::POST, "/api/transactions", Some(body)).await;
            assert_eq!(status, StatusCode::CREATED, "{saved}");
        }
    }

    async fn suggestion(app: &Router) -> txn_core::RepeatSuggestion {
        let snapshot: txn_core::Snapshot =
            serde_json::from_value(get(app, "/api/snapshot").await).unwrap();
        let today = chrono::Local::now().date_naive();
        snapshot.repeat_suggestions(today).remove(0)
    }

    #[tokio::test]
    async fn accepting_saves_the_repeat_with_its_past() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        pay_rent(&app).await;
        let accept = serde_json::to_value(suggestion(&app).await.accept()).unwrap();
        let (status, body) =
            send(&app, Method::POST, "/api/repeats/suggestions", Some(accept)).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(body["attached"], 3);
        assert_eq!(body["repeat"]["start"], json!(months()[0]));
    }

    #[tokio::test]
    async fn accepting_another_users_transactions_is_not_found() {
        let db = TestDb::new().await;
        let alice = app(&db).await;
        pay_rent(&alice).await;
        let accept = serde_json::to_value(suggestion(&alice).await.accept()).unwrap();
        db.user("bob").await;
        let bob = router(db.store());
        let token = sign_in(&bob, "bob").await;
        let bob = with_token(bob, &token);
        let (status, _) = send(&bob, Method::POST, "/api/repeats/suggestions", Some(accept)).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn dismissing_answers_the_key_and_the_snapshot_lists_it() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, body) = send(
            &app,
            Method::POST,
            "/api/repeats/suggestions/dismissed",
            Some(json!({ "memo": " Rent ", "amount": 120_000 })),
        )
        .await;
        let snapshot = get(&app, "/api/snapshot").await;
        let key = json!({ "memo": "rent", "amount": 120_000 });
        assert_eq!(
            (status, &body, &snapshot["dismissed_suggestions"]),
            (StatusCode::OK, &key, &json!([key]))
        );
    }

    #[tokio::test]
    async fn dismissing_a_blank_description_is_unprocessable() {
        let db = TestDb::new().await;
        let app = app(&db).await;
        let (status, _) = send(
            &app,
            Method::POST,
            "/api/repeats/suggestions/dismissed",
            Some(json!({ "memo": "  ", "amount": 1 })),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }
}
