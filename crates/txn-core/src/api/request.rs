//! Requests to the `txn-server` JSON API, built as plain data so they can be
//! checked in tests and sent by any HTTP client (the browser's `fetch` in
//! `txn-web`, `reqwest` in `txn-client`). Each builder names one route of
//! the [`api`](super) table; paths start with `/api`.

use serde::Serialize;

use super::{
    AccountUpdate, BudgetChange, ErrorResponse, LowBalanceChange, MergeRequest, NameRequest,
    PasswordChange, ReconcileRequest, TwoFactorVerify,
};
use crate::accounts::{RenameAccounts, TrackAll};
use crate::auto_backup::AutoBackupId;
use crate::backup::Backup;
use crate::bulk::{BulkEdit, UpdateWithMatching};
use crate::import::ImportBatch;
use crate::import_profiles::ImportProfileDraft;
use crate::model::{
    AccountId, CategoryGroupId, CategoryId, DeviceId, ImportProfileId, RepeatDraft, RepeatId,
    TransactionDraft, TransactionId,
};
use crate::settings::UserSettings;
use crate::signin::Credentials;
use crate::suggest::{AcceptSuggestion, SuggestionKey};
use crate::undo::UndoId;

/// Path prefix of every API route.
pub const API_BASE: &str = "/api";

/// HTTP method of an [`ApiRequest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// `GET`
    Get,
    /// `POST`
    Post,
    /// `PUT`
    Put,
    /// `PATCH`
    Patch,
    /// `DELETE`
    Delete,
}

/// A fully described API call: method, path and optional JSON body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiRequest {
    /// HTTP method.
    pub method: Method,
    /// Absolute path, e.g. `/api/transactions/7`.
    pub path: String,
    /// Serialized JSON body, if any.
    pub body: Option<String>,
}

/// Why an API call failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApiError {
    /// The server answered with an error status.
    #[error("{message}")]
    Server {
        /// HTTP status code.
        status: u16,
        /// The server's `error` text, or a description of the status.
        message: String,
    },
    /// The request never got a response.
    #[error("could not reach the server: {0}")]
    Network(String),
    /// The request body could not be serialized.
    #[error("could not encode the request: {0}")]
    Encode(String),
    /// The response body was not what the client expected.
    #[error("unexpected response from the server: {0}")]
    Decode(String),
}

impl ApiError {
    /// Builds the error for a non-success response from its status and body
    /// text, preferring the server's `{ "error": ... }` message.
    #[must_use]
    pub fn from_response(status: u16, body: &str) -> Self {
        let message = match serde_json::from_str::<ErrorResponse>(body) {
            Ok(parsed) => parsed.error,
            Err(_) if !body.trim().is_empty() => body.trim().to_owned(),
            Err(_) => format!("request failed with status {status}"),
        };
        Self::Server { status, message }
    }

    /// Whether the server answered 401: the session is missing or expired
    /// (or, when signing in, the login was wrong).
    #[must_use]
    pub const fn is_unauthorized(&self) -> bool {
        matches!(self, Self::Server { status: 401, .. })
    }
}

impl ApiRequest {
    fn new(method: Method, path: &str) -> Self {
        Self {
            method,
            path: format!("{API_BASE}{path}"),
            body: None,
        }
    }

    fn with_json<T: Serialize + ?Sized>(
        method: Method,
        path: &str,
        body: &T,
    ) -> Result<Self, ApiError> {
        let json = serde_json::to_string(body).map_err(|e| ApiError::Encode(e.to_string()))?;
        Ok(Self {
            body: Some(json),
            ..Self::new(method, path)
        })
    }

    /// `POST /api/session`: signs in. The server answers with a
    /// [`SessionResponse`](super::SessionResponse) and also sets the session
    /// cookie the browser sends with every later request.
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn sign_in(credentials: &Credentials) -> Result<Self, ApiError> {
        Self::with_json(Method::Post, "/session", credentials)
    }

    /// `POST /api/session` sending the remembered `device` token too
    /// (terminal and desktop; the web app relies on its cookie). Answered
    /// with a [`SignInResponse`](super::SignInResponse): a session, or a
    /// two-factor challenge for [`ApiRequest::verify_two_factor`].
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn sign_in_with_device(
        credentials: &Credentials,
        device: Option<&str>,
    ) -> Result<Self, ApiError> {
        Self::with_json(
            Method::Post,
            "/session",
            &SignInBody {
                username: &credentials.username,
                password: &credentials.password,
                device,
            },
        )
    }

