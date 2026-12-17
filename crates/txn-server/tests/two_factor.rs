//! Two-factor sign-in through the API: the code step, recovery codes,
//! remembered devices, the limits on wrong codes, the settings routes and a
//! server without `TXN_SECRET_KEY`. Each test uses its own throwaway
//! [`TestDb`] on the test server.

#![expect(clippy::unwrap_used, reason = "test helpers panic on setup failure")]

use std::net::SocketAddr;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode, header};
use chrono::Utc;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use txn_core::messages::{BAD_LOGIN, MISSING_SECRET_KEY, SIGN_IN_AGAIN, WRONG_CODE};
use txn_core::testing::{TEST_PASSWORD, TestDb, TwoFactorFixture, test_secret_key, totp_code};
use txn_server::{AppState, router_with};

struct Reply {
    status: StatusCode,
    body: Value,
    cookies: Vec<String>,
}

impl Reply {
    /// The `name=value` part of the `Set-Cookie` for `name`, if set.
    fn cookie(&self, name: &str) -> Option<String> {
        self.cookies
            .iter()
            .map(|cookie| cookie.split(';').next().unwrap().to_owned())
            .find(|pair| pair.starts_with(&format!("{name}=")))
    }

    fn error(&self) -> &str {
        self.body["error"].as_str().unwrap_or_default()
    }
}

/// Sends a request from 10.0.0.1 with an optional body and extra headers.
async fn call(
    app: &Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
    headers: &[(header::HeaderName, &str)],
) -> Reply {
    let addr: SocketAddr = "10.0.0.1:5000".parse().unwrap();
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .extension(ConnectInfo(addr));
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
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let cookies = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|value| value.to_str().unwrap().to_owned())
        .collect();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    Reply {
        status,
        body,
        cookies,
    }
}

async fn bearer(
    app: &Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
    token: &str,
) -> Reply {
    let auth = format!("Bearer {token}");
    call(app, method, uri, body, &[(header::AUTHORIZATION, &auth)]).await
}

fn app(db: &TestDb) -> Router {
    router_with(AppState::new(db.store()).with_secret_key(Some(test_secret_key())))
}

fn app_without_key(db: &TestDb) -> Router {
    router_with(AppState::new(db.store()))
}

/// "alice" with two-factor sign-in on.
async fn alice_with_2fa(db: &TestDb) -> TwoFactorFixture {
    let (alice, _) = db.user("alice").await;
    db.enable_two_factor(alice.id).await
}

async fn password_step(app: &Router, username: &str, device: Option<&str>) -> Reply {
    let mut body = json!({ "username": username, "password": TEST_PASSWORD });
    if let Some(device) = device {
        body["device"] = json!(device);
    }
    call(app, Method::POST, "/api/session", Some(body), &[]).await
}

