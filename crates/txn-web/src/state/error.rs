//! Errors shown to the user in the status line.

use txn_core::FormError;

use super::api::ApiError;

/// A failure while preparing or sending a change.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UiError {
    /// The form contents are invalid.
    #[error(transparent)]
    Form(#[from] FormError),
    /// The API call could not be built or failed.
    #[error(transparent)]
    Api(#[from] ApiError),
}