    /// `POST /api/session/two-factor`: answers a two-factor challenge with a
    /// code, answered with a [`SessionResponse`](super::SessionResponse)
    /// (with `device` when `remember`). A wrong code answers 401
    /// [`WRONG_CODE`](crate::messages::WRONG_CODE); a challenge that ran out
    /// 401 [`SIGN_IN_AGAIN`](crate::messages::SIGN_IN_AGAIN).
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn verify_two_factor(body: &TwoFactorVerify) -> Result<Self, ApiError> {
        Self::with_json(Method::Post, "/session/two-factor", body)
    }

    /// `GET /api/two-factor`, answered with a
    /// [`TwoFactorStatus`](super::TwoFactorStatus).
    #[must_use]
    pub fn two_factor_status() -> Self {
        Self::new(Method::Get, "/two-factor")
    }

    /// `POST /api/two-factor/setup` with the user's `password`: makes a new
    /// pending key, answered with [`TwoFactorSetup`](super::TwoFactorSetup).
    /// A wrong password answers 401 [`BAD_LOGIN`](crate::messages::BAD_LOGIN).
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn start_two_factor_setup(password: &str) -> Result<Self, ApiError> {
        Self::with_json(
            Method::Post,
            "/two-factor/setup",
            &PasswordBody { password },
        )
    }

    /// `POST /api/two-factor/enable` with a code for the pending key: turns
    /// two-factor sign-in on, answered with
    /// [`RecoveryCodes`](super::RecoveryCodes). A wrong code answers 422
    /// [`WRONG_SETUP_CODE`](crate::messages::WRONG_SETUP_CODE).
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn enable_two_factor(code: &str) -> Result<Self, ApiError> {
        Self::with_json(Method::Post, "/two-factor/enable", &CodeBody { code })
    }

    /// `POST /api/two-factor/disable` with the user's `password` (204).
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn disable_two_factor(password: &str) -> Result<Self, ApiError> {
        Self::with_json(
            Method::Post,
            "/two-factor/disable",
            &PasswordBody { password },
        )
    }

    /// `POST /api/two-factor/recovery-codes` with the user's `password`:
    /// replaces the recovery codes, answered with
    /// [`RecoveryCodes`](super::RecoveryCodes).
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn new_recovery_codes(password: &str) -> Result<Self, ApiError> {
        Self::with_json(
            Method::Post,
            "/two-factor/recovery-codes",
            &PasswordBody { password },
        )
    }

    /// `DELETE /api/two-factor/devices/{id}`: forgets one remembered device
    /// (204).
    #[must_use]
    pub fn forget_device(id: DeviceId) -> Self {
        Self::new(Method::Delete, &format!("/two-factor/devices/{id}"))
    }

    /// `DELETE /api/two-factor/devices`: forgets every remembered device
    /// (204).
    #[must_use]
    pub fn forget_all_devices() -> Self {
        Self::new(Method::Delete, "/two-factor/devices")
    }

    /// `GET /api/sessions`: the user's signed-in devices, answered with
    /// `Vec<`[`SignedInDevice`](super::SignedInDevice)`>` (this one first).
    #[must_use]
    pub fn signed_in_devices() -> Self {
        Self::new(Method::Get, "/sessions")
    }

    /// `DELETE /api/sessions`: signs out every other device of the user,
    /// answered with [`SessionsEnded`](super::SessionsEnded).
    #[must_use]
    pub fn sign_out_other_devices() -> Self {
        Self::new(Method::Delete, "/sessions")
    }

    /// `DELETE /api/session`: signs out, deleting the session.
    #[must_use]
    pub fn sign_out() -> Self {
        Self::new(Method::Delete, "/session")
    }

    /// `GET /api/settings`, answered with a
    /// [`SettingsResponse`](super::SettingsResponse): the [`UserSettings`]
    /// and the settings version they reflect.
    #[must_use]
    pub fn settings() -> Self {
        Self::new(Method::Get, "/settings")
    }

    /// `PUT /api/settings`: saves the user's settings.
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn save_settings(settings: &UserSettings) -> Result<Self, ApiError> {
        Self::with_json(Method::Put, "/settings", settings)
    }

    /// `PUT /api/password`: changes the signed-in user's password.
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn change_password(change: &PasswordChange) -> Result<Self, ApiError> {
        Self::with_json(Method::Put, "/password", change)
    }

