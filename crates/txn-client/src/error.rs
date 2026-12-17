//! Why a call to the server failed.

use txn_core::api::request::ApiError;
use txn_core::messages::{
    BAD_LOGIN, NOT_SIGNED_IN, SIGN_IN_AGAIN, TWO_FACTOR_NOT_SUPPORTED, WRONG_CODE,
    server_unreachable,
};

/// Why a [`Client`](crate::Client) call failed. `Display` is the text to
/// show the user (from [`txn_core::messages`] or the server).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClientError {
    /// The session is missing, ended or expired. The app goes back to its
    /// sign-in page.
    #[error("{NOT_SIGNED_IN}")]
    Unauthorized,
    /// Wrong username or password (signing in, or the current password when
    /// changing it). The session, if any, is still fine.
    #[error("{BAD_LOGIN}")]
    BadLogin,
    /// A wrong two-factor code (the challenge can be tried again).
    #[error("{WRONG_CODE}")]
    WrongCode,
    /// The two-factor challenge ran out (5 minutes or 5 wrong codes): go back
    /// to the password step.
    #[error("{SIGN_IN_AGAIN}")]
    SignInAgain,
    /// [`SignIn::into_client`](crate::SignIn::into_client) met a two-factor
    /// challenge (for apps that can't ask for a code yet).
    #[error("{TWO_FACTOR_NOT_SUPPORTED}")]
    TwoFactorRequired,
    /// The server refused or failed the request; `message` is its own text.
    #[error("{message}")]
    Server {
        /// HTTP status code, e.g. 404, 409 or 422.
        status: u16,
        /// The server's error message.
        message: String,
    },
    /// Nothing answered at the server address (or the connection broke).
    #[error("{}", server_unreachable(server))]
    Unreachable {
        /// The server's base URL.
        server: String,
        /// The underlying network error, for logs.
        reason: String,
    },
    /// The request body could not be encoded (should never happen).
    #[error("could not encode the request: {0}")]
    Encode(String),
    /// The server's answer was not what the client expected.
    #[error("unexpected response from the server: {0}")]
    Decode(String),
}

impl ClientError {
    /// Whether the app should return to its sign-in page.
    #[must_use]
    pub const fn is_unauthorized(&self) -> bool {
        matches!(self, Self::Unauthorized)
    }
}

impl From<ApiError> for ClientError {
    /// A 401 is [`ClientError::BadLogin`] when the server says the login was
    /// wrong, otherwise [`ClientError::Unauthorized`].
    fn from(error: ApiError) -> Self {
        match error {
            ApiError::Server {
                status: 401,
                message,
            } if message == BAD_LOGIN => Self::BadLogin,
            ApiError::Server {
                status: 401,
                message,
            } if message == WRONG_CODE => Self::WrongCode,
            ApiError::Server {
                status: 401,
                message,
            } if message == SIGN_IN_AGAIN => Self::SignInAgain,
            ApiError::Server { status: 401, .. } => Self::Unauthorized,
            ApiError::Server { status, message } => Self::Server { status, message },
            ApiError::Network(reason) => Self::Unreachable {
                server: String::new(),
                reason,
            },
            ApiError::Encode(reason) => Self::Encode(reason),
            ApiError::Decode(reason) => Self::Decode(reason),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use txn_core::messages::too_many_sign_ins;

    #[test]
    fn wrong_code_401_is_wrong_code() {
        let error = ClientError::from(ApiError::from_response(
            401,
            &format!(r#"{{"error":"{WRONG_CODE}"}}"#),
        ));
        assert_eq!(error, ClientError::WrongCode);
    }

    #[test]
    fn sign_in_again_401_is_sign_in_again() {
        let error = ClientError::from(ApiError::from_response(
            401,
            &format!(r#"{{"error":"{SIGN_IN_AGAIN}"}}"#),
        ));
        assert_eq!(error, ClientError::SignInAgain);
    }

    #[test]
    fn two_factor_errors_do_not_sign_out() {
        assert!(
            !ClientError::WrongCode.is_unauthorized()
                && !ClientError::SignInAgain.is_unauthorized()
        );
    }

    #[test]
    fn bad_login_401_is_bad_login() {
        let error = ClientError::from(ApiError::from_response(
            401,
            &format!(r#"{{"error":"{BAD_LOGIN}"}}"#),
        ));
        assert_eq!(error, ClientError::BadLogin);
    }

    #[test]
    fn other_401_is_unauthorized() {
        let error = ClientError::from(ApiError::from_response(
            401,
            &format!(r#"{{"error":"{NOT_SIGNED_IN}"}}"#),
        ));
        assert_eq!(error, ClientError::Unauthorized);
    }

    #[test]
    fn other_status_keeps_the_servers_message() {
        let error = ClientError::from(ApiError::from_response(409, r#"{"error":"taken"}"#));
        assert_eq!(
            error,
            ClientError::Server {
                status: 409,
                message: "taken".into()
            }
        );
    }

    #[test]
    fn too_many_sign_ins_429_keeps_the_servers_message() {
        let message = too_many_sign_ins(120);
        let error = ClientError::from(ApiError::from_response(
            429,
            &format!(r#"{{"error":"{message}"}}"#),
        ));
        assert_eq!(
            error,
            ClientError::Server {
                status: 429,
                message
            }
        );
    }

    #[test]
    fn server_error_displays_the_message() {
        let error = ClientError::Server {
            status: 422,
            message: "amount must not be zero".into(),
        };
        assert_eq!(error.to_string(), "amount must not be zero");
    }

    #[test]
    fn unreachable_names_the_server() {
        let error = ClientError::Unreachable {
            server: "https://budget.example.com".into(),
            reason: "connection refused".into(),
        };
        assert_eq!(
            error.to_string(),
            server_unreachable("https://budget.example.com")
        );
    }

    #[test]
    fn only_unauthorized_returns_to_sign_in() {
        assert!(
            ClientError::Unauthorized.is_unauthorized() && !ClientError::BadLogin.is_unauthorized()
        );
    }
}
