//! Async HTTP client for the `txn-server` JSON API, used by the terminal and
//! desktop apps (the web app calls the same routes with the browser's
//! `fetch`).
//!
//! [`Client::sign_in`] checks the password and gives a [`SignIn`]: a
//! signed-in [`Client`], or a two-factor [`Challenge`] to answer with
//! [`Challenge::verify`]. A [`Client`] sends its session token as
//! `Authorization: Bearer <token>` on every call. Its methods are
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
//! let options = txn_client::SignInOptions::default();
//! let client = match txn_client::Client::sign_in(&server, &credentials, options).await? {
//!     txn_client::SignIn::Signed(client) => client,
//!     txn_client::SignIn::TwoFactor(challenge) => {
//!         // Ask for the code (and "Remember this device"), then:
//!         challenge.verify("123456", false).await?.client
//!     }
//! };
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
    AccountUpdate, BudgetChange, BudgetSaved, CategoryGroupChange, CategoryGrouped, DataReset,
    DeleteCategoryResponse, GroupBudgetSaved, ImportResponse, LowBalanceChange, LowBalanceSaved,
    PasswordChange, RecoveryCodes, RepeatDeleted, RepeatSaved, RestoreSummary, SessionResponse,
    SessionsEnded, SettingsResponse, SignInResponse, SignedInDevice, SuggestionAccepted,
    TrackedResponse, TwoFactorSetup, TwoFactorStatus, TwoFactorVerify, Versions,
};
use txn_core::auto_backup::{AutoBackup, AutoBackupId};
use txn_core::backup::Backup;
use txn_core::bulk::{BulkEdit, BulkEdited, BulkScope, UpdateWithMatching, UpdatedWithMatching};
use txn_core::import::ImportBatch;
use txn_core::import_profiles::{ImportProfile, ImportProfileDraft, ProfileSaved};
use txn_core::suggest::{AcceptSuggestion, SuggestionKey};
use txn_core::undo::{UndoId, UndoPoint, UndoSummary};
use txn_core::{
    Account, AccountId, Budget, Category, CategoryGroup, CategoryGroupId, CategoryId, Credentials,
    DeviceId, GroupBudget, ImportProfileId, LowBalanceLimit, Repeat, RepeatDraft, RepeatId,
    ServerUrl, Snapshot, Transaction, TransactionDraft, TransactionId, UserSettings,
};

pub use error::ClientError;
pub use txn_core::two_factor::DeviceToken;

/// The `User-Agent` sent when [`SignInOptions::user_agent`] isn't changed.
pub const DEFAULT_USER_AGENT: &str = concat!("txn-client/", env!("CARGO_PKG_VERSION"));

/// How long connecting to the server may take.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a whole request may take (imports can be large).
const REQUEST_TIMEOUT: Duration = Duration::from_mins(2);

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

/// How [`Client::sign_in`] presents itself.
#[derive(Debug, Clone, Copy)]
pub struct SignInOptions<'a> {
    /// The `User-Agent` of every request, e.g. `"txn-tui/0.1.0"`: the server
    /// labels a remembered device from it ("Terminal (txn-tui)").
    pub user_agent: &'a str,
    /// The token from an earlier "Remember this device" for this server and
    /// username ([`RememberedDevices`](txn_core::two_factor::RememberedDevices)),
    /// so no code is asked for while it is valid.
    pub device: Option<&'a DeviceToken>,
}

impl Default for SignInOptions<'_> {
    fn default() -> Self {
        Self {
            user_agent: DEFAULT_USER_AGENT,
            device: None,
        }
    }
}

/// What the password step of [`Client::sign_in`] gave.
#[derive(Debug)]
pub enum SignIn {
    /// Signed in (no two-factor sign-in, or a remembered device).
    Signed(Client),
    /// The user has two-factor sign-in: ask for a code and call
    /// [`Challenge::verify`].
    TwoFactor(Challenge),
}

impl SignIn {
    /// The client, for apps that can't ask for a code.
    ///
    /// # Errors
    ///
    /// [`ClientError::TwoFactorRequired`] for a [`SignIn::TwoFactor`].
    pub fn into_client(self) -> Result<Client> {
        match self {
            Self::Signed(client) => Ok(client),
            Self::TwoFactor(_) => Err(ClientError::TwoFactorRequired),
        }
    }
}

