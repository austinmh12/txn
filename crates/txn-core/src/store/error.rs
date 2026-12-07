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
