//! JSON HTTP API over [`txn_core::Store`], used by the web interface.
//!
//! The routes and their JSON bodies are listed in [`txn_core::api`]; all live
//! under `/api`. Errors are [`txn_core::api::ErrorResponse`] with a status
//! chosen by [`ApiError::status`].
//!
//! The server starts with no database. Each browser signs in with
//! `POST /api/session` and gets its own [`Store`](txn_core::Store), kept in
//! memory by [`AppState`] (see [`session`]).

pub mod error;
mod routes;
pub mod session;

use std::path::Path;

use axum::Router;
use axum::http::HeaderValue;
use axum::routing::{delete, get, patch, post, put};
use tower_http::cors::{AllowHeaders, AllowMethods, CorsLayer};
use tower_http::services::{ServeDir, ServeFile};

pub use error::ApiError;
pub use session::{AppState, Connector};

/// Builds the API router, with every route nested under `/api`. Sign-ins go
/// through `connector` ([`Connector::sign_in`] in production).
pub fn router(connector: Connector) -> Router {
    let api = Router::new()
        .route("/session", post(routes::sign_in).delete(routes::sign_out))
        .route("/snapshot", get(routes::snapshot))
        .route("/data", delete(routes::reset_all))
        .route(
            "/categories",
            get(routes::list_categories).post(routes::create_category),
        )
        .route(
            "/categories/{id}",
            put(routes::rename_category).delete(routes::delete_category),
        )
        .route(
            "/accounts",
            get(routes::list_accounts).patch(routes::track_accounts),
        )
        .route("/accounts/{id}", patch(routes::update_account))
        .route("/accounts/rename", post(routes::rename_accounts))
        .route("/accounts/{id}/merge", post(routes::merge_account))
        .route("/bills", get(routes::list_bills).post(routes::create_bill))
        .route(
            "/bills/{id}",
            put(routes::update_bill).delete(routes::delete_bill),
        )
        .route(
            "/transactions",
            get(routes::list_transactions).post(routes::create_transaction),
        )
        .route("/transactions/import", post(routes::import_transactions))
        .route("/transactions/batch", post(routes::create_transactions))
        .route("/transactions/bulk", put(routes::bulk_edit_transactions))
        .route(
            "/transactions/{id}/matching",
            put(routes::update_transaction_with_matching),
        )
        .route(
            "/transactions/{id}",
            put(routes::update_transaction).delete(routes::delete_transaction),
        )
        .fallback(routes::not_found)
        .method_not_allowed_fallback(routes::method_not_allowed)
        .with_state(AppState::new(connector));
    Router::new().nest("/api", api)
}

/// Serves the built web app from `dist` for every non-API path, falling back
/// to `index.html` so client-side page URLs load the app.
pub fn with_web_app(router: Router, dist: &Path) -> Router {
    let index = ServeFile::new(dist.join("index.html"));
    router.fallback_service(ServeDir::new(dist).fallback(index))
}

/// Allows cross-origin requests from `origins` (e.g. a dev server on another
/// port), with credentials so the session cookie is sent. An empty list adds
/// no CORS headers, so other sites cannot call the API from a visitor's
/// browser.
pub fn with_cors(router: Router, origins: Vec<HeaderValue>) -> Router {
    if origins.is_empty() {
        return router;
    }
    router.layer(
        CorsLayer::new()
            .allow_origin(origins)
            .allow_methods(AllowMethods::mirror_request())
            .allow_headers(AllowHeaders::mirror_request())
            .allow_credentials(true),
    )
}

/// Parses a comma-separated origin list such as
/// `"http://127.0.0.1:8080, http://localhost:8080"`, skipping blank and
/// invalid entries.
#[must_use]
pub fn parse_origins(list: &str) -> Vec<HeaderValue> {
    list.split(',')
        .map(str::trim)
        .filter(|origin| !origin.is_empty())
        .filter_map(|origin| HeaderValue::from_str(origin).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    mod with_cors {
        use super::*;
        use axum::body::Body;
        use axum::http::{Method, Request, header};
        use tower::ServiceExt;
        use txn_core::ConnectError;

        #[tokio::test]
        async fn allows_credentials_so_the_session_cookie_is_sent() {
            let origin = HeaderValue::from_static("http://localhost:8080");
            let app = with_cors(
                router(Connector::new(|_| async { Err(ConnectError::BadLogin) })),
                vec![origin.clone()],
            );
            let request = Request::builder()
                .method(Method::OPTIONS)
                .uri("/api/snapshot")
                .header(header::ORIGIN, origin)
                .header(header::ACCESS_CONTROL_REQUEST_METHOD, "GET")
                .body(Body::empty())
                .unwrap();
            let response = app.oneshot(request).await.unwrap();
            assert_eq!(
                response.headers()[header::ACCESS_CONTROL_ALLOW_CREDENTIALS],
                "true"
            );
        }
    }

    mod parse_origins {
        use super::*;

        #[test]
        fn splits_and_trims_entries() {
            assert_eq!(
                parse_origins(" http://a:1 ,http://b:2"),
                [
                    HeaderValue::from_static("http://a:1"),
                    HeaderValue::from_static("http://b:2")
                ]
            );
        }

        #[test]
        fn skips_blank_entries() {
            assert_eq!(parse_origins(" , ,").len(), 0);
        }

        #[test]
        fn skips_invalid_entries() {
            assert_eq!(
                parse_origins("http://ok, bad\nvalue"),
                [HeaderValue::from_static("http://ok")]
            );
        }
    }
}
