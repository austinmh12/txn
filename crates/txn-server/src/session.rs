//! Sessions: who is signed in on each request.
//!
//! `POST /api/session` checks the username and password and starts a session
//! in the database ([`Store::create_session`]). Its token goes back in the
//! JSON body (terminal and desktop send it as `Authorization: Bearer <token>`)
//! and in the `HttpOnly` [`SESSION_COOKIE`] (the web app). Sessions survive a
//! server restart and end on sign out or after
//! [`SESSION_IDLE_DAYS`](txn_core::SESSION_IDLE_DAYS) days unused.
//!
//! Every other route takes the [`Session`] extractor, which answers 401
//! [`NOT_SIGNED_IN`](txn_core::messages::NOT_SIGNED_IN) when the token is
//! missing, unknown or expired, and otherwise hands the handler a
//! [`UserStore`] scoped to the signed-in user.

use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use axum::extract::FromRequestParts;
use axum::http::header::{AUTHORIZATION, COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue};
use txn_core::api::{DEVICE_COOKIE, SESSION_COOKIE};
use txn_core::two_factor::REMEMBER_DEVICE_DAYS;
use txn_core::{SecretKey, Store, User, UserStore};

use crate::error::ApiError;
use crate::throttle::SignInLimits;

/// Router state: the database, how session cookies are written, the
/// sign-in limits and the key for two-factor secrets.
#[derive(Debug, Clone)]
pub struct AppState {
    store: Store,
    secure_cookies: bool,
    trust_proxy: bool,
    limits: Arc<Mutex<SignInLimits>>,
    secret_key: Option<Arc<SecretKey>>,
}

impl AppState {
    /// State over `store`, with cookies not marked `Secure`.
    #[must_use]
    pub fn new(store: Store) -> Self {
        Self {
            store,
            secure_cookies: false,
            trust_proxy: false,
            limits: Arc::default(),
            secret_key: None,
        }
    }

    /// The key two-factor secrets are encrypted with (`TXN_SECRET_KEY`).
    /// Without one, setting up two-factor sign-in and its code step answer
    /// 503 [`MISSING_SECRET_KEY`](txn_core::messages::MISSING_SECRET_KEY).
    #[must_use]
    pub fn with_secret_key(mut self, key: Option<SecretKey>) -> Self {
        self.secret_key = key.map(Arc::new);
        self
    }

    /// The two-factor key, if the server has one.
    #[must_use]
    pub fn secret_key(&self) -> Option<&SecretKey> {
        self.secret_key.as_deref()
    }

    /// Marks the session cookie `Secure` (only sent over HTTPS). Set it when
    /// the server sits behind an HTTPS proxy (`TXN_SECURE_COOKIES=true`).
    #[must_use]
    pub fn with_secure_cookies(mut self, secure: bool) -> Self {
        self.secure_cookies = secure;
        self
    }

    /// Reads the client address from the last `X-Forwarded-For` entry
    /// instead of the connection's peer (`TXN_TRUST_PROXY=true`). Only set it
    /// behind a reverse proxy that appends the address it saw.
    #[must_use]
    pub fn with_trust_proxy(mut self, trust: bool) -> Self {
        self.trust_proxy = trust;
        self
    }

    /// Whether `X-Forwarded-For` is trusted for the client address.
    #[must_use]
    pub fn trust_proxy(&self) -> bool {
        self.trust_proxy
    }

    /// The wrong-password counts and locks, shared by every clone of the
    /// state. Never hold the guard across an `.await`.
    pub fn limits(&self) -> MutexGuard<'_, SignInLimits> {
        self.limits.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The database.
    #[must_use]
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Whether session cookies are marked `Secure`.
    #[must_use]
    pub fn secure_cookies(&self) -> bool {
        self.secure_cookies
    }
}

/// The signed-in user of a request, their data and the session token used.
/// Rejects with 401 [`NOT_SIGNED_IN`](txn_core::messages::NOT_SIGNED_IN)
/// when there is no live session.
#[derive(Debug, Clone)]
pub struct Session {
    /// The signed-in user.
    pub user: User,
    /// The user's data.
    pub store: UserStore,
    /// The token the request was signed in with.
    pub token: String,
}

