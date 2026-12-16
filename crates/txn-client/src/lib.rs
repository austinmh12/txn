//! Async HTTP client for the `txn-server` JSON API, used by the terminal and
//! desktop apps (the web app calls the same routes with the browser's
//! `fetch`).
//!
//! [`Client::sign_in`] starts a session; the returned [`Client`] sends its
//! token as `Authorization: Bearer <token>` on every call. Its methods are
//! named like [`txn_core::UserStore`]'s and take and return the same types,
//! so the apps change little from talking to the database directly. Every
//! request is built by [`txn_core::api::request::ApiRequest`].
//!
//! ```no_run
//! # async fn demo() -> Result<(), txn_client::ClientError> {
//! use txn_core::{Credentials, ServerUrl};
//!
//! let server = ServerUrl::parse("localhost:3000").expect("valid address");
//! let credentials = Credentials {
//!     username: "alice".into(),
//!     password: "password123".into(),
//! };
//! let client = txn_client::Client::sign_in(&server, &credentials).await?;
//! let snapshot = client.snapshot().await?;
//! client.sign_out().await?;
//! # Ok(())
//! # }
//! ```

mod error;

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use serde::de::DeserializeOwned;
use txn_core::accounts::{AccountMerge, AccountsRenamed, RenameAccounts, TrackAll};
use txn_core::api::request::{self, ApiRequest};
use txn_core::api::{
    AccountUpdate, BudgetChange, BudgetSaved, DataReset, DeleteCategoryResponse, ImportResponse,
    PasswordChange, RepeatDeleted, RepeatSaved, RestoreSummary, SessionResponse, SettingsResponse,
    TrackedResponse, Versions,
};
use txn_core::backup::Backup;
use txn_core::bulk::{BulkEdit, BulkEdited, BulkScope, UpdateWithMatching, UpdatedWithMatching};
use txn_core::import::ImportBatch;
use txn_core::undo::{UndoId, UndoPoint, UndoSummary};
use txn_core::{
    Account, AccountId, Budget, Category, CategoryId, Credentials, Repeat, RepeatDraft, RepeatId,
    ServerUrl, Snapshot, Transaction, TransactionDraft, TransactionId, UserSettings,
};

pub use error::ClientError;

/// How long connecting to the server may take.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a whole request may take (imports can be large).
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

type Result<T> = std::result::Result<T, ClientError>;

/// A signed-in session on a `txn-server`. Cheap to clone; clones share the
/// session, so signing out ends it for all of them.
#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
}

struct Inner {
    http: reqwest::Client,
    server: ServerUrl,
    token: String,
    username: String,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("server", &self.inner.server)
            .field("username", &self.inner.username)
            .field("token", &"***")
            .finish_non_exhaustive()
    }
}

