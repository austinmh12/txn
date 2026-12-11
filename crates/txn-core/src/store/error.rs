use crate::model::ValidationError;

/// Failure from a [`Store`](super::Store) operation.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The input broke a domain rule.
    #[error(transparent)]
    Validation(#[from] ValidationError),
    /// The referenced row does not exist.
    #[error("{kind} {id} not found")]
    NotFound {
        /// Entity kind, e.g. `"category"`.
        kind: &'static str,
        /// Requested id.
        id: i64,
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
    #[error("the \"Other\" and \"Start\" categories cannot be changed or deleted")]
    ProtectedCategory,
    /// A migration failed to apply.
    #[error("database migration failed: {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),
    /// Any other database error.
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
}

/// Why signing in ([`Store::sign_in`](super::Store::sign_in) or
/// [`Store::connect_or_create`](super::Store::connect_or_create)) failed. The
/// message is shown on the sign-in page.
#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    /// The server refused the username or password.
    #[error("Wrong username or password")]
    BadLogin,
    /// Nothing answered at the address (unknown host, refused, timed out).
    #[error("Could not reach a Postgres server at {host}:{port}", port = crate::signin::PORT)]
    Unreachable {
        /// The address tried.
        host: String,
    },
    /// The `transactions` database was missing and could not be created.
    #[error("Could not create the database (does this user have permission?): {0}")]
    CreateDatabase(sqlx::Error),
    /// Connected, but loading or migrating failed.
    #[error(transparent)]
    Store(#[from] StoreError),
}