impl FromRequestParts<AppState> for Session {
    type Rejection = ApiError;

    fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send {
        let token = session_token(&parts.headers).map(str::to_owned);
        let store = state.store.clone();
        async move {
            let token = token.ok_or(ApiError::NotSignedIn)?;
            let user = store
                .session_user(&token)
                .await?
                .ok_or(ApiError::NotSignedIn)?;
            Ok(Self {
                store: store.for_user(user.id),
                user,
                token,
            })
        }
    }
}

/// The request's session token: the `Authorization: Bearer <token>` header
/// if present, otherwise the [`SESSION_COOKIE`].
#[must_use]
pub fn session_token(headers: &HeaderMap) -> Option<&str> {
    bearer_token(headers).or_else(|| cookie_token(headers))
}

/// The token of an `Authorization: Bearer <token>` header (scheme matched
/// ignoring case).
#[must_use]
pub fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.trim().split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then_some(token)
}

/// The value of the [`SESSION_COOKIE`] in the request's `Cookie` headers.
#[must_use]
pub fn cookie_token(headers: &HeaderMap) -> Option<&str> {
    cookie_value(headers, SESSION_COOKIE)
}

/// The value of the [`DEVICE_COOKIE`] (the web app's remembered device).
#[must_use]
pub fn device_cookie(headers: &HeaderMap) -> Option<&str> {
    cookie_value(headers, DEVICE_COOKIE)
}

/// The value of cookie `cookie` in the request's `Cookie` headers.
fn cookie_value<'a>(headers: &'a HeaderMap, cookie: &str) -> Option<&'a str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|cookies| cookies.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == cookie)
        .map(|(_, value)| value.trim())
        .filter(|value| !value.is_empty())
}

/// `Set-Cookie` value that stores session `token` for this browser session.
///
/// `HttpOnly` keeps it away from scripts and `SameSite=Strict` stops other
/// sites from using it. `Secure` is added when `secure` (behind HTTPS). No
/// `Max-Age`, so it ends when the browser closes.
///
/// # Errors
///
/// If `token` contains characters not allowed in a header.
pub fn set_cookie(
    token: &str,
    secure: bool,
) -> Result<HeaderValue, axum::http::header::InvalidHeaderValue> {
    let secure = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{SESSION_COOKIE}={token}; HttpOnly; SameSite=Strict; Path=/{secure}"
    ))
}

/// `Set-Cookie` value that stores remembered device `token` for
/// [`REMEMBER_DEVICE_DAYS`] days. `HttpOnly`, `SameSite=Strict`, sent only
/// to `/api/session` (signing in), `Secure` when `secure`.
///
/// # Errors
///
/// If `token` contains characters not allowed in a header.
pub fn set_device_cookie(
    token: &str,
    secure: bool,
) -> Result<HeaderValue, axum::http::header::InvalidHeaderValue> {
    let secure = if secure { "; Secure" } else { "" };
    let max_age = i64::from(REMEMBER_DEVICE_DAYS) * 24 * 60 * 60;
    HeaderValue::from_str(&format!(
        "{DEVICE_COOKIE}={token}; HttpOnly; SameSite=Strict; Path=/api/session; Max-Age={max_age}{secure}"
    ))
}

/// `Set-Cookie` value that deletes the device cookie (two-factor sign-in
/// turned off, or every device forgotten).
#[must_use]
pub fn clear_device_cookie() -> HeaderValue {
    HeaderValue::from_static("txn_device=; HttpOnly; SameSite=Strict; Path=/api/session; Max-Age=0")
}