    /// `POST /api/data/reset` with the user's `password`: deletes every
    /// transaction, repeat, account, reconciliation and user category,
    /// answered with [`DataReset`](super::DataReset). A wrong password
    /// answers 401 [`BAD_LOGIN`](crate::messages::BAD_LOGIN).
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn delete_all_data(password: &str) -> Result<Self, ApiError> {
        Self::with_json(Method::Post, "/data/reset", &ResetBody { password })
    }

    /// `GET /api/backup`, answered with a [`Backup`] of all the user's data.
    #[must_use]
    pub fn backup() -> Self {
        Self::new(Method::Get, "/backup")
    }

    /// `POST /api/restore`: replaces all the user's data and settings with
    /// `backup`, after checking `password`. Answered with
    /// [`RestoreSummary`](super::RestoreSummary); a wrong password answers
    /// 401 [`BAD_LOGIN`](crate::messages::BAD_LOGIN).
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn restore(password: &str, backup: &Backup) -> Result<Self, ApiError> {
        Self::with_json(Method::Post, "/restore", &RestoreBody { password, backup })
    }

    /// `GET /api/backups/automatic`: the user's automatic backups, newest
    /// first, answered with `Vec<`[`AutoBackup`](crate::auto_backup::AutoBackup)`>`.
    #[must_use]
    pub fn automatic_backups() -> Self {
        Self::new(Method::Get, "/backups/automatic")
    }

    /// `GET /api/backups/automatic/{id}`: automatic backup `id`, answered
    /// with its [`Backup`] (to save, or to send back with
    /// [`restore`](Self::restore)).
    #[must_use]
    pub fn automatic_backup(id: AutoBackupId) -> Self {
        Self::new(Method::Get, &format!("/backups/automatic/{id}"))
    }

    /// `GET /api/undo`: the user's restore points, newest first, answered
    /// with `Vec<`[`UndoPoint`](crate::undo::UndoPoint)`>`.
    #[must_use]
    pub fn undo_points() -> Self {
        Self::new(Method::Get, "/undo")
    }

    /// `POST /api/undo/{id}`: puts the user's data back as it was before
    /// restore point `id` (undoing every change since too, keeping their
    /// settings), answered with [`UndoSummary`](crate::undo::UndoSummary).
    #[must_use]
    pub fn undo(id: UndoId) -> Self {
        Self::new(Method::Post, &format!("/undo/{id}"))
    }

    /// `GET /api/version`: the user's change counters, answered with
    /// [`Versions`](super::Versions). Cheap; apps poll it every
    /// [`POLL_INTERVAL`](crate::sync::POLL_INTERVAL).
    #[must_use]
    pub fn versions() -> Self {
        Self::new(Method::Get, "/version")
    }

    /// `GET /api/snapshot`: every category, account, transaction, repeat,
    /// reconciliation and budget, with the data version it reflects.
    #[must_use]
    pub fn snapshot() -> Self {
        Self::new(Method::Get, "/snapshot")
    }

    /// `GET /api/categories`: every category.
    #[must_use]
    pub fn categories() -> Self {
        Self::new(Method::Get, "/categories")
    }

    /// `GET /api/accounts`: every account.
    #[must_use]
    pub fn accounts() -> Self {
        Self::new(Method::Get, "/accounts")
    }

    /// `GET /api/transactions`: every transaction.
    #[must_use]
    pub fn transactions() -> Self {
        Self::new(Method::Get, "/transactions")
    }

    /// `POST /api/categories` with `{ "name": name }`.
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn create_category(name: &str) -> Result<Self, ApiError> {
        Self::with_json(Method::Post, "/categories", &name_request(name))
    }

    /// `PUT /api/categories/{id}` with `{ "name": name }`.
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn rename_category(id: CategoryId, name: &str) -> Result<Self, ApiError> {
        Self::with_json(
            Method::Put,
            &format!("/categories/{id}"),
            &name_request(name),
        )
    }

    /// `DELETE /api/categories/{id}`, answered with
    /// [`DeleteCategoryResponse`](super::DeleteCategoryResponse).
    #[must_use]
    pub fn delete_category(id: CategoryId) -> Self {
        Self::new(Method::Delete, &format!("/categories/{id}"))
    }

