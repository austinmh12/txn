//! Per-browser sessions: each signed-in browser has its own [`Store`].
//!
//! `POST /api/session` connects through the [`Connector`] and hands the
//! browser a random id in the [`SESSION_COOKIE`]. Every other route takes the
//! store with the [`Session`] extractor, which answers 401
//! [`NOT_SIGNED_IN`](txn_core::messages::NOT_SIGNED_IN) when the cookie is
//! missing or unknown (for example after the server restarted, since sessions
//! live only in memory).

use std::collections::HashMap;
use std::fmt::{self, Write as _};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, PoisonError, RwLock};

use axum::extract::FromRequestParts;
use axum::http::header::COOKIE;
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue};
use txn_core::api::SESSION_COOKIE;
use txn_core::{ConnectError, Credentials, Store};

use crate::error::ApiError;

/// Bytes of randomness in a session id (256 bits).
const SESSION_ID_BYTES: usize = 32;

/// The future a [`Connector`] returns.
pub type ConnectFuture = Pin<Box<dyn Future<Output = Result<Store, ConnectError>> + Send>>;

/// Opens a [`Store`] for a sign-in. Production uses [`Connector::sign_in`];
/// tests inject one that never touches the real `transactions` database.
#[derive(Clone)]
pub struct Connector(Arc<dyn Fn(Credentials) -> ConnectFuture + Send + Sync>);

impl Connector {
    /// Wraps an async function from credentials to a store.
    pub fn new<F, Fut>(connect: F) -> Self
    where
        F: Fn(Credentials) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Store, ConnectError>> + Send + 'static,
    {
        Self(Arc::new(move |credentials| Box::pin(connect(credentials))))
    }

    /// The real connector: [`Store::sign_in`] (the `transactions` database on
    /// the given host, created if missing).
    #[must_use]
    pub fn sign_in() -> Self {
        Self::new(|credentials: Credentials| async move { Store::sign_in(&credentials).await })
    }

    /// Connects with `credentials`.
    ///
    /// # Errors
    ///
    /// Whatever the wrapped function reports.
    pub async fn connect(&self, credentials: Credentials) -> Result<Store, ConnectError> {
        (self.0)(credentials).await
    }
}

impl fmt::Debug for Connector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Connector")
    }
}

/// Router state: the open sessions and how to open new ones.
#[derive(Debug, Clone)]
pub struct AppState {
    sessions: Arc<RwLock<HashMap<String, Store>>>,
    connector: Connector,
}

impl AppState {
    /// No sessions yet; sign-ins go through `connector`.
    #[must_use]
    pub fn new(connector: Connector) -> Self {
        Self {
            sessions: Arc::default(),
            connector,
        }
    }

    /// The connector sign-ins go through.
    #[must_use]
    pub fn connector(&self) -> &Connector {
        &self.connector
    }

    /// The store of session `id`, if it is signed in.
    #[must_use]
    pub fn store(&self, id: &str) -> Option<Store> {
        self.sessions
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .cloned()
    }

    /// Adds a session for `store` and returns its new random id.
    ///
    /// # Errors
    ///
    /// If the operating system's random number generator fails.
    pub fn insert(&self, store: Store) -> Result<String, getrandom::Error> {
        let id = new_session_id()?;
        self.sessions
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.clone(), store);
        Ok(id)
    }

    /// Removes session `id` and closes its connections. Unknown ids are
    /// ignored.
    pub async fn remove(&self, id: &str) {
        let store = self
            .sessions
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(id);
        if let Some(store) = store {
            store.close().await;
        }
    }
}

/// The signed-in store of the request's session. Rejects with 401
/// [`NOT_SIGNED_IN`](txn_core::messages::NOT_SIGNED_IN) when there is none.
#[derive(Debug, Clone)]
pub struct Session(pub Store);

impl FromRequestParts<AppState> for Session {
    type Rejection = ApiError;

    fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send {
        std::future::ready(
            session_id(&parts.headers)
                .and_then(|id| state.store(id))
                .map(Session)
                .ok_or(ApiError::NotSignedIn),
        )
    }
}

/// The value of the [`SESSION_COOKIE`] in the request's `Cookie` headers.
#[must_use]
pub fn session_id(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|cookies| cookies.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == SESSION_COOKIE)
        .map(|(_, value)| value.trim())
        .filter(|value| !value.is_empty())
}

/// `Set-Cookie` value that stores session `id` for this browser session.
///
/// `HttpOnly` keeps it away from scripts and `SameSite=Strict` stops other
/// sites from using it. No `Secure`, since the server runs on plain
/// `http://localhost`, and no `Max-Age`, so it ends when the browser closes.
///
/// # Errors
///
/// If `id` contains characters not allowed in a header.
pub fn set_cookie(id: &str) -> Result<HeaderValue, axum::http::header::InvalidHeaderValue> {
    HeaderValue::from_str(&format!(
        "{SESSION_COOKIE}={id}; HttpOnly; SameSite=Strict; Path=/"
    ))
}

/// `Set-Cookie` value that deletes the session cookie.
#[must_use]
pub fn clear_cookie() -> HeaderValue {
    HeaderValue::from_static("txn_session=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0")
}

/// A new random session id: 256 bits from the OS CSPRNG, as lowercase hex.
fn new_session_id() -> Result<String, getrandom::Error> {
    let mut bytes = [0_u8; SESSION_ID_BYTES];
    getrandom::fill(&mut bytes)?;
    Ok(bytes.iter().fold(String::new(), |mut hex, byte| {
        // Writing to a String never fails.
        let _ = write!(hex, "{byte:02x}");
        hex
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(cookies: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for cookie in cookies {
            headers.append(COOKIE, HeaderValue::from_str(cookie).unwrap());
        }
        headers
    }

    mod session_id {
        use super::*;

        #[test]
        fn finds_the_session_among_other_cookies() {
            let headers = headers(&["theme=dark; txn_session=abc123; other=1"]);
            assert_eq!(session_id(&headers), Some("abc123"));
        }

        #[test]
        fn looks_through_every_cookie_header() {
            let headers = headers(&["theme=dark", "txn_session=abc"]);
            assert_eq!(session_id(&headers), Some("abc"));
        }

        #[test]
        fn is_none_without_the_cookie() {
            let headers = headers(&["txn_session_old=abc"]);
            assert_eq!(session_id(&headers), None);
        }

        #[test]
        fn is_none_for_an_empty_value() {
            let headers = headers(&["txn_session="]);
            assert_eq!(session_id(&headers), None);
        }
    }

    mod new_session_id {
        use super::*;

        #[test]
        fn is_64_hex_digits() {
            let id = new_session_id().unwrap();
            assert!(
                id.len() == 64 && id.chars().all(|c| c.is_ascii_hexdigit()),
                "{id}"
            );
        }

        #[test]
        fn differs_each_time() {
            assert_ne!(new_session_id().unwrap(), new_session_id().unwrap());
        }
    }

    mod cookies {
        use super::*;

        #[test]
        fn set_cookie_is_http_only_strict_and_site_wide() {
            assert_eq!(
                set_cookie("ab12").unwrap(),
                "txn_session=ab12; HttpOnly; SameSite=Strict; Path=/"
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
        fn clear_cookie_expires_immediately() {
            assert!(clear_cookie().to_str().unwrap().contains("Max-Age=0"));
        }
    }
}
