//! JSON request/response bodies shared by the API server and the web client.
//!
//! Routes (all under `/api`):
//!
//! | Method & path | Body | Response |
//! |---|---|---|
//! | `GET /snapshot` | | [`Snapshot`](crate::Snapshot) |
//! | `GET/POST /categories`, `PUT /categories/{id}` | [`NameRequest`] | `Category` |
//! | `DELETE /categories/{id}` | | [`DeleteCategoryResponse`] |
//! | `GET /accounts`, `PATCH /accounts/{id}` | [`AccountUpdate`] | `Account` |
//! | `GET/POST /bills`, `PUT/DELETE /bills/{id}` | `BillDraft` | `Bill` |
//! | `GET/POST /transactions`, `PUT/DELETE /transactions/{id}` | `TransactionDraft` | `Transaction` |
//! | `POST /transactions/import` | [`ImportBatch`](crate::import::ImportBatch) | [`ImportResponse`] |
//!
//! Errors use [`ErrorResponse`].

use serde::{Deserialize, Serialize};

/// Body for creating or renaming a category.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NameRequest {
    /// New name.
    pub name: String,
}

/// Response to deleting a category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteCategoryResponse {
    /// Transactions moved to "Other".
    pub moved: u64,
}

/// Partial update of an account; unset fields are left unchanged.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountUpdate {
    /// New name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// New tracked flag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracked: Option<bool>,
}

/// Response to importing transactions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportResponse {
    /// Transactions saved.
    pub imported: usize,
}

/// Body of every error response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorResponse {
    /// Human-readable message, shown in the status line.
    pub error: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_update_omits_unset_fields() {
        let json = serde_json::to_string(&AccountUpdate {
            tracked: Some(false),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(json, r#"{"tracked":false}"#);
    }

    #[test]
    fn account_update_reads_empty_object() {
        let update: AccountUpdate = serde_json::from_str("{}").unwrap();
        assert_eq!(update, AccountUpdate::default());
    }
}
