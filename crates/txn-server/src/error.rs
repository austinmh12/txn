//! Mapping of store and request failures to JSON error responses.

use axum::Json;
use axum::extract::FromRequest;
use axum::extract::FromRequestParts;
use axum::extract::rejection::{JsonRejection, PathRejection};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use txn_core::api::ErrorResponse;
use txn_core::messages::NOT_SIGNED_IN;
use txn_core::{ConnectError, StoreError};

/// Message sent instead of internal details for server-side failures.
pub const INTERNAL_ERROR_MESSAGE: &str = "internal server error";

/// Any failure a handler can return. Rendered as `{ "error": "<message>" }`.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// The store rejected or failed the operation.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// Signing in failed. The message is shown on the sign-in page, even for
    /// server-side failures, since it describes the user's own database.
    #[error(transparent)]
    Connect(#[from] ConnectError),
    /// The request has no signed-in session.
    #[error("{NOT_SIGNED_IN}")]
    NotSignedIn,
    /// The request itself was unusable (bad JSON, bad path, unknown route).
    #[error("{message}")]
    Request {
        /// Status to respond with.
        status: StatusCode,
        /// Human readable reason.
        message: String,
    },
}

impl ApiError {
    /// The HTTP status this error is reported with.
    #[must_use]
    pub fn status(&self) -> StatusCode {
        match self {
            Self::Store(StoreError::Validation(_)) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Store(StoreError::NotFound { .. }) => StatusCode::NOT_FOUND,
            Self::Store(StoreError::Duplicate { .. }) => StatusCode::CONFLICT,
            Self::Store(StoreError::ProtectedCategory) => StatusCode::FORBIDDEN,
            Self::Store(_) | Self::Connect(ConnectError::Store(_)) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
            Self::Connect(ConnectError::BadLogin) | Self::NotSignedIn => StatusCode::UNAUTHORIZED,
            Self::Connect(ConnectError::Unreachable { .. } | ConnectError::CreateDatabase(_)) => {
                StatusCode::BAD_GATEWAY
            }
            Self::Request { status, .. } => *status,
        }
    }
}

impl From<JsonRejection> for ApiError {
    fn from(rejection: JsonRejection) -> Self {
        Self::Request {
            status: rejection.status(),
            message: rejection.body_text(),
        }
    }
}

impl From<PathRejection> for ApiError {
    fn from(rejection: PathRejection) -> Self {
        Self::Request {
            status: rejection.status(),
            message: rejection.body_text(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self.status();
        let error = if let Self::Connect(_) = self {
            tracing::warn!(error = %self, "sign-in failed");
            self.to_string()
        } else if status.is_server_error() {
            tracing::error!(error = %self, "request failed");
            INTERNAL_ERROR_MESSAGE.to_owned()
        } else {
            self.to_string()
        };
        (status, Json(ErrorResponse { error })).into_response()
    }
}

/// `axum::Json` whose rejections are reported as [`ApiError`] JSON bodies.
#[derive(Debug, FromRequest)]
#[from_request(via(axum::Json), rejection(ApiError))]
pub struct ApiJson<T>(pub T);

/// `axum::extract::Path` whose rejections are reported as [`ApiError`] JSON bodies.
#[derive(Debug, FromRequestParts)]
#[from_request(via(axum::extract::Path), rejection(ApiError))]
pub struct ApiPath<T>(pub T);

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::BodyExt;
    use txn_core::ValidationError;

    async fn body_of(error: ApiError) -> (StatusCode, String) {
        let response = error.into_response();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8(bytes.to_vec()).unwrap())
    }

    mod status {
        use super::*;

        #[test]
        fn validation_is_unprocessable() {
            let error = ApiError::from(StoreError::from(ValidationError::SameAccount));
            assert_eq!(error.status(), StatusCode::UNPROCESSABLE_ENTITY);
        }

        #[test]
        fn not_found_is_404() {
            let error = ApiError::from(StoreError::NotFound {
                kind: "bill",
                id: 1,
            });
            assert_eq!(error.status(), StatusCode::NOT_FOUND);
        }

        #[test]
        fn duplicate_is_conflict() {
            let error = ApiError::from(StoreError::Duplicate {
                kind: "bill",
                name: "Spotify".into(),
            });
            assert_eq!(error.status(), StatusCode::CONFLICT);
        }

        #[test]
        fn protected_category_is_forbidden() {
            let error = ApiError::from(StoreError::ProtectedCategory);
            assert_eq!(error.status(), StatusCode::FORBIDDEN);
        }

        #[test]
        fn not_signed_in_is_unauthorized() {
            assert_eq!(ApiError::NotSignedIn.status(), StatusCode::UNAUTHORIZED);
        }

        #[test]
        fn bad_login_is_unauthorized() {
            let error = ApiError::from(ConnectError::BadLogin);
            assert_eq!(error.status(), StatusCode::UNAUTHORIZED);
        }

        #[test]
        fn unreachable_is_bad_gateway() {
            let error = ApiError::from(ConnectError::Unreachable {
                host: "nowhere".into(),
            });
            assert_eq!(error.status(), StatusCode::BAD_GATEWAY);
        }

        #[test]
        fn create_database_failure_is_bad_gateway() {
            let error = ApiError::from(ConnectError::CreateDatabase(sqlx::Error::PoolClosed));
            assert_eq!(error.status(), StatusCode::BAD_GATEWAY);
        }

        #[test]
        fn connect_store_failure_is_internal() {
            let error = ApiError::from(ConnectError::Store(StoreError::Database(
                sqlx::Error::PoolClosed,
            )));
            assert_eq!(error.status(), StatusCode::INTERNAL_SERVER_ERROR);
        }

        #[test]
        fn database_error_is_internal() {
            let error = ApiError::from(StoreError::Database(sqlx::Error::PoolClosed));
            assert_eq!(error.status(), StatusCode::INTERNAL_SERVER_ERROR);
        }
    }

    mod into_response {
        use super::*;

        #[tokio::test]
        async fn client_error_body_contains_display_text() {
            let error = ApiError::from(StoreError::ProtectedCategory);
            assert_eq!(
                body_of(error).await.1,
                r#"{"error":"the \"Other\" and \"Start\" categories cannot be changed or deleted"}"#
            );
        }

        #[tokio::test]
        async fn not_signed_in_body_says_sign_in_again() {
            assert_eq!(
                body_of(ApiError::NotSignedIn).await.1,
                format!(r#"{{"error":"{NOT_SIGNED_IN}"}}"#)
            );
        }

        #[tokio::test]
        async fn sign_in_failure_body_shows_its_message() {
            let error = ApiError::from(ConnectError::Unreachable {
                host: "nowhere".into(),
            });
            assert_eq!(
                body_of(error).await.1,
                r#"{"error":"Could not reach a Postgres server at nowhere:5432"}"#
            );
        }

        #[tokio::test]
        async fn server_error_body_hides_details() {
            let error = ApiError::from(StoreError::Database(sqlx::Error::PoolClosed));
            assert_eq!(
                body_of(error).await,
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    r#"{"error":"internal server error"}"#.to_owned()
                )
            );
        }
    }
}