    /// `PUT /api/categories/{id}/budget`: sets (or, with `amount: None`,
    /// removes) one entry of the category's monthly budget, answered with
    /// [`BudgetSaved`](super::BudgetSaved).
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn set_budget(id: CategoryId, change: &BudgetChange) -> Result<Self, ApiError> {
        Self::with_json(Method::Put, &format!("/categories/{id}/budget"), change)
    }

    /// `PUT /api/categories/{id}/group`: moves the category into the named
    /// group (created when new) or, with `group: None`, out of its group;
    /// answered with [`CategoryGrouped`](super::CategoryGrouped).
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn set_category_group(
        id: CategoryId,
        change: &super::CategoryGroupChange,
    ) -> Result<Self, ApiError> {
        Self::with_json(Method::Put, &format!("/categories/{id}/group"), change)
    }

    /// `PUT /api/category-groups/{id}` with `{ "name": name }`, answered
    /// with the renamed `CategoryGroup`.
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn rename_category_group(id: CategoryGroupId, name: &str) -> Result<Self, ApiError> {
        Self::with_json(
            Method::Put,
            &format!("/category-groups/{id}"),
            &name_request(name),
        )
    }

    /// `DELETE /api/category-groups/{id}`, answered with the deleted
    /// `CategoryGroup`.
    #[must_use]
    pub fn delete_category_group(id: CategoryGroupId) -> Self {
        Self::new(Method::Delete, &format!("/category-groups/{id}"))
    }

    /// `PUT /api/category-groups/{id}/budget`: sets (or, with `amount:
    /// None`, removes) one entry of the group's monthly budget, answered with
    /// [`GroupBudgetSaved`](super::GroupBudgetSaved).
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn set_group_budget(id: CategoryGroupId, change: &BudgetChange) -> Result<Self, ApiError> {
        Self::with_json(
            Method::Put,
            &format!("/category-groups/{id}/budget"),
            change,
        )
    }

    /// `GET /api/import-profiles`: the user's import profiles, by name.
    #[must_use]
    pub fn import_profiles() -> Self {
        Self::new(Method::Get, "/import-profiles")
    }

    /// `PUT /api/import-profiles`: saves an import profile, replacing one of
    /// the same name (ignoring case), answered with
    /// [`ProfileSaved`](crate::import_profiles::ProfileSaved).
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn save_import_profile(draft: &ImportProfileDraft) -> Result<Self, ApiError> {
        Self::with_json(Method::Put, "/import-profiles", draft)
    }

    /// `DELETE /api/import-profiles/{id}`, answered with the deleted
    /// [`ImportProfile`](crate::import_profiles::ImportProfile).
    #[must_use]
    pub fn delete_import_profile(id: ImportProfileId) -> Self {
        Self::new(Method::Delete, &format!("/import-profiles/{id}"))
    }

    /// `PUT /api/accounts/{id}/low-balance`: sets (or, with `limit: None`,
    /// removes) the account's low-balance limit, answered with
    /// [`LowBalanceSaved`](super::LowBalanceSaved).
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn set_low_balance_limit(
        id: AccountId,
        change: &LowBalanceChange,
    ) -> Result<Self, ApiError> {
        Self::with_json(Method::Put, &format!("/accounts/{id}/low-balance"), change)
    }

    /// `PATCH /api/accounts/{id}` sending only the fields set in `update`.
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn update_account(id: AccountId, update: &AccountUpdate) -> Result<Self, ApiError> {
        Self::with_json(Method::Patch, &format!("/accounts/{id}"), update)
    }

    /// `PATCH /api/accounts`: track or untrack several accounts.
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn track_accounts(change: &TrackAll) -> Result<Self, ApiError> {
        Self::with_json(Method::Patch, "/accounts", change)
    }

    /// `POST /api/accounts/rename`: rename (and merge) the listed accounts.
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn rename_accounts(body: &RenameAccounts) -> Result<Self, ApiError> {
        Self::with_json(Method::Post, "/accounts/rename", body)
    }

    /// `POST /api/accounts/{id}/merge`: merge account `id` into `into`.
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn merge_account(id: AccountId, into: AccountId) -> Result<Self, ApiError> {
        Self::with_json(
            Method::Post,
            &format!("/accounts/{id}/merge"),
            &MergeRequest { into },
        )
    }

    /// `POST /api/accounts/{id}/reconcile`: clear the listed transactions on
    /// account `id` and save the reconciliation, answered with
    /// [`ReconcileResponse`](super::ReconcileResponse).
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn reconcile(id: AccountId, body: &ReconcileRequest) -> Result<Self, ApiError> {
        Self::with_json(Method::Post, &format!("/accounts/{id}/reconcile"), body)
    }