async fn challenge(app: &Router) -> String {
    let reply = password_step(app, "alice", None).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body["two_factor"]["challenge"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn code_step(app: &Router, challenge: &str, code: &str, remember: bool) -> Reply {
    call(
        app,
        Method::POST,
        "/api/session/two-factor",
        Some(json!({ "challenge": challenge, "code": code, "remember": remember })),
        &[(header::USER_AGENT, "txn-tui/0.1.0")],
    )
    .await
}

fn now_code(fixture: &TwoFactorFixture) -> String {
    totp_code(&fixture.secret, Utc::now())
}

/// Signs alice in through both steps; returns (session token, device token).
async fn sign_in_with_code(
    app: &Router,
    fixture: &TwoFactorFixture,
    remember: bool,
) -> (String, Option<String>) {
    let challenge = challenge(app).await;
    let reply = code_step(app, &challenge, &now_code(fixture), remember).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    (
        reply.body["token"].as_str().unwrap().to_owned(),
        reply.body["device"].as_str().map(str::to_owned),
    )
}

mod sign_in {
    use super::*;

    #[tokio::test]
    async fn without_two_factor_gives_a_session() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let reply = password_step(&app(&db), "alice", None).await;
        assert!(reply.body["token"].is_string(), "{}", reply.body);
    }

    #[tokio::test]
    async fn with_two_factor_asks_for_a_code() {
        let db = TestDb::new().await;
        alice_with_2fa(&db).await;
        let reply = password_step(&app(&db), "alice", None).await;
        assert!(
            reply.body["two_factor"]["challenge"].is_string() && reply.body["token"].is_null(),
            "{}",
            reply.body
        );
    }

    #[tokio::test]
    async fn the_password_step_sets_no_session_cookie() {
        let db = TestDb::new().await;
        alice_with_2fa(&db).await;
        let reply = password_step(&app(&db), "alice", None).await;
        assert_eq!(reply.cookie("txn_session"), None);
    }

    #[tokio::test]
    async fn a_wrong_password_is_still_a_bad_login() {
        let db = TestDb::new().await;
        alice_with_2fa(&db).await;
        let reply = call(
            &app(&db),
            Method::POST,
            "/api/session",
            Some(json!({ "username": "alice", "password": "wrong-password" })),
            &[],
        )
        .await;
        assert_eq!(
            (reply.status, reply.error()),
            (StatusCode::UNAUTHORIZED, BAD_LOGIN)
        );
    }

    #[tokio::test]
    async fn the_right_code_gives_a_session() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let app = app(&db);
        let (token, _) = sign_in_with_code(&app, &fixture, false).await;
        let reply = bearer(&app, Method::GET, "/api/version", None, &token).await;
        assert_eq!(reply.status, StatusCode::OK);
    }

    #[tokio::test]
    async fn the_code_step_sets_the_session_cookie() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let app = app(&db);
        let challenge = challenge(&app).await;
        let reply = code_step(&app, &challenge, &now_code(&fixture), false).await;
        assert!(reply.cookie("txn_session").is_some() && reply.cookie("txn_device").is_none());
    }

    #[tokio::test]
    async fn a_wrong_code_is_refused() {
        let db = TestDb::new().await;
        alice_with_2fa(&db).await;
        let app = app(&db);
        let challenge = challenge(&app).await;
        let reply = code_step(&app, &challenge, "000000", false).await;
        assert_eq!(
            (reply.status, reply.error()),
            (StatusCode::UNAUTHORIZED, WRONG_CODE)
        );
    }

    #[tokio::test]
    async fn an_unknown_challenge_signs_in_again() {
        let db = TestDb::new().await;
        alice_with_2fa(&db).await;
        let reply = code_step(&app(&db), "nope", "123456", false).await;
        assert_eq!(
            (reply.status, reply.error()),
            (StatusCode::UNAUTHORIZED, SIGN_IN_AGAIN)
        );
    }

    #[tokio::test]
    async fn an_expired_challenge_signs_in_again() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let app = app(&db);
        let challenge = challenge(&app).await;
        sqlx::query("UPDATE two_factor_challenges SET expires_at = now() - interval '1 second'")
            .execute(&db.pool())
            .await
            .unwrap();
        let reply = code_step(&app, &challenge, &now_code(&fixture), false).await;
        assert_eq!(reply.error(), SIGN_IN_AGAIN);
    }

    #[tokio::test]
    async fn wrong_codes_lock_the_user() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let app = app(&db);
        for _ in 0..5 {
            let challenge = challenge(&app).await;
            code_step(&app, &challenge, "000000", false).await;
        }
        let reply = password_step(&app, "alice", None).await;
        assert_eq!(
            reply.status,
            StatusCode::TOO_MANY_REQUESTS,
            "{}",
            reply.body
        );
        let _ = fixture;
    }

    #[tokio::test]
    async fn the_code_step_is_refused_while_locked() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let app = app(&db);
        let first = challenge(&app).await;
        for _ in 0..4 {
            code_step(&app, &first, "000000", false).await;
        }
        let second = challenge(&app).await;
        code_step(&app, &second, "000000", false).await;
        let reply = code_step(&app, &second, &now_code(&fixture), false).await;
        assert_eq!(
            reply.status,
            StatusCode::TOO_MANY_REQUESTS,
            "{}",
            reply.body
        );
    }

    #[tokio::test]
    async fn a_right_password_alone_does_not_clear_wrong_codes() {
        let db = TestDb::new().await;
        alice_with_2fa(&db).await;
        let app = app(&db);
        for _ in 0..4 {
            let challenge = challenge(&app).await;
            code_step(&app, &challenge, "000000", false).await;
        }
        // The fifth wrong code locks, although every password was right.
        let challenge = challenge(&app).await;
        code_step(&app, &challenge, "000000", false).await;
        let reply = password_step(&app, "alice", None).await;
        assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
    }

    #[tokio::test]
    async fn a_recovery_code_says_how_many_are_left() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let app = app(&db);
        let challenge = challenge(&app).await;
        let reply = code_step(&app, &challenge, &fixture.recovery_codes[0], false).await;
        assert_eq!(
            reply.body["recovery_codes_left"],
            json!(9),
            "{}",
            reply.body
        );
    }

    #[tokio::test]
    async fn a_code_omits_recovery_codes_left() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let app = app(&db);
        let challenge = challenge(&app).await;
        let reply = code_step(&app, &challenge, &now_code(&fixture), false).await;
        assert!(
            reply.body.get("recovery_codes_left").is_none(),
            "{}",
            reply.body
        );
    }
}