impl Client {
    /// Signs in to `server` and keeps the session.
    ///
    /// # Errors
    ///
    /// [`ClientError::BadLogin`] for a wrong username or password,
    /// [`ClientError::Unreachable`] when nothing answers at `server`, or
    /// [`ClientError::Server`] / [`ClientError::Decode`] when the server
    /// fails or answers something unexpected.
    pub async fn sign_in(server: &ServerUrl, credentials: &Credentials) -> Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|error| ClientError::Unreachable {
                server: server.to_string(),
                reason: error.to_string(),
            })?;
        let request = ApiRequest::sign_in(credentials)?;
        let response = execute(&http, server, None, request).await?;
        let session: SessionResponse = decode(response).await?;
        Ok(Self {
            inner: Arc::new(Inner {
                http,
                server: server.clone(),
                token: session.token,
                username: session.username,
            }),
        })
    }

    /// The signed-in user's name, as stored on the server.
    #[must_use]
    pub fn username(&self) -> &str {
        &self.inner.username
    }

    /// The server this client is signed in to.
    #[must_use]
    pub fn server(&self) -> &ServerUrl {
        &self.inner.server
    }

    /// Signs out, ending the session on the server (for every clone).
    ///
    /// # Errors
    ///
    /// [`ClientError::Unreachable`] or [`ClientError::Server`] if the server
    /// could not end the session.
    pub async fn sign_out(self) -> Result<()> {
        self.send(ApiRequest::sign_out()).await.map(drop)
    }

    // ---- settings and password --------------------------------------------

    /// The user's settings (defaults if never saved) with the settings
    /// version they reflect; record it with
    /// [`SyncTracker::loaded_settings`](txn_core::sync::SyncTracker::loaded_settings).
    ///
    /// # Errors
    ///
    /// See [`ClientError`]; [`ClientError::Unauthorized`] means sign in again.
    pub async fn settings(&self) -> Result<SettingsResponse> {
        self.call(ApiRequest::settings()).await
    }

    /// Saves the user's settings.
    ///
    /// # Errors
    ///
    /// See [`ClientError`].
    pub async fn save_settings(&self, settings: &UserSettings) -> Result<()> {
        self.call_empty(ApiRequest::save_settings(settings)?).await
    }

    /// Changes the user's password. The user's other sessions end; this one
    /// stays signed in.
    ///
    /// # Errors
    ///
    /// [`ClientError::BadLogin`] when `current` is wrong, or
    /// [`ClientError::Server`] (422) when `new` breaks the password rules.
    pub async fn change_password(&self, current: &str, new: &str) -> Result<()> {
        let change = PasswordChange {
            current: current.to_owned(),
            new: new.to_owned(),
        };
        self.call_empty(ApiRequest::change_password(&change)?).await
    }

    // ---- everything at once -------------------------------------------------

    /// The user's change counters (`GET /api/version`), polled every
    /// [`POLL_INTERVAL`](txn_core::sync::POLL_INTERVAL) and handed to a
    /// [`SyncTracker`](txn_core::sync::SyncTracker). Cheap: the server reads
    /// one row.
    ///
    /// # Errors
    ///
    /// See [`ClientError`]; [`ClientError::Unauthorized`] means sign in again.
    pub async fn versions(&self) -> Result<Versions> {
        self.call(ApiRequest::versions()).await
    }

    /// Every category, account, transaction, repeat, reconciliation and
    /// budget, with the [`data_version`](Snapshot::data_version) it reflects.
    ///
    /// # Errors
    ///
    /// See [`ClientError`].
    pub async fn snapshot(&self) -> Result<Snapshot> {
        self.call(ApiRequest::snapshot()).await
    }

    /// Deletes every transaction, repeat, account, reconciliation and user
    /// category of this user (the built-in "Other" and "Start" stay), after
    /// the server checks `password`.
    ///
    /// # Errors
    ///
    /// [`ClientError::BadLogin`] for a wrong password (the session is still
    /// fine; show [`WRONG_PASSWORD`](txn_core::messages::WRONG_PASSWORD)),
    /// [`ClientError::Server`] 429 while too many wrong passwords lock the
    /// user, or see [`ClientError`].
    pub async fn reset_all(&self, password: &str) -> Result<DataReset> {
        self.call(ApiRequest::delete_all_data(password)?).await
    }

    /// A backup of all this user's data and settings.
    ///
    /// # Errors
    ///
    /// See [`ClientError`].
    pub async fn backup(&self) -> Result<Backup> {
        self.call(ApiRequest::backup()).await
    }

    /// Replaces all this user's data and settings with `backup`, after the
    /// server checks `password`. Nothing changes if it fails.
    ///
    /// # Errors
    ///
    /// [`ClientError::BadLogin`] for a wrong password (the session is still
    /// fine; show [`WRONG_PASSWORD`](txn_core::messages::WRONG_PASSWORD)),
    /// [`ClientError::Server`] 429 while locked or 422 for a backup that
    /// breaks a rule, or see [`ClientError`].
    pub async fn restore(&self, password: &str, backup: &Backup) -> Result<RestoreSummary> {
        self.call(ApiRequest::restore(password, backup)?).await
    }

    // ---- categories ---------------------------------------------------------

    /// Every category.
    ///
    /// # Errors
    ///
    /// See [`ClientError`].
    pub async fn categories(&self) -> Result<Vec<Category>> {
        self.call(ApiRequest::categories()).await
    }

    /// Creates a category.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 422 (blank) or 409 (name taken), or see
    /// [`ClientError`].
    pub async fn create_category(&self, name: &str) -> Result<Category> {
        self.call(ApiRequest::create_category(name)?).await
    }

    /// Renames a category.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 404, 409, 422 or 403 (built-in), or see
    /// [`ClientError`].
    pub async fn rename_category(&self, id: CategoryId, name: &str) -> Result<Category> {
        self.call(ApiRequest::rename_category(id, name)?).await
    }

    /// Deletes a category, moving its transactions to "Other". Returns how
    /// many moved.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 404 or 403 (built-in), or see
    /// [`ClientError`].
    pub async fn delete_category(&self, id: CategoryId) -> Result<u64> {
        let response: DeleteCategoryResponse = self.call(ApiRequest::delete_category(id)).await?;
        Ok(response.moved)
    }

    /// Sets (or, with `amount: None`, removes) one entry of the category's
    /// monthly budget. Returns the saved entry, or `None` after a removal.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 404 (missing category or entry) or 422
    /// ("Start", negative amount), or see [`ClientError`].
    pub async fn set_budget(
        &self,
        id: CategoryId,
        change: &BudgetChange,
    ) -> Result<Option<Budget>> {
        let response: BudgetSaved = self.call(ApiRequest::set_budget(id, change)?).await?;
        Ok(response.budget)
    }

    // ---- accounts -----------------------------------------------------------

    /// Every account.
    ///
    /// # Errors
    ///
    /// See [`ClientError`].
    pub async fn accounts(&self) -> Result<Vec<Account>> {
        self.call(ApiRequest::accounts()).await
    }

    /// Renames and/or (un)tracks an account in one update.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 404, 409 or 422, or see [`ClientError`].
    pub async fn update_account(&self, id: AccountId, update: &AccountUpdate) -> Result<Account> {
        self.call(ApiRequest::update_account(id, update)?).await
    }

    /// Tracks or untracks the listed accounts. Returns how many changed.
    ///
    /// # Errors
    ///
    /// See [`ClientError`].
    pub async fn set_accounts_tracked(&self, ids: &[AccountId], tracked: bool) -> Result<u64> {
        let change = TrackAll {
            ids: ids.to_vec(),
            tracked,
        };
        let response: TrackedResponse = self.call(ApiRequest::track_accounts(&change)?).await?;
        Ok(response.changed)
    }

    /// Merges account `from` into `into`.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 404 or 422, or see [`ClientError`].
    pub async fn merge_accounts(&self, from: AccountId, into: AccountId) -> Result<AccountMerge> {
        self.call(ApiRequest::merge_account(from, into)?).await
    }

    /// Gives the listed accounts one new name, merging them into one.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 404 or 422, or see [`ClientError`].
    pub async fn rename_accounts(&self, ids: &[AccountId], name: &str) -> Result<AccountsRenamed> {
        let body = RenameAccounts {
            ids: ids.to_vec(),
            name: name.to_owned(),
        };
        self.call(ApiRequest::rename_accounts(&body)?).await
    }

    /// Marks the listed transactions cleared on `account` and saves the
    /// reconciliation. Returns it and how many transactions were cleared.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 404 for a missing account, or 422 when
    /// a transaction isn't on the account or the cleared balance doesn't
    /// match (nothing changes then), or see [`ClientError`].
    pub async fn reconcile(
        &self,
        account: AccountId,
        request: &txn_core::api::ReconcileRequest,
    ) -> Result<(txn_core::Reconciliation, usize)> {
        let response: txn_core::api::ReconcileResponse =
            self.call(ApiRequest::reconcile(account, request)?).await?;
        Ok((response.reconciliation, response.cleared))
    }

    // ---- transactions -------------------------------------------------------

    /// Every transaction.
    ///
    /// # Errors
    ///
    /// See [`ClientError`].
    pub async fn transactions(&self) -> Result<Vec<Transaction>> {
        self.call(ApiRequest::transactions()).await
    }

    /// Saves a new transaction (and any new category or accounts it names).
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 422, or see [`ClientError`].
    pub async fn create_transaction(&self, draft: &TransactionDraft) -> Result<Transaction> {
        self.call(ApiRequest::create_transaction(draft)?).await
    }

    /// Replaces a transaction's fields.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 404 or 422, or see [`ClientError`].
    pub async fn update_transaction(
        &self,
        id: TransactionId,
        draft: &TransactionDraft,
    ) -> Result<Transaction> {
        self.call(ApiRequest::update_transaction(id, draft)?).await
    }

    /// Deletes a transaction.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 404, or see [`ClientError`].
    pub async fn delete_transaction(&self, id: TransactionId) -> Result<()> {
        self.call_empty(ApiRequest::delete_transaction(id)).await
    }

    /// Saves an import. Returns how many transactions were saved.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 422 (nothing is saved), or see
    /// [`ClientError`].
    pub async fn import_transactions(&self, batch: &ImportBatch) -> Result<usize> {
        let response: ImportResponse = self.call(ApiRequest::import_transactions(batch)?).await?;
        Ok(response.imported)
    }

    /// Saves a repeat and its transactions through 12 months after the
    /// server's today. Returns the repeat and how many transactions were
    /// saved.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 422 (nothing is saved), or see
    /// [`ClientError`].
    pub async fn create_repeat(&self, draft: &RepeatDraft) -> Result<(Repeat, usize)> {
        let response: RepeatSaved = self.call(ApiRequest::create_repeat(draft)?).await?;
        Ok((response.repeat, response.created))
    }

    /// Replaces a repeat; its upcoming transactions that weren't edited on
    /// their own are generated again. Returns the repeat and how many
    /// transactions were saved.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 404 for a missing repeat or 422, or see
    /// [`ClientError`].
    pub async fn update_repeat(
        &self,
        id: RepeatId,
        draft: &RepeatDraft,
    ) -> Result<(Repeat, usize)> {
        let response: RepeatSaved = self.call(ApiRequest::update_repeat(id, draft)?).await?;
        Ok((response.repeat, response.created))
    }

    /// Deletes a repeat and its upcoming transactions that weren't edited
    /// on their own. Returns how many transactions were deleted.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 404 for a missing repeat, or see
    /// [`ClientError`].
    pub async fn delete_repeat(&self, id: RepeatId) -> Result<usize> {
        let response: RepeatDeleted = self.call(ApiRequest::delete_repeat(id)).await?;
        Ok(response.removed)
    }

    /// Copies `bulk`'s fields onto its transactions. Returns how many
    /// changed.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 422, or see [`ClientError`].
    pub async fn bulk_edit(&self, bulk: &BulkEdit) -> Result<u64> {
        let response: BulkEdited = self.call(ApiRequest::bulk_edit(bulk)?).await?;
        Ok(response.changed)
    }

    /// Updates a transaction and copies `bulk` onto its matches in `scope`,
    /// in one step. Returns the saved transaction and how many matches
    /// changed.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 404 or 422, or see [`ClientError`].
    pub async fn update_transaction_with_matching(
        &self,
        id: TransactionId,
        draft: &TransactionDraft,
        bulk: &BulkEdit,
        scope: BulkScope,
    ) -> Result<(Transaction, u64)> {
        let body = UpdateWithMatching {
            draft: draft.clone(),
            bulk: bulk.clone(),
            scope,
        };
        let response: UpdatedWithMatching = self
            .call(ApiRequest::update_transaction_with_matching(id, &body)?)
            .await?;
        Ok((response.transaction, response.matching))
    }

    // ---- undo ---------------------------------------------------------------

    /// The user's restore points, newest first.
    ///
    /// # Errors
    ///
    /// See [`ClientError`].
    pub async fn undo_points(&self) -> Result<Vec<UndoPoint>> {
        self.call(ApiRequest::undo_points()).await
    }

    /// Puts the user's data back as it was before restore point `id`
    /// (undoing every change since too; settings stay).
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 404 for a missing point, or see
    /// [`ClientError`].
    pub async fn undo(&self, id: UndoId) -> Result<UndoSummary> {
        self.call(ApiRequest::undo(id)).await
    }

    // ---- plumbing -----------------------------------------------------------

    async fn send(&self, request: ApiRequest) -> Result<reqwest::Response> {
        let inner = &self.inner;
        execute(&inner.http, &inner.server, Some(&inner.token), request).await
    }

    async fn call<T: DeserializeOwned>(&self, request: ApiRequest) -> Result<T> {
        decode(self.send(request).await?).await
    }

    async fn call_empty(&self, request: ApiRequest) -> Result<()> {
        self.send(request).await.map(drop)
    }
}

