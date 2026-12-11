//! JSON request/response bodies shared by the API server and the web client.
//!
//! Routes (all under `/api`):
//!
//! | Method & path | Body | Response |
//! |---|---|---|
//! | `POST /session` | [`Credentials`](crate::signin::Credentials) | 204, sets the [`SESSION_COOKIE`] |
//! | `DELETE /session` | | 204, closes the connection and clears the cookie |
//! | `GET /snapshot` | | [`Snapshot`](crate::Snapshot) |
//! | `GET/POST /categories`, `PUT /categories/{id}` | [`NameRequest`] | `Category` |
//! | `DELETE /categories/{id}` | | [`DeleteCategoryResponse`] |
//! | `GET /accounts`, `PATCH /accounts/{id}` | [`AccountUpdate`] | `Account` |
//! | `PATCH /accounts` | [`TrackAll`](crate::accounts::TrackAll) | [`TrackedResponse`] |
//! | `POST /accounts/rename` | [`RenameAccounts`](crate::accounts::RenameAccounts) | [`AccountsRenamed`](crate::accounts::AccountsRenamed) |
//! | `POST /accounts/{id}/merge` | [`MergeRequest`] | [`AccountMerge`](crate::accounts::AccountMerge) |
//! | `GET/POST /bills`, `PUT/DELETE /bills/{id}` | `BillDraft` | `Bill` |
//! | `GET/POST /transactions`, `PUT/DELETE /transactions/{id}` | `TransactionDraft` | `Transaction` |
//! | `POST /transactions/batch` | `Vec<TransactionDraft>` | [`CreatedResponse`] |
//! | `PUT /transactions/bulk` | [`BulkEdit`](crate::bulk::BulkEdit) | [`BulkEdited`](crate::bulk::BulkEdited) |
//! | `PUT /transactions/{id}/matching` | [`UpdateWithMatching`](crate::bulk::UpdateWithMatching) | [`UpdatedWithMatching`](crate::bulk::UpdatedWithMatching) |
//! | `POST /transactions/import` | [`ImportBatch`](crate::import::ImportBatch) | [`ImportResponse`] |
//! | `DELETE /data` | | [`DataReset`] |
//!
//! Every route except `POST /session` needs a signed-in session (the
//! [`SESSION_COOKIE`]); without one it answers 401 with
//! [`NOT_SIGNED_IN`](crate::messages::NOT_SIGNED_IN), and the web app goes back
//! to the sign-in page. A failed sign-in answers 401 (wrong login), 502
//! (server unreachable or database not creatable) or 500, with the
//! [`ConnectError`](crate::store::ConnectError) message.
//!
//! Errors use [`ErrorResponse`].

use serde::{Deserialize, Serialize};

use crate::model::AccountId;

/// Name of the `HttpOnly` cookie that carries the web session id.
pub const SESSION_COOKIE: &str = "txn_session";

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

/// Body for merging an account into another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeRequest {
    /// The account that remains.
    pub into: AccountId,
}

/// Response to Track All / Untrack All.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackedResponse {
    /// Accounts changed.
    pub changed: u64,
}

/// Response to saving several transactions at once (a repeating entry).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatedResponse {
    /// Transactions saved.
    pub created: usize,
}

/// Response to importing transactions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportResponse {
    /// Transactions saved.
    pub imported: usize,
}

/// Response to deleting all data (Settings → Reset): how many rows of each
/// kind were removed. The built-in "Other" and "Start" categories are kept
/// and not counted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataReset {
    /// Transactions removed.
    pub transactions: u64,
    /// Bills removed.
    pub bills: u64,
    /// Accounts removed.
    pub accounts: u64,
    /// User categories removed.
    pub categories: u64,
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