/// `Set-Cookie` value that deletes the session cookie.
#[must_use]
pub fn clear_cookie() -> HeaderValue {
    HeaderValue::from_static("txn_session=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(name: &axum::http::HeaderName, values: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(name.clone(), HeaderValue::from_str(value).unwrap());
        }
        headers
    }

    mod cookie_token {
        use super::*;

        #[test]
        fn finds_the_session_among_other_cookies() {
            let headers = headers(&COOKIE, &["theme=dark; txn_session=abc123; other=1"]);
            assert_eq!(cookie_token(&headers), Some("abc123"));
        }

        #[test]
        fn looks_through_every_cookie_header() {
            let headers = headers(&COOKIE, &["theme=dark", "txn_session=abc"]);
            assert_eq!(cookie_token(&headers), Some("abc"));
        }

        #[test]
        fn is_none_without_the_cookie() {
            let headers = headers(&COOKIE, &["txn_session_old=abc"]);
            assert_eq!(cookie_token(&headers), None);
        }

        #[test]
        fn is_none_for_an_empty_value() {
            let headers = headers(&COOKIE, &["txn_session="]);
            assert_eq!(cookie_token(&headers), None);
        }
    }

    mod bearer_token {
        use super::*;

        #[test]
        fn reads_the_token() {
            let headers = headers(&AUTHORIZATION, &["Bearer abc123"]);
            assert_eq!(bearer_token(&headers), Some("abc123"));
        }

        #[test]
        fn ignores_the_case_of_the_scheme() {
            let headers = headers(&AUTHORIZATION, &["bearer abc"]);
            assert_eq!(bearer_token(&headers), Some("abc"));
        }

        #[test]
        fn ignores_other_schemes() {
            let headers = headers(&AUTHORIZATION, &["Basic dXNlcjpwYXNz"]);
            assert_eq!(bearer_token(&headers), None);
        }

        #[test]
        fn is_none_for_an_empty_token() {
            let headers = headers(&AUTHORIZATION, &["Bearer  "]);
            assert_eq!(bearer_token(&headers), None);
        }
    }

    mod session_token {
        use super::*;

        #[test]
        fn prefers_the_bearer_token_over_the_cookie() {
            let mut headers = headers(&COOKIE, &["txn_session=cookie"]);
            headers.insert(AUTHORIZATION, HeaderValue::from_static("Bearer header"));
            assert_eq!(session_token(&headers), Some("header"));
        }

        #[test]
        fn falls_back_to_the_cookie() {
            let headers = headers(&COOKIE, &["txn_session=cookie"]);
            assert_eq!(session_token(&headers), Some("cookie"));
        }
    }

    mod cookies {
        use super::*;

        #[test]
        fn set_cookie_is_http_only_strict_and_site_wide() {
            assert_eq!(
                set_cookie("ab12", false).unwrap(),
                "txn_session=ab12; HttpOnly; SameSite=Strict; Path=/"
            );
        }

        #[test]
        fn set_cookie_adds_secure_when_asked() {
            assert_eq!(
                set_cookie("ab12", true).unwrap(),
                "txn_session=ab12; HttpOnly; SameSite=Strict; Path=/; Secure"
            );
        }

        #[test]
        fn clear_cookie_names_the_session_cookie() {
            assert!(
                clear_cookie()
                    .to_str()
                    .unwrap()
                    .starts_with(&format!("{SESSION_COOKIE}=;"))
            );
        }

        #[test]
        fn device_cookie_lasts_thirty_days_on_the_sign_in_path() {
            assert_eq!(
                set_device_cookie("dev1", true).unwrap(),
                "txn_device=dev1; HttpOnly; SameSite=Strict; Path=/api/session; Max-Age=2592000; Secure"
            );
        }

        #[test]
        fn clear_device_cookie_names_the_device_cookie() {
            assert!(
                clear_device_cookie()
                    .to_str()
                    .unwrap()
                    .starts_with(&format!("{DEVICE_COOKIE}=;"))
            );
        }

        #[test]
        fn device_cookie_is_read_apart_from_the_session() {
            let headers = headers(&COOKIE, &["txn_session=s1; txn_device=d1"]);
            assert_eq!(
                (cookie_token(&headers), device_cookie(&headers)),
                (Some("s1"), Some("d1"))
            );
        }

        #[test]
        fn clear_cookie_expires_immediately() {
            assert!(clear_cookie().to_str().unwrap().contains("Max-Age=0"));
        }
    }
}