/// A pending two-factor sign-in (valid 5 minutes, 5 codes). `Debug` hides
/// the challenge.
pub struct Challenge {
    http: reqwest::Client,
    server: ServerUrl,
    token: String,
}

impl fmt::Debug for Challenge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Challenge")
            .field("server", &self.server)
            .field("token", &"***")
            .finish_non_exhaustive()
    }
}

/// A finished two-factor sign-in.
#[derive(Debug)]
pub struct Verified {
    /// The signed-in client.
    pub client: Client,
    /// The new remembered device token, when `remember` was asked: keep it
    /// for this server and username (never the password or the key).
    pub device: Option<DeviceToken>,
    /// Recovery codes left, when a recovery code was used (show
    /// [`recovery_codes_left`](txn_core::messages::recovery_codes_left)).
    pub recovery_codes_left: Option<u32>,
}

impl Challenge {
    /// Answers the challenge with `code` (6 digits or a recovery code;
    /// spaces, dashes and case don't matter), remembering this device for
    /// 30 days when `remember`. After a wrong code the same challenge can be
    /// tried again.
    ///
    /// # Errors
    ///
    /// [`ClientError::WrongCode`] for a wrong code,
    /// [`ClientError::SignInAgain`] when the challenge ran out (go back to
    /// the password step), [`ClientError::Server`] with 429 while sign-in is
    /// paused, or 503 when the server has no `TXN_SECRET_KEY`.
    pub async fn verify(&self, code: &str, remember: bool) -> Result<Verified> {
        let body = TwoFactorVerify {
            challenge: self.token.clone(),
            code: code.to_owned(),
            remember,
        };
        let request = ApiRequest::verify_two_factor(&body)?;
        let response = execute(&self.http, &self.server, None, request).await?;
        let session: SessionResponse = decode(response).await?;
        let device = session.device.clone().map(DeviceToken::new);
        let recovery_codes_left = session.recovery_codes_left;
        Ok(Verified {
            client: Client::from_session(self.http.clone(), &self.server, session),
            device,
            recovery_codes_left,
        })
    }
}

impl Client {
    /// Signs in to `server` with the password (and the remembered device
    /// token in `options`, if any).
    ///
    /// # Errors
    ///
    /// [`ClientError::BadLogin`] for a wrong username or password,
    /// [`ClientError::Unreachable`] when nothing answers at `server`, or
    /// [`ClientError::Server`] / [`ClientError::Decode`] when the server
    /// fails or answers something unexpected (503 when the user has
    /// two-factor sign-in and the server has no `TXN_SECRET_KEY`).
    pub async fn sign_in(
        server: &ServerUrl,
        credentials: &Credentials,
        options: SignInOptions<'_>,
    ) -> Result<SignIn> {
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .user_agent(options.user_agent)
            .build()
            .map_err(|error| ClientError::Unreachable {
                server: server.to_string(),
                reason: error.to_string(),
            })?;
        let device = options.device.map(DeviceToken::as_str);
        let request = ApiRequest::sign_in_with_device(credentials, device)?;
        let response = execute(&http, server, None, request).await?;
        match decode(response).await? {
            SignInResponse::Session(session) => {
                Ok(SignIn::Signed(Self::from_session(http, server, session)))
            }
            SignInResponse::TwoFactor { two_factor } => Ok(SignIn::TwoFactor(Challenge {
                http,
                server: server.clone(),
                token: two_factor.challenge,
            })),
        }
    }

