//! Mapping of store and request failures to JSON error responses.

use axum::Json;
use axum::extract::FromRequest;
use axum::extract::FromRequestParts;
use axum::extract::rejection::{JsonRejection, PathRejection};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use txn_core::StoreError;
use txn_core::api::ErrorResponse;

/// Message sent instead of internal details for server-side failures.
pub const INTERNAL_ERROR_MESSAGE: &str = "internal server error";

/// Any failure a handler can return. Rendered as `{ "error": "<message>" }`.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// The store rejected or failed the operation.
    #[error(transparent)]
    Store(#[from] StoreError),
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
            Self::Store(_) => StatusCode::INTERNAL_SERVER_ERROR,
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
        let error = if status.is_server_error() {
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