mod remembered_device {
    use super::*;

    #[tokio::test]
    async fn remember_gives_a_device_token_and_cookie() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let app = app(&db);
        let challenge = challenge(&app).await;
        let reply = code_step(&app, &challenge, &now_code(&fixture), true).await;
        let device = reply.body["device"].as_str().unwrap();
        assert_eq!(
            reply.cookie("txn_device"),
            Some(format!("txn_device={device}"))
        );
    }

    #[tokio::test]
    async fn the_device_cookie_is_http_only_strict_for_thirty_days() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let app = app(&db);
        let challenge = challenge(&app).await;
        let reply = code_step(&app, &challenge, &now_code(&fixture), true).await;
        let cookie = reply
            .cookies
            .iter()
            .find(|c| c.starts_with("txn_device="))
            .unwrap();
        assert!(
            cookie.contains("HttpOnly")
                && cookie.contains("SameSite=Strict")
                && cookie.contains("Max-Age=2592000"),
            "{cookie}"
        );
    }

    #[tokio::test]
    async fn a_remembered_device_skips_the_code() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let app = app(&db);
        let (_, device) = sign_in_with_code(&app, &fixture, true).await;
        let reply = password_step(&app, "alice", device.as_deref()).await;
        assert!(reply.body["token"].is_string(), "{}", reply.body);
    }

    #[tokio::test]
    async fn the_device_cookie_skips_the_code() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let app = app(&db);
        let (_, device) = sign_in_with_code(&app, &fixture, true).await;
        let cookie = format!("txn_device={}", device.unwrap());
        let reply = call(
            &app,
            Method::POST,
            "/api/session",
            Some(json!({ "username": "alice", "password": TEST_PASSWORD })),
            &[(header::COOKIE, &cookie)],
        )
        .await;
        assert!(reply.body["token"].is_string(), "{}", reply.body);
    }

    #[tokio::test]
    async fn a_device_of_another_user_is_ignored() {
        let db = TestDb::new().await;
        alice_with_2fa(&db).await;
        let (bob, _) = db.user("bob").await;
        let bobs = db.enable_two_factor(bob.id).await;
        let app = app(&db);
        let challenge = password_step(&app, "bob", None).await.body["two_factor"]["challenge"]
            .as_str()
            .unwrap()
            .to_owned();
        let reply = code_step(&app, &challenge, &totp_code(&bobs.secret, Utc::now()), true).await;
        let bobs_device = reply.body["device"].as_str().unwrap().to_owned();
        let reply = password_step(&app, "alice", Some(&bobs_device)).await;
        assert!(reply.body["two_factor"].is_object(), "{}", reply.body);
    }

    #[tokio::test]
    async fn an_expired_device_asks_for_a_code() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let app = app(&db);
        let (_, device) = sign_in_with_code(&app, &fixture, true).await;
        sqlx::query("UPDATE remembered_devices SET expires_at = now() - interval '1 second'")
            .execute(&db.pool())
            .await
            .unwrap();
        let reply = password_step(&app, "alice", device.as_deref()).await;
        assert!(reply.body["two_factor"].is_object(), "{}", reply.body);
    }

    #[tokio::test]
    async fn is_labelled_from_the_user_agent() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let app = app(&db);
        let (token, _) = sign_in_with_code(&app, &fixture, true).await;
        let reply = bearer(&app, Method::GET, "/api/two-factor", None, &token).await;
        assert_eq!(
            reply.body["devices"][0]["label"],
            json!("Terminal (txn-tui)")
        );
    }

    #[tokio::test]
    async fn the_session_marks_its_device_current() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let app = app(&db);
        let (token, _) = sign_in_with_code(&app, &fixture, true).await;
        let reply = bearer(&app, Method::GET, "/api/two-factor", None, &token).await;
        assert_eq!(reply.body["devices"][0]["current"], json!(true));
    }

    #[tokio::test]
    async fn a_session_without_it_is_not_current() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let app = app(&db);
        sign_in_with_code(&app, &fixture, true).await;
        // A recovery code: the authenticator's current step is used up.
        let challenge = challenge(&app).await;
        let reply = code_step(&app, &challenge, &fixture.recovery_codes[0], false).await;
        let other = reply.body["token"].as_str().unwrap().to_owned();
        let reply = bearer(&app, Method::GET, "/api/two-factor", None, &other).await;
        assert_eq!(reply.body["devices"][0]["current"], json!(false));
    }

    #[tokio::test]
    async fn changing_the_password_forgets_devices() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let app = app(&db);
        let (token, device) = sign_in_with_code(&app, &fixture, true).await;
        let reply = bearer(
            &app,
            Method::PUT,
            "/api/password",
            Some(json!({ "current": TEST_PASSWORD, "new": "a-new-password" })),
            &token,
        )
        .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT);
        let body = json!({ "username": "alice", "password": "a-new-password", "device": device });
        let reply = call(&app, Method::POST, "/api/session", Some(body), &[]).await;
        assert!(reply.body["two_factor"].is_object(), "{}", reply.body);
    }

    #[tokio::test]
    async fn forget_one() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let app = app(&db);
        let (token, device) = sign_in_with_code(&app, &fixture, true).await;
        let status = bearer(&app, Method::GET, "/api/two-factor", None, &token).await;
        let id = status.body["devices"][0]["id"].as_i64().unwrap();
        let uri = format!("/api/two-factor/devices/{id}");
        let reply = bearer(&app, Method::DELETE, &uri, None, &token).await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT);
        let reply = password_step(&app, "alice", device.as_deref()).await;
        assert!(reply.body["two_factor"].is_object(), "{}", reply.body);
    }

    #[tokio::test]
    async fn forgetting_a_missing_one_is_not_found() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let app = app(&db);
        let (token, _) = sign_in_with_code(&app, &fixture, false).await;
        let reply = bearer(
            &app,
            Method::DELETE,
            "/api/two-factor/devices/999",
            None,
            &token,
        )
        .await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn forget_all_clears_the_cookie() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let app = app(&db);
        let (token, device) = sign_in_with_code(&app, &fixture, true).await;
        let reply = bearer(
            &app,
            Method::DELETE,
            "/api/two-factor/devices",
            None,
            &token,
        )
        .await;
        assert_eq!(
            (reply.status, reply.cookie("txn_device")),
            (StatusCode::NO_CONTENT, Some("txn_device=".to_owned()))
        );
        let reply = password_step(&app, "alice", device.as_deref()).await;
        assert!(reply.body["two_factor"].is_object(), "{}", reply.body);
    }
}

