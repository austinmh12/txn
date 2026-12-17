//! Mapping of store and request failures to JSON error responses.

use axum::Json;
use axum::extract::FromRequest;
use axum::extract::FromRequestParts;
use axum::extract::rejection::{JsonRejection, PathRejection};
use axum::http::header::RETRY_AFTER;
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use txn_core::StoreError;
use txn_core::api::ErrorResponse;
use txn_core::messages::{NOT_SIGNED_IN, too_many_sign_ins};
use txn_core::two_factor::TwoFactorError;

/// Message sent instead of internal details for server-side failures.
pub const INTERNAL_ERROR_MESSAGE: &str = "internal server error";

/// Any failure a handler can return. Rendered as `{ "error": "<message>" }`.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// The store rejected or failed the operation.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The request has no signed-in session.
    #[error("{NOT_SIGNED_IN}")]
    NotSignedIn,
    /// Too many wrong passwords; sign-in is paused. Answered with 429 and a
    /// `Retry-After` header.
    #[error("{}", too_many_sign_ins(*retry_after_secs))]
    TooManySignIns {
        /// Whole seconds until the lock ends.
        retry_after_secs: u64,
    },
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
            Self::Store(StoreError::Validation(_) | StoreError::Password(_)) => {
                StatusCode::UNPROCESSABLE_ENTITY
            }
            Self::Store(StoreError::NotFound { .. } | StoreError::UserNotFound { .. }) => {
                StatusCode::NOT_FOUND
            }
            Self::Store(StoreError::Duplicate { .. }) => StatusCode::CONFLICT,
            Self::Store(StoreError::ProtectedCategory) => StatusCode::FORBIDDEN,
            Self::Store(StoreError::BadLogin) | Self::NotSignedIn => StatusCode::UNAUTHORIZED,
            Self::Store(StoreError::SchemaOutOfDate) => StatusCode::SERVICE_UNAVAILABLE,
            Self::Store(StoreError::TwoFactor(error)) => match error {
                TwoFactorError::WrongCode | TwoFactorError::SignInAgain => StatusCode::UNAUTHORIZED,
                TwoFactorError::WrongSetupCode | TwoFactorError::Code(_) => {
                    StatusCode::UNPROCESSABLE_ENTITY
                }
                TwoFactorError::NoPendingSetup | TwoFactorError::NotEnabled => StatusCode::CONFLICT,
                TwoFactorError::MissingSecretKey => StatusCode::SERVICE_UNAVAILABLE,
            },
            Self::Store(
                StoreError::Crypto(_) | StoreError::Migration(_) | StoreError::Database(_),
            ) => StatusCode::INTERNAL_SERVER_ERROR,
            Self::TooManySignIns { .. } => StatusCode::TOO_MANY_REQUESTS,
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
        // Internal failures may hold database details, so only their
        // status reaches the client. Other messages (including the 503 for
        // an out-of-date schema) are meant for the user.
        let error = if status == StatusCode::INTERNAL_SERVER_ERROR {
            tracing::error!(error = %self, "request failed");
            INTERNAL_ERROR_MESSAGE.to_owned()
        } else {
            self.to_string()
        };
        let mut response = (status, Json(ErrorResponse { error })).into_response();
        if let Self::TooManySignIns { retry_after_secs } = self {
            response
                .headers_mut()
                .insert(RETRY_AFTER, HeaderValue::from(retry_after_secs));
        }
        response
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
    use txn_core::messages::BAD_LOGIN;
    use txn_core::signin::PasswordError;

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
                kind: "transaction",
                id: 1,
            });
            assert_eq!(error.status(), StatusCode::NOT_FOUND);
        }

        #[test]
        fn duplicate_is_conflict() {
            let error = ApiError::from(StoreError::Duplicate {
                kind: "category",
                name: "Gas".into(),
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
        fn too_many_sign_ins_is_429() {
            let error = ApiError::TooManySignIns {
                retry_after_secs: 60,
            };
            assert_eq!(error.status(), StatusCode::TOO_MANY_REQUESTS);
        }

        #[test]
        fn bad_login_is_unauthorized() {
            let error = ApiError::from(StoreError::BadLogin);
            assert_eq!(error.status(), StatusCode::UNAUTHORIZED);
        }

        #[test]
        fn short_password_is_unprocessable() {
            let error = ApiError::from(StoreError::from(PasswordError::TooShort));
            assert_eq!(error.status(), StatusCode::UNPROCESSABLE_ENTITY);
        }

        #[test]
        fn unknown_user_is_404() {
            let error = ApiError::from(StoreError::UserNotFound {
                username: "bob".into(),
            });
            assert_eq!(error.status(), StatusCode::NOT_FOUND);
        }

        #[test]
        fn schema_out_of_date_is_unavailable() {
            let error = ApiError::from(StoreError::SchemaOutOfDate);
            assert_eq!(error.status(), StatusCode::SERVICE_UNAVAILABLE);
        }

        #[test]
        fn crypto_failure_is_internal() {
            let error = ApiError::from(StoreError::Crypto("no randomness".into()));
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
        async fn too_many_sign_ins_body_says_when_to_retry() {
            let error = ApiError::TooManySignIns {
                retry_after_secs: 120,
            };
            assert_eq!(
                body_of(error).await.1,
                r#"{"error":"Too many sign-in attempts. Try again in 2 minutes."}"#
            );
        }

        #[test]
        fn too_many_sign_ins_sets_retry_after() {
            let response = ApiError::TooManySignIns {
                retry_after_secs: 90,
            }
            .into_response();
            assert_eq!(response.headers()[RETRY_AFTER], "90");
        }

        #[tokio::test]
        async fn bad_login_body_says_wrong_username_or_password() {
            assert_eq!(
                body_of(ApiError::from(StoreError::BadLogin)).await.1,
                format!(r#"{{"error":"{BAD_LOGIN}"}}"#)
            );
        }

        #[tokio::test]
        async fn schema_out_of_date_body_shows_its_message() {
            let (_, body) = body_of(ApiError::from(StoreError::SchemaOutOfDate)).await;
            assert!(body.contains("txn-admin migrate"), "{body}");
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

    mod two_factor {
        use super::*;
        use txn_core::messages::{MISSING_SECRET_KEY, WRONG_CODE};

        fn status_of(error: TwoFactorError) -> StatusCode {
            ApiError::from(StoreError::from(error)).status()
        }

        #[test]
        fn a_wrong_sign_in_code_is_unauthorized() {
            assert_eq!(
                status_of(TwoFactorError::WrongCode),
                StatusCode::UNAUTHORIZED
            );
        }

        #[test]
        fn sign_in_again_is_unauthorized() {
            assert_eq!(
                status_of(TwoFactorError::SignInAgain),
                StatusCode::UNAUTHORIZED
            );
        }

        #[test]
        fn a_wrong_setup_code_is_unprocessable() {
            assert_eq!(
                status_of(TwoFactorError::WrongSetupCode),
                StatusCode::UNPROCESSABLE_ENTITY
            );
        }

        #[test]
        fn no_pending_setup_is_a_conflict() {
            assert_eq!(
                status_of(TwoFactorError::NoPendingSetup),
                StatusCode::CONFLICT
            );
        }

        #[test]
        fn a_missing_key_is_unavailable() {
            assert_eq!(
                status_of(TwoFactorError::MissingSecretKey),
                StatusCode::SERVICE_UNAVAILABLE
            );
        }

        #[tokio::test]
        async fn a_missing_key_says_so() {
            let error = ApiError::from(StoreError::from(TwoFactorError::MissingSecretKey));
            assert!(body_of(error).await.1.contains(MISSING_SECRET_KEY));
        }

        #[tokio::test]
        async fn a_wrong_code_says_so() {
            let error = ApiError::from(StoreError::from(TwoFactorError::WrongCode));
            assert!(body_of(error).await.1.contains(WRONG_CODE));
        }
    }
}
