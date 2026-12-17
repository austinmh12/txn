use crate::model::ValidationError;
use crate::signin::PasswordError;
use crate::two_factor::TwoFactorError;

/// Failure from a [`Store`](super::Store) or [`UserStore`](super::UserStore)
/// operation.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The input broke a domain rule.
    #[error(transparent)]
    Validation(#[from] ValidationError),
    /// A new password breaks the password rules.
    #[error(transparent)]
    Password(#[from] PasswordError),
    /// The referenced row does not exist (or belongs to another user).
    #[error("{kind} {id} not found")]
    NotFound {
        /// Entity kind, e.g. `"category"`.
        kind: &'static str,
        /// Requested id.
        id: i64,
    },
    /// No user has this username (ignoring case).
    #[error("user \"{username}\" not found")]
    UserNotFound {
        /// The username asked for.
        username: String,
    },
    /// The name is already used by another row (ignoring case).
    #[error("{kind} \"{name}\" already exists")]
    Duplicate {
        /// Entity kind, e.g. `"account"`.
        kind: &'static str,
        /// Conflicting name.
        name: String,
    },
    /// Attempted to edit or delete a built-in category ("Other" or "Start").
    #[error("{}", crate::messages::PROTECTED_CATEGORY)]
    ProtectedCategory,
    /// Wrong username or password.
    #[error("{}", crate::messages::BAD_LOGIN)]
    BadLogin,
    /// A two-factor step was refused (wrong code, expired challenge, missing
    /// server key, ...).
    #[error(transparent)]
    TwoFactor(#[from] TwoFactorError),
    /// The database is missing migrations this build embeds (or has
    /// different ones).
    #[error("{}", crate::messages::schema_out_of_date())]
    SchemaOutOfDate,
    /// Hashing or checking a password, or making a session token, failed
    /// (never a wrong password).
    #[error("password or token handling failed: {0}")]
    Crypto(String),
    /// A migration failed to apply.
    #[error("database migration failed: {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),
    /// Any other database error.
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
}
