//! JSON HTTP API over [`txn_core::Store`], used by the web interface.
//!
//! The routes and their JSON bodies are listed in [`txn_core::api`]; all live
//! under `/api`. Errors are [`txn_core::api::ErrorResponse`] with a status
//! chosen by [`ApiError::status`].
//!
//! Users sign in with `POST /api/session` and send the session token back as
//! `Authorization: Bearer <token>` or the session cookie (see [`session`]).
//! Every data route works on the signed-in user's own data only.

pub mod auto_backups;
pub mod error;
mod routes;
pub mod session;
pub mod throttle;

use std::path::Path;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::HeaderValue;
use axum::routing::{delete, get, patch, post, put};
use tower_http::cors::{AllowHeaders, AllowMethods, CorsLayer};
use tower_http::services::{ServeDir, ServeFile};

pub use error::ApiError;
pub use session::{AppState, Session};
use txn_core::Store;

/// Largest `POST /api/restore` body: a backup can hold tens of thousands of
/// transactions. Other routes keep axum's 2 MB default.
pub const RESTORE_BODY_LIMIT: usize = 64 * 1024 * 1024;

/// Builds the API router over `store`, with every route nested under `/api`
/// and session cookies not marked `Secure`.
pub fn router(store: Store) -> Router {
    router_with(AppState::new(store))
}

/// Builds the API router from `state` (e.g. with
/// [`AppState::with_secure_cookies`]), with every route nested under `/api`.
pub fn router_with(state: AppState) -> Router {
    let api = Router::new()
        .route("/session", post(routes::sign_in).delete(routes::sign_out))
        .route("/session/two-factor", post(routes::verify_two_factor))
        .route(
            "/sessions",
            get(routes::signed_in_devices).delete(routes::sign_out_other_devices),
        )
        .route("/two-factor", get(routes::two_factor_status))
        .route("/two-factor/setup", post(routes::start_two_factor_setup))
        .route("/two-factor/enable", post(routes::enable_two_factor))
        .route("/two-factor/disable", post(routes::disable_two_factor))
        .route(
            "/two-factor/recovery-codes",
            post(routes::new_recovery_codes),
        )
        .route("/two-factor/devices", delete(routes::forget_all_devices))
        .route("/two-factor/devices/{id}", delete(routes::forget_device))
        .route(
            "/settings",
            get(routes::settings).put(routes::save_settings),
        )
        .route("/password", put(routes::change_password))
        .route("/version", get(routes::versions))
        .route("/snapshot", get(routes::snapshot))
        .route("/data/reset", post(routes::reset_all))
        .route("/backup", get(routes::backup))
        .route(
            "/restore",
            post(routes::restore).layer(DefaultBodyLimit::max(RESTORE_BODY_LIMIT)),
        )
        .route("/backups/automatic", get(routes::automatic_backups))
        .route("/backups/automatic/{id}", get(routes::automatic_backup))
        .route("/undo", get(routes::undo_points))
        .route("/undo/{id}", post(routes::undo))
        .route(
            "/categories",
            get(routes::list_categories).post(routes::create_category),
        )
        .route(
            "/categories/{id}",
            put(routes::rename_category).delete(routes::delete_category),
        )
        .route("/categories/{id}/budget", put(routes::set_budget))
        .route("/categories/{id}/group", put(routes::set_category_group))
        .route(
            "/category-groups/{id}",
            put(routes::rename_category_group).delete(routes::delete_category_group),
        )
        .route(
            "/category-groups/{id}/budget",
            put(routes::set_group_budget),
        )
        .route(
            "/import-profiles",
            get(routes::list_import_profiles).put(routes::save_import_profile),
        )
        .route(
            "/import-profiles/{id}",
            delete(routes::delete_import_profile),
        )
        .route(
            "/accounts",
            get(routes::list_accounts).patch(routes::track_accounts),
        )
        .route("/accounts/{id}", patch(routes::update_account))
        .route("/accounts/rename", post(routes::rename_accounts))
        .route("/accounts/{id}/merge", post(routes::merge_account))
        .route(
            "/accounts/{id}/low-balance",
            put(routes::set_low_balance_limit),
        )
        .route("/accounts/{id}/reconcile", post(routes::reconcile_account))
        .route(
            "/transactions",
            get(routes::list_transactions).post(routes::create_transaction),
        )
        .route("/transactions/import", post(routes::import_transactions))
        .route("/transactions/bulk", put(routes::bulk_edit_transactions))
        .route(
            "/transactions/{id}/matching",
            put(routes::update_transaction_with_matching),
        )
        .route(
            "/transactions/{id}",
            put(routes::update_transaction).delete(routes::delete_transaction),
        )
        .route("/repeats", post(routes::create_repeat))
        .route("/repeats/suggestions", post(routes::accept_suggestion))
        .route(
            "/repeats/suggestions/dismissed",
            post(routes::dismiss_suggestion),
        )
        .route(
            "/repeats/{id}",
            put(routes::update_repeat).delete(routes::delete_repeat),
        )
        .fallback(routes::not_found)
        .method_not_allowed_fallback(routes::method_not_allowed)
        .with_state(state);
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

/// Reads a yes/no environment setting such as `TXN_SECURE_COOKIES`: `true`,
/// `1`, `yes` or `on` (any case) are yes, anything else no.
#[must_use]
pub fn parse_flag(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "true" | "1" | "yes" | "on"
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
        use sqlx::postgres::PgPoolOptions;
        use tower::ServiceExt;

        #[tokio::test]
        async fn allows_credentials_so_the_session_cookie_is_sent() {
            let origin = HeaderValue::from_static("http://localhost:8080");
            let app = with_cors(
                router(Store::new(
                    PgPoolOptions::new()
                        .connect_lazy("postgres://localhost/unused")
                        .unwrap(),
                )),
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

    mod parse_flag {
        use super::*;

        #[test]
        fn accepts_true_in_any_case() {
            assert!(parse_flag(" TRUE "));
        }

        #[test]
        fn accepts_one() {
            assert!(parse_flag("1"));
        }

        #[test]
        fn rejects_anything_else() {
            assert!(!parse_flag("false") && !parse_flag("") && !parse_flag("nope"));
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