    fn from_session(http: reqwest::Client, server: &ServerUrl, session: SessionResponse) -> Self {
        Self {
            inner: Arc::new(Inner {
                http,
                server: server.clone(),
                token: session.token,
                username: session.username,
            }),
        }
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

    // ---- two-factor sign-in ------------------------------------------------

    /// Whether two-factor sign-in is on, recovery codes left and the
    /// remembered devices (this one marked `current`).
    ///
    /// # Errors
    ///
    /// See [`ClientError`].
    pub async fn two_factor(&self) -> Result<TwoFactorStatus> {
        self.call(ApiRequest::two_factor_status()).await
    }

    /// Starts setting up: a new pending key to show as a QR code and text.
    ///
    /// # Errors
    ///
    /// [`ClientError::BadLogin`] for a wrong password (show
    /// [`WRONG_PASSWORD`](txn_core::messages::WRONG_PASSWORD)),
    /// [`ClientError::Server`] with 503 without `TXN_SECRET_KEY`.
    pub async fn start_two_factor_setup(&self, password: &str) -> Result<TwoFactorSetup> {
        self.call(ApiRequest::start_two_factor_setup(password)?)
            .await
    }

    /// Turns two-factor sign-in on with a code for the pending key; returns
    /// the recovery codes (show them once).
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 422
    /// ([`WRONG_SETUP_CODE`](txn_core::messages::WRONG_SETUP_CODE)) for a
    /// wrong code, 409 without a pending key.
    pub async fn enable_two_factor(&self, code: &str) -> Result<Vec<String>> {
        let codes: RecoveryCodes = self.call(ApiRequest::enable_two_factor(code)?).await?;
        Ok(codes.recovery_codes)
    }

    /// Turns two-factor sign-in off (deleting the recovery codes and every
    /// remembered device).
    ///
    /// # Errors
    ///
    /// [`ClientError::BadLogin`] for a wrong password.
    pub async fn disable_two_factor(&self, password: &str) -> Result<()> {
        self.call_empty(ApiRequest::disable_two_factor(password)?)
            .await
    }

    /// Replaces the recovery codes; returns the new ones (show them once).
    ///
    /// # Errors
    ///
    /// [`ClientError::BadLogin`] for a wrong password,
    /// [`ClientError::Server`] with 409 while two-factor sign-in is off.
    pub async fn new_recovery_codes(&self, password: &str) -> Result<Vec<String>> {
        let codes: RecoveryCodes = self.call(ApiRequest::new_recovery_codes(password)?).await?;
        Ok(codes.recovery_codes)
    }

    /// Forgets remembered device `id`.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 404 for a missing device.
    pub async fn forget_device(&self, id: DeviceId) -> Result<()> {
        self.call_empty(ApiRequest::forget_device(id)).await
    }

    /// Forgets every remembered device.
    ///
    /// # Errors
    ///
    /// See [`ClientError`].
    pub async fn forget_all_devices(&self) -> Result<()> {
        self.call_empty(ApiRequest::forget_all_devices()).await
    }

    // ---- signed-in devices ---------------------------------------------------

    /// The user's signed-in devices (`GET /api/sessions`), this one first,
    /// then the most recently used.
    ///
    /// # Errors
    ///
    /// See [`ClientError`]; [`ClientError::Unauthorized`] means sign in again.
    pub async fn signed_in_devices(&self) -> Result<Vec<SignedInDevice>> {
        self.call(ApiRequest::signed_in_devices()).await
    }

    /// Signs out every other device of the user (`DELETE /api/sessions`);
    /// this one stays signed in. Returns how many were signed out.
    ///
    /// # Errors
    ///
    /// See [`ClientError`].
    pub async fn sign_out_other_devices(&self) -> Result<u64> {
        let ended: SessionsEnded = self.call(ApiRequest::sign_out_other_devices()).await?;
        Ok(ended.ended)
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

    /// The user's automatic backups (taken by the server once a day),
    /// newest first.
    ///
    /// # Errors
    ///
    /// See [`ClientError`].
    pub async fn automatic_backups(&self) -> Result<Vec<AutoBackup>> {
        self.call(ApiRequest::automatic_backups()).await
    }

    /// Automatic backup `id`, to save as a file or pass to
    /// [`restore`](Self::restore).
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 404 for a missing one, or see
    /// [`ClientError`].
    pub async fn automatic_backup(&self, id: AutoBackupId) -> Result<Backup> {
        self.call(ApiRequest::automatic_backup(id)).await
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

    /// Sets (or, with `limit: None`, removes) the account's low-balance
    /// limit. Returns the saved limit, or `None` after a removal.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 404 (missing account), or see
    /// [`ClientError`].
    pub async fn set_low_balance_limit(
        &self,
        id: AccountId,
        change: &LowBalanceChange,
    ) -> Result<Option<LowBalanceLimit>> {
        let response: LowBalanceSaved = self
            .call(ApiRequest::set_low_balance_limit(id, change)?)
            .await?;
        Ok(response.limit)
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

    // ---- category groups --------------------------------------------------

    /// Moves the category into the named group (created when new) or, with
    /// `group: None`, out of its group. Returns the group it is in now.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 404 (missing category), or see
    /// [`ClientError`].
    pub async fn set_category_group(
        &self,
        id: CategoryId,
        change: &CategoryGroupChange,
    ) -> Result<Option<CategoryGroup>> {
        let response: CategoryGrouped = self
            .call(ApiRequest::set_category_group(id, change)?)
            .await?;
        Ok(response.group)
    }

    /// Renames a group.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 404 (missing group), 409 (name taken)
    /// or 422 (blank), or see [`ClientError`].
    pub async fn rename_category_group(
        &self,
        id: CategoryGroupId,
        name: &str,
    ) -> Result<CategoryGroup> {
        self.call(ApiRequest::rename_category_group(id, name)?)
            .await
    }

    /// Deletes a group (its categories stay, ungrouped), returning it as it
    /// was.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 404 (missing group), or see
    /// [`ClientError`].
    pub async fn delete_category_group(&self, id: CategoryGroupId) -> Result<CategoryGroup> {
        self.call(ApiRequest::delete_category_group(id)).await
    }

    /// Sets (or, with `amount: None`, removes) one entry of the group's
    /// monthly budget. Returns the saved entry, or `None` after a removal.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 404 (missing group or entry) or 422
    /// (negative amount), or see [`ClientError`].
    pub async fn set_group_budget(
        &self,
        id: CategoryGroupId,
        change: &BudgetChange,
    ) -> Result<Option<GroupBudget>> {
        let response: GroupBudgetSaved =
            self.call(ApiRequest::set_group_budget(id, change)?).await?;
        Ok(response.budget)
    }

    // ---- import profiles ----------------------------------------------------

    /// The user's import profiles, by name ignoring case.
    ///
    /// # Errors
    ///
    /// See [`ClientError`].
    pub async fn import_profiles(&self) -> Result<Vec<ImportProfile>> {
        self.call(ApiRequest::import_profiles()).await
    }

    /// Saves an import profile, replacing one of the same name ignoring case
    /// ([`ProfileSaved::replaced`] says so).
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 422 (blank or long name, required
    /// columns missing), or see [`ClientError`].
    pub async fn save_import_profile(&self, draft: &ImportProfileDraft) -> Result<ProfileSaved> {
        self.call(ApiRequest::save_import_profile(draft)?).await
    }

    /// Deletes an import profile and returns it.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 404 for a missing profile, or see
    /// [`ClientError`].
    pub async fn delete_import_profile(&self, id: ImportProfileId) -> Result<ImportProfile> {
        self.call(ApiRequest::delete_import_profile(id)).await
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

    /// Makes a repeat suggestion a repeat, attaching its past transactions.
    /// Returns the repeat, how many past transactions were attached and how
    /// many new ones were saved.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 404 (a transaction is gone or already in
    /// a repeat) or 422, or see [`ClientError`].
    pub async fn accept_suggestion(
        &self,
        accept: &AcceptSuggestion,
    ) -> Result<(Repeat, usize, usize)> {
        let response: SuggestionAccepted =
            self.call(ApiRequest::accept_suggestion(accept)?).await?;
        Ok((response.repeat, response.attached, response.created))
    }

    /// Dismisses a repeat suggestion so it is not suggested again. Returns
    /// the key as stored.
    ///
    /// # Errors
    ///
    /// [`ClientError::Server`] with 422 (blank description), or see
    /// [`ClientError`].
    pub async fn dismiss_suggestion(&self, key: &SuggestionKey) -> Result<SuggestionKey> {
        self.call(ApiRequest::dismiss_suggestion(key)?).await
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