mod settings {
    use super::*;

    async fn signed_in(app: &Router) -> String {
        let reply = password_step(app, "alice", None).await;
        reply.body["token"].as_str().unwrap().to_owned()
    }

    async fn post(app: &Router, uri: &str, body: Value, token: &str) -> Reply {
        bearer(app, Method::POST, uri, Some(body), token).await
    }

    #[tokio::test]
    async fn status_needs_a_session() {
        let db = TestDb::new().await;
        let reply = call(&app(&db), Method::GET, "/api/two-factor", None, &[]).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn status_starts_off() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = app(&db);
        let token = signed_in(&app).await;
        let reply = bearer(&app, Method::GET, "/api/two-factor", None, &token).await;
        assert_eq!(
            reply.body,
            json!({ "enabled": false, "recovery_codes_left": 0, "devices": [] })
        );
    }

    #[tokio::test]
    async fn setup_needs_the_password() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = app(&db);
        let token = signed_in(&app).await;
        let reply = post(
            &app,
            "/api/two-factor/setup",
            json!({ "password": "wrong-pw" }),
            &token,
        )
        .await;
        assert_eq!(
            (reply.status, reply.error()),
            (StatusCode::UNAUTHORIZED, BAD_LOGIN)
        );
    }

    #[tokio::test]
    async fn setup_then_enable_turns_it_on() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = app(&db);
        let token = signed_in(&app).await;
        let setup = post(
            &app,
            "/api/two-factor/setup",
            json!({ "password": TEST_PASSWORD }),
            &token,
        )
        .await;
        let secret = setup.body["secret"].as_str().unwrap();
        let code = totp_code(secret, Utc::now());
        let enabled = post(
            &app,
            "/api/two-factor/enable",
            json!({ "code": code }),
            &token,
        )
        .await;
        let status = bearer(&app, Method::GET, "/api/two-factor", None, &token).await;
        assert_eq!(
            (
                enabled.body["recovery_codes"].as_array().unwrap().len(),
                status.body["enabled"].clone()
            ),
            (10, json!(true))
        );
    }

    #[tokio::test]
    async fn setup_gives_the_otpauth_uri() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = app(&db);
        let token = signed_in(&app).await;
        let setup = post(
            &app,
            "/api/two-factor/setup",
            json!({ "password": TEST_PASSWORD }),
            &token,
        )
        .await;
        assert!(
            setup.body["uri"]
                .as_str()
                .unwrap()
                .starts_with("otpauth://totp/Transactions:alice?secret=")
        );
    }

    #[tokio::test]
    async fn enable_with_a_wrong_code_is_unprocessable() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = app(&db);
        let token = signed_in(&app).await;
        post(
            &app,
            "/api/two-factor/setup",
            json!({ "password": TEST_PASSWORD }),
            &token,
        )
        .await;
        let reply = post(
            &app,
            "/api/two-factor/enable",
            json!({ "code": "000000" }),
            &token,
        )
        .await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            reply.body
        );
    }

    #[tokio::test]
    async fn enable_without_setup_is_a_conflict() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = app(&db);
        let token = signed_in(&app).await;
        let reply = post(
            &app,
            "/api/two-factor/enable",
            json!({ "code": "000000" }),
            &token,
        )
        .await;
        assert_eq!(reply.status, StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn disable_turns_it_off() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let app = app(&db);
        let (token, _) = sign_in_with_code(&app, &fixture, false).await;
        let reply = post(
            &app,
            "/api/two-factor/disable",
            json!({ "password": TEST_PASSWORD }),
            &token,
        )
        .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT);
        let reply = password_step(&app, "alice", None).await;
        assert!(reply.body["token"].is_string(), "{}", reply.body);
    }

    #[tokio::test]
    async fn disable_needs_the_password() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let app = app(&db);
        let (token, _) = sign_in_with_code(&app, &fixture, false).await;
        let reply = post(
            &app,
            "/api/two-factor/disable",
            json!({ "password": "wrong-pw" }),
            &token,
        )
        .await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn new_recovery_codes_replace_the_old() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let app = app(&db);
        let (token, _) = sign_in_with_code(&app, &fixture, false).await;
        let reply = post(
            &app,
            "/api/two-factor/recovery-codes",
            json!({ "password": TEST_PASSWORD }),
            &token,
        )
        .await;
        assert_eq!(reply.body["recovery_codes"].as_array().unwrap().len(), 10);
        let challenge = challenge(&app).await;
        let reply = code_step(&app, &challenge, &fixture.recovery_codes[0], false).await;
        assert_eq!(reply.error(), WRONG_CODE);
    }

    #[tokio::test]
    async fn new_recovery_codes_need_it_on() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = app(&db);
        let token = signed_in(&app).await;
        let reply = post(
            &app,
            "/api/two-factor/recovery-codes",
            json!({ "password": TEST_PASSWORD }),
            &token,
        )
        .await;
        assert_eq!(reply.status, StatusCode::CONFLICT);
    }
}