/// Sends `request` to `server` (with the bearer `token`, if any) and returns
/// the response when its status is a success.
async fn execute(
    http: &reqwest::Client,
    server: &ServerUrl,
    token: Option<&str>,
    request: ApiRequest,
) -> Result<reqwest::Response> {
    let mut builder = http.request(method(request.method), server.join(&request.path));
    if let Some(token) = token {
        builder = builder.bearer_auth(token);
    }
    if let Some(body) = request.body {
        builder = builder
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body);
    }
    let response = builder
        .send()
        .await
        .map_err(|error| ClientError::Unreachable {
            server: server.to_string(),
            reason: error.to_string(),
        })?;
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response.text().await.unwrap_or_default();
    Err(ClientError::from(request::ApiError::from_response(
        status.as_u16(),
        &body,
    )))
}

/// Reads a successful response's JSON body.
async fn decode<T: DeserializeOwned>(response: reqwest::Response) -> Result<T> {
    response
        .json()
        .await
        .map_err(|error| ClientError::Decode(error.to_string()))
}

fn method(method: request::Method) -> reqwest::Method {
    match method {
        request::Method::Get => reqwest::Method::GET,
        request::Method::Post => reqwest::Method::POST,
        request::Method::Put => reqwest::Method::PUT,
        request::Method::Patch => reqwest::Method::PATCH,
        request::Method::Delete => reqwest::Method::DELETE,
    }
}