    /// `POST /api/transactions`
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn create_transaction(draft: &TransactionDraft) -> Result<Self, ApiError> {
        Self::with_json(Method::Post, "/transactions", draft)
    }

    /// `POST /api/repeats`: saves a repeat and its transactions, answered
    /// with [`RepeatSaved`](super::RepeatSaved).
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn create_repeat(draft: &RepeatDraft) -> Result<Self, ApiError> {
        Self::with_json(Method::Post, "/repeats", draft)
    }

    /// `PUT /api/repeats/{id}`: replaces a repeat and its upcoming
    /// transactions, answered with [`RepeatSaved`](super::RepeatSaved).
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn update_repeat(id: RepeatId, draft: &RepeatDraft) -> Result<Self, ApiError> {
        Self::with_json(Method::Put, &format!("/repeats/{id}"), draft)
    }

    /// `DELETE /api/repeats/{id}`, answered with
    /// [`RepeatDeleted`](super::RepeatDeleted).
    #[must_use]
    pub fn delete_repeat(id: RepeatId) -> Self {
        Self::new(Method::Delete, &format!("/repeats/{id}"))
    }

    /// `POST /api/repeats/suggestions`: makes a repeat suggestion a repeat,
    /// answered with [`SuggestionAccepted`](super::SuggestionAccepted).
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn accept_suggestion(accept: &AcceptSuggestion) -> Result<Self, ApiError> {
        Self::with_json(Method::Post, "/repeats/suggestions", accept)
    }

    /// `POST /api/repeats/suggestions/dismissed`: dismisses a repeat
    /// suggestion for good, answered with the stored
    /// [`SuggestionKey`].
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn dismiss_suggestion(key: &SuggestionKey) -> Result<Self, ApiError> {
        Self::with_json(Method::Post, "/repeats/suggestions/dismissed", key)
    }

    /// `PUT /api/transactions/bulk`: copy `bulk`'s fields onto its transactions.
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn bulk_edit(bulk: &BulkEdit) -> Result<Self, ApiError> {
        Self::with_json(Method::Put, "/transactions/bulk", bulk)
    }

    /// `PUT /api/transactions/{id}`
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn update_transaction(
        id: TransactionId,
        draft: &TransactionDraft,
    ) -> Result<Self, ApiError> {
        Self::with_json(Method::Put, &format!("/transactions/{id}"), draft)
    }

    /// `PUT /api/transactions/{id}/matching`: saves the edited transaction
    /// and copies `body.bulk` to its matches in `body.scope`.
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn update_transaction_with_matching(
        id: TransactionId,
        body: &UpdateWithMatching,
    ) -> Result<Self, ApiError> {
        Self::with_json(Method::Put, &format!("/transactions/{id}/matching"), body)
    }

    /// `POST /api/transactions/import`
    ///
    /// # Errors
    ///
    /// [`ApiError::Encode`] if the body cannot be serialized.
    pub fn import_transactions(batch: &ImportBatch) -> Result<Self, ApiError> {
        Self::with_json(Method::Post, "/transactions/import", batch)
    }

    /// `DELETE /api/transactions/{id}`
    #[must_use]
    pub fn delete_transaction(id: TransactionId) -> Self {
        Self::new(Method::Delete, &format!("/transactions/{id}"))
    }
}

/// [`SignInRequest`](super::SignInRequest) by reference.
#[derive(Serialize)]
struct SignInBody<'a> {
    username: &'a str,
    password: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    device: Option<&'a str>,
}

/// [`PasswordRequest`](super::PasswordRequest) by reference.
#[derive(Serialize)]
struct PasswordBody<'a> {
    password: &'a str,
}

/// [`CodeRequest`](super::CodeRequest) by reference.
#[derive(Serialize)]
struct CodeBody<'a> {
    code: &'a str,
}

/// [`ResetRequest`](super::ResetRequest) by reference.
#[derive(Serialize)]
struct ResetBody<'a> {
    password: &'a str,
}

/// [`RestoreRequest`](super::RestoreRequest) by reference, so a large
/// backup isn't copied to be sent.
#[derive(Serialize)]
struct RestoreBody<'a> {
    password: &'a str,
    backup: &'a Backup,
}

fn name_request(name: &str) -> NameRequest {
    NameRequest {
        name: name.to_owned(),
    }
}

#[cfg(test)]
mod tests;