mod missing_key {
    use super::*;

    #[tokio::test]
    async fn a_user_with_two_factor_cannot_get_a_code_step() {
        let db = TestDb::new().await;
        alice_with_2fa(&db).await;
        let reply = password_step(&app_without_key(&db), "alice", None).await;
        assert_eq!(
            (reply.status, reply.error()),
            (StatusCode::SERVICE_UNAVAILABLE, MISSING_SECRET_KEY)
        );
    }

    #[tokio::test]
    async fn a_user_without_two_factor_signs_in() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let reply = password_step(&app_without_key(&db), "alice", None).await;
        assert!(reply.body["token"].is_string(), "{}", reply.body);
    }

    #[tokio::test]
    async fn setup_is_refused() {
        let db = TestDb::new().await;
        db.user("alice").await;
        let app = app_without_key(&db);
        let token = password_step(&app, "alice", None).await.body["token"]
            .as_str()
            .unwrap()
            .to_owned();
        let reply = bearer(
            &app,
            Method::POST,
            "/api/two-factor/setup",
            Some(json!({ "password": TEST_PASSWORD })),
            &token,
        )
        .await;
        assert_eq!(
            (reply.status, reply.error()),
            (StatusCode::SERVICE_UNAVAILABLE, MISSING_SECRET_KEY)
        );
    }

    #[tokio::test]
    async fn a_remembered_device_still_signs_in() {
        let db = TestDb::new().await;
        let fixture = alice_with_2fa(&db).await;
        let (_, device) = sign_in_with_code(&app(&db), &fixture, true).await;
        let reply = password_step(&app_without_key(&db), "alice", device.as_deref()).await;
        assert!(reply.body["token"].is_string(), "{}", reply.body);
    }
}
