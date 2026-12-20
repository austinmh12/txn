//! JSON request/response bodies shared by the API server and the web client.
//!
//! Routes (all under `/api`); [`request`] builds a request for each one:
//!
//! | Method & path | Body | Response |
//! |---|---|---|
//! | `POST /session` | [`SignInRequest`] (or plain [`Credentials`](crate::signin::Credentials)) | [`SignInResponse`]: a [`SessionResponse`] (also sets the [`SESSION_COOKIE`]) or a two-factor challenge |
//! | `POST /session/two-factor` | [`TwoFactorVerify`] | [`SessionResponse`] (with `device` when `remember`; also sets the [`SESSION_COOKIE`], and the [`DEVICE_COOKIE`] when `remember`) |
//! | `DELETE /session` | | 204, deletes the session and clears the cookie |
//! | `GET /two-factor` | | [`TwoFactorStatus`] |
//! | `POST /two-factor/setup` | [`PasswordRequest`] | [`TwoFactorSetup`] (a pending key; not on yet) |
//! | `POST /two-factor/enable` | [`CodeRequest`] | [`RecoveryCodes`] (shown once) |
//! | `POST /two-factor/disable` | [`PasswordRequest`] | 204; deletes the key, recovery codes and remembered devices |
//! | `POST /two-factor/recovery-codes` | [`PasswordRequest`] | [`RecoveryCodes`] (the old ones stop working) |
//! | `DELETE /two-factor/devices/{id}` | | 204 (404 for a missing or another user's device) |
//! | `DELETE /two-factor/devices` | | 204; forgets every remembered device |
//! | `GET /sessions` | | `Vec<`[`SignedInDevice`]`>`: live sessions, this one first, then most recently used |
//! | `DELETE /sessions` | | [`SessionsEnded`]; signs out every other session of the user |
//! | `GET /settings` | | [`SettingsResponse`] (the settings' fields plus `settings_version`) |
//! | `PUT /settings` | [`UserSettings`](crate::settings::UserSettings) | 204; moves the settings version |
//! | `GET /version` | | [`Versions`] (`data`, `settings`) |
//! | `PUT /password` | [`PasswordChange`] | 204; other sessions of the user are signed out |
//! | `GET /snapshot` | | [`Snapshot`](crate::Snapshot) (with the `data_version` it reflects) |
//! | `GET/POST /categories`, `PUT /categories/{id}` | [`NameRequest`] | `Category` |
//! | `DELETE /categories/{id}` | | [`DeleteCategoryResponse`] |
//! | `PUT /categories/{id}/budget` | [`BudgetChange`] | [`BudgetSaved`] (`budget` is `null` after a removal) |
//! | `PUT /categories/{id}/group` | [`CategoryGroupChange`] | [`CategoryGrouped`] |
//! | `PUT /category-groups/{id}` | [`NameRequest`] | `CategoryGroup` |
//! | `DELETE /category-groups/{id}` | | `CategoryGroup` (as it was) |
//! | `PUT /category-groups/{id}/budget` | [`BudgetChange`] | [`GroupBudgetSaved`] |
//! | `GET /import-profiles` | | `Vec<`[`ImportProfile`](crate::import_profiles::ImportProfile)`>`, by name ignoring case |
//! | `PUT /import-profiles` | [`ImportProfileDraft`](crate::import_profiles::ImportProfileDraft) | [`ProfileSaved`](crate::import_profiles::ProfileSaved) (replaces a profile of the same name ignoring case; 422 for a blank name or missing required columns) |
//! | `DELETE /import-profiles/{id}` | | the deleted [`ImportProfile`](crate::import_profiles::ImportProfile) (404 for a missing or another user's) |
//! | `GET /accounts`, `PATCH /accounts/{id}` | [`AccountUpdate`] | `Account` |
//! | `PATCH /accounts` | [`TrackAll`](crate::accounts::TrackAll) | [`TrackedResponse`] |
//! | `POST /accounts/rename` | [`RenameAccounts`](crate::accounts::RenameAccounts) | [`AccountsRenamed`](crate::accounts::AccountsRenamed) |
//! | `POST /accounts/{id}/merge` | [`MergeRequest`] | [`AccountMerge`](crate::accounts::AccountMerge) |
//! | `PUT /accounts/{id}/low-balance` | [`LowBalanceChange`] | [`LowBalanceSaved`] (`limit` is `null` after a removal) |
//! | `POST /accounts/{id}/reconcile` | [`ReconcileRequest`] | [`ReconcileResponse`] |
//! | `GET/POST /transactions`, `PUT/DELETE /transactions/{id}` | `TransactionDraft` | `Transaction` |
//! | `PUT /transactions/bulk` | [`BulkEdit`](crate::bulk::BulkEdit) | [`BulkEdited`](crate::bulk::BulkEdited) |
//! | `PUT /transactions/{id}/matching` | [`UpdateWithMatching`](crate::bulk::UpdateWithMatching) (with a [`BulkScope`](crate::bulk::BulkScope), default `all`) | [`UpdatedWithMatching`](crate::bulk::UpdatedWithMatching) |
//! | `POST /transactions/import` | [`ImportBatch`](crate::import::ImportBatch) | [`ImportResponse`] |
//! | `POST /repeats`, `PUT /repeats/{id}` | `RepeatDraft` | [`RepeatSaved`] (201 for `POST`) |
//! | `DELETE /repeats/{id}` | | [`RepeatDeleted`] |
//! | `POST /repeats/suggestions` | [`AcceptSuggestion`](crate::suggest::AcceptSuggestion) | [`SuggestionAccepted`] (201; 404 when a transaction is missing, another user's or already in a repeat) |
//! | `POST /repeats/suggestions/dismissed` | [`SuggestionKey`](crate::suggest::SuggestionKey) | the [`SuggestionKey`](crate::suggest::SuggestionKey) as stored (trimmed, lower case; 422 for a blank description) |
//! | `POST /data/reset` | [`ResetRequest`] | [`DataReset`] |
//! | `GET /backup` | | [`Backup`](crate::backup::Backup) |
//! | `POST /restore` | [`RestoreRequest`] (up to 64 MB) | [`RestoreSummary`] |
//! | `GET /backups/automatic` | | `Vec<`[`AutoBackup`](crate::auto_backup::AutoBackup)`>`, newest first (at most 14) |
//! | `GET /backups/automatic/{id}` | | [`Backup`](crate::backup::Backup) (404 for a missing or another user's) |
//! | `GET /undo` | | `Vec<`[`UndoPoint`](crate::undo::UndoPoint)`>`, newest first |
//! | `POST /undo/{id}` | | [`UndoSummary`](crate::undo::UndoSummary) |
//!
//! `GET /version` is the cheap call apps poll every 30 seconds
//! ([`sync`](crate::sync)): one row read, no snapshot and no repeat top-up.
//! `data` moves with every change to the user's data (not settings and not
//! the top-up); `settings` moves with every `PUT /settings` and every
//! `POST /restore`. `GET /snapshot` carries the `data_version` read before
//! loading, and `GET /settings` the `settings_version` read with the
//! settings, so a change racing a load makes the next poll reload again
//! rather than be missed. Both default to 0 when absent (older servers).
//!
//! `GET /snapshot` first tops up every repeat's transactions to 12 months
//! after the server's today ([`horizon`](crate::schedule::horizon)).
//! `POST /repeats` saves the repeat and its transactions from its start
//! through the horizon (or its end). `PUT /repeats/{id}` replaces its
//! transactions after today that weren't edited on their own; past ones stay.
//! `DELETE /repeats/{id}` deletes those same upcoming transactions and the
//! repeat; past and edited ones stay as ordinary transactions. Another
//! user's repeat id answers 404.
//!
//! `POST /accounts/{id}/reconcile` marks the listed transactions cleared on
//! that account's side, then checks the account's cleared balance as of the
//! statement date equals the statement balance and saves the
//! reconciliation, all in one database transaction. Another user's account
//! answers 404; a transaction that isn't the user's or isn't on the account,
//! or a balance that doesn't match, answers 422 and changes nothing.
//!
//! `POST /data/reset` and `POST /restore` ask for the user's password
//! again, checked like `PUT /password`: while too many wrong passwords lock
//! the user or address they answer 429 before checking it, and a wrong one
//! answers 401 [`BAD_LOGIN`](crate::messages::BAD_LOGIN) (the session stays
//! signed in; apps show [`WRONG_PASSWORD`](crate::messages::WRONG_PASSWORD)).
//! `POST /restore` validates the backup (422 with the message), then in one
//! database transaction deletes everything `POST /data/reset` deletes,
//! replaces the settings and loads the backup: on any failure nothing
//! changes.
//!
//! Automatic backups ([`auto_backup`](crate::auto_backup)): the server
//! takes one per user each UTC day and keeps the newest 14. Downloading one
//! is `GET /backups/automatic/{id}`; restoring one sends that backup to
//! `POST /restore` like a file, so it asks for the password the same way.
//! Restore and `POST /data/reset` keep them.
//!
//! Undo ([`undo`](crate::undo)): the bulk changes (`POST /accounts/{id}/merge`,
//! `POST /accounts/rename`, `PUT /transactions/bulk` and
//! `PUT /transactions/{id}/matching` when they list any transactions,
//! `DELETE /categories/{id}`, `PUT` and `DELETE /repeats/{id}`, and a
//! non-empty `POST /transactions/import`, whose [`ImportBatch`](crate::import::ImportBatch)
//! may carry a `file_name` for the label) each save a restore point in the
//! same database transaction as the change; a failed change saves none.
//! `POST /undo/{id}` puts the data back as it was before that change, in
//! one database transaction, undoing every change made since too but
//! keeping the settings; it deletes that point and every newer one (another
//! user's point answers 404). It needs no password: the app asks for a
//! confirmation ([`confirm_undo`](crate::messages::confirm_undo)). The
//! newest 10 points are kept; `POST /restore` and `POST /data/reset` delete
//! them all.
//!
//! `PUT /categories/{id}/budget` sets or removes one entry of the
//! category's monthly budget ([`budgets`](crate::budgets)): an `amount`
//! (zero or more; 0 = no budget from that month on) saves the entry for
//! `from_month` (any day of it counts as the month), replacing one for the
//! same month; `amount: null` deletes the entry for exactly that month (404
//! when there is none). Another user's category answers 404; "Start", or
//! a negative amount, answers 422. It is not an undoable bulk change.
//!
//! Category groups ([`groups`](crate::groups)): `PUT /categories/{id}/group`
//! moves a category (the built-ins too) into the group named `group`
//! (matched ignoring case; a new name creates the group) or, with `null`,
//! out of its group. `PUT /category-groups/{id}` renames a group (blank 422,
//! a name taken ignoring case 409), `DELETE /category-groups/{id}` deletes it
//! (its categories stay, ungrouped; its budget goes), and
//! `PUT /category-groups/{id}/budget` works like a category's budget.
//! Another user's group answers 404. None of them takes a restore point.
//!
//! `PUT /accounts/{id}/low-balance` sets (`limit`: any amount) or removes
//! (`limit: null`; fine when there is none) the account's low-balance limit
//! ([`lookahead`](crate::lookahead)). Another user's account answers 404.
//! It is not an undoable bulk change.
//!
//! `PUT /transactions/{id}/matching` with scope `this_and_later` copies only
//! to listed transactions dated on or after the edited one's date as saved,
//! amount included; with `all` (or no scope) it never copies the amount.
//!
//! Two-factor sign-in ([`two_factor`](crate::two_factor)): when the user has
//! it on, `POST /session` with the right password answers 200
//! `{ "two_factor": { "challenge": "…" } }` unless it carries a valid,
//! unexpired remembered device token of that user (body `device`, or the
//! [`DEVICE_COOKIE`]). `POST /session/two-factor` then takes a 6-digit code
//! (each time step works once) or a recovery code (each works once). A wrong
//! code answers 401 [`WRONG_CODE`](crate::messages::WRONG_CODE) and counts
//! against the sign-in limits like a wrong password; an unknown, expired
//! (5 minutes) or used-up (5 wrong codes) challenge answers 401
//! [`SIGN_IN_AGAIN`](crate::messages::SIGN_IN_AGAIN): go back to the password
//! step. Without `TXN_SECRET_KEY` the server answers 503
//! [`MISSING_SECRET_KEY`](crate::messages::MISSING_SECRET_KEY) where it needs
//! the key (a code step, setting up). The settings routes that change
//! protection (`setup`, `disable`, `recovery-codes`) ask for the password
//! like `POST /data/reset`. `PUT /password` forgets every remembered device.
//!
//! Every route except `POST /session` and `POST /session/two-factor` needs a session: the token from
//! [`SessionResponse`] sent as `Authorization: Bearer <token>` (terminal and
//! desktop) or the [`SESSION_COOKIE`] (web). A missing, unknown or expired
//! session answers 401 with [`NOT_SIGNED_IN`](crate::messages::NOT_SIGNED_IN)
//! and the app goes back to the sign-in page. A wrong username or password
//! (signing in, the current password in `PUT /password`, or the password in
//! `POST /data/reset` and `POST /restore`) answers 401 with
//! [`BAD_LOGIN`](crate::messages::BAD_LOGIN). Every user sees only their own
//! data.
//!
//! Errors use [`ErrorResponse`].

pub mod request;

use std::fmt;

use serde::{Deserialize, Serialize};

use chrono::{DateTime, NaiveDate, Utc};

use crate::backup::{Backup, BackupCounts};
use crate::model::{
    AccountId, Budget, CategoryGroup, DeviceId, GroupBudget, LowBalanceLimit, Reconciliation,
    Repeat, TransactionId,
};
use crate::money::Money;
use crate::settings::UserSettings;

/// Name of the `HttpOnly` cookie that carries the web session token.
pub const SESSION_COOKIE: &str = "txn_session";

/// Name of the `HttpOnly` cookie that carries the web app's remembered
/// device token ([`two_factor`](crate::two_factor)).
pub const DEVICE_COOKIE: &str = "txn_device";

/// A started session: the answer to `POST /session` (no two-factor sign-in,
/// or a remembered device) and to `POST /session/two-factor`.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionResponse {
    /// Session token for `Authorization: Bearer <token>`.
    pub token: String,
    /// The signed-in user's name as stored.
    pub username: String,
    /// The new remembered device token, after `POST /session/two-factor`
    /// with `remember` (terminal and desktop keep it; the web gets the
    /// [`DEVICE_COOKIE`] too).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// Recovery codes left, when this sign-in used one (show
    /// [`recovery_codes_left`](crate::messages::recovery_codes_left)).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_codes_left: Option<u32>,
}

impl fmt::Debug for SessionResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionResponse")
            .field("token", &"***")
            .field("username", &self.username)
            .field("device", &self.device.as_ref().map(|_| "***"))
            .field("recovery_codes_left", &self.recovery_codes_left)
            .finish()
    }
}

/// Body of `POST /session`: [`Credentials`](crate::signin::Credentials) plus
/// the remembered device token, if any (terminal and desktop; the web sends
/// the [`DEVICE_COOKIE`] instead). `Debug` hides the password and token.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignInRequest {
    /// Username, trimmed.
    pub username: String,
    /// Password, exactly as typed.
    pub password: String,
    /// The device token from an earlier "Remember this device".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

impl fmt::Debug for SignInRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignInRequest")
            .field("username", &self.username)
            .field("password", &"***")
            .field("device", &self.device.as_ref().map(|_| "***"))
            .finish()
    }
}

/// Answer to `POST /session` (200): a session, or a request for a code.
/// Untagged: `{ "token", "username" }` or `{ "two_factor": { "challenge" } }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SignInResponse {
    /// The user has two-factor sign-in and this device isn't remembered:
    /// ask for a code and send it with the challenge to
    /// `POST /session/two-factor`.
    TwoFactor {
        /// The challenge to answer.
        two_factor: TwoFactorChallenge,
    },
    /// Signed in.
    Session(SessionResponse),
}

/// A pending two-factor sign-in: valid for
/// [`CHALLENGE_MINUTES`](crate::two_factor::CHALLENGE_MINUTES) minutes and
/// [`CHALLENGE_TRIES`](crate::two_factor::CHALLENGE_TRIES) codes. `Debug`
/// hides it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TwoFactorChallenge {
    /// Random token naming the challenge (only its SHA-256 is stored).
    pub challenge: String,
}

impl fmt::Debug for TwoFactorChallenge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TwoFactorChallenge(***)")
    }
}

/// Body of `POST /session/two-factor`. `Debug` hides the challenge and code.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TwoFactorVerify {
    /// From [`SignInResponse::TwoFactor`].
    pub challenge: String,
    /// 6 digits or a recovery code (spaces and dashes ignored, any case).
    pub code: String,
    /// "Remember this device for 30 days".
    #[serde(default)]
    pub remember: bool,
}

impl fmt::Debug for TwoFactorVerify {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TwoFactorVerify")
            .field("challenge", &"***")
            .field("code", &"***")
            .field("remember", &self.remember)
            .finish()
    }
}

/// Body of the two-factor settings routes that ask for the password again
/// (`POST /two-factor/setup`, `/disable`, `/recovery-codes`). `Debug` hides
/// it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasswordRequest {
    /// The password the user signs in with.
    pub password: String,
}

impl fmt::Debug for PasswordRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasswordRequest")
            .field("password", &"***")
            .finish()
    }
}

/// Body of `POST /two-factor/enable`. `Debug` hides the code.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeRequest {
    /// The 6 digits the authenticator app shows for the new key.
    pub code: String,
}

impl fmt::Debug for CodeRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CodeRequest(***)")
    }
}

/// Answer to `POST /two-factor/setup`: the new (pending) key. `Debug` hides
/// both fields.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TwoFactorSetup {
    /// The key in base32 (show it with
    /// [`format_secret`](crate::two_factor::format_secret)).
    pub secret: String,
    /// `otpauth://totp/Transactions:<username>?secret=…&issuer=Transactions`,
    /// drawn as a QR code ([`QrMatrix`](crate::two_factor::QrMatrix)).
    pub uri: String,
}

impl fmt::Debug for TwoFactorSetup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TwoFactorSetup(***)")
    }
}

/// Answer to `POST /two-factor/enable` and `POST /two-factor/recovery-codes`:
/// the codes, shown once (formatted `abcd-efgh-jk`). `Debug` shows only how
/// many.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryCodes {
    /// [`RECOVERY_CODE_COUNT`](crate::two_factor::RECOVERY_CODE_COUNT) codes.
    pub recovery_codes: Vec<String>,
}

impl fmt::Debug for RecoveryCodes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RecoveryCodes({} codes)", self.recovery_codes.len())
    }
}

/// Answer to `GET /two-factor`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TwoFactorStatus {
    /// Whether sign-in asks for a code.
    pub enabled: bool,
    /// Unused recovery codes.
    pub recovery_codes_left: u32,
    /// Unexpired remembered devices, newest first.
    pub devices: Vec<RememberedDevice>,
}

/// One remembered device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "db", derive(sqlx::FromRow))]
pub struct RememberedDevice {
    /// Id for `DELETE /two-factor/devices/{id}`.
    pub id: DeviceId,
    /// From its `User-Agent`, e.g. `"Firefox on Windows"`
    /// ([`device_label`](crate::two_factor::device_label)).
    pub label: String,
    /// When "Remember this device" was ticked.
    pub created_at: DateTime<Utc>,
    /// When it last skipped the code.
    pub last_used_at: DateTime<Utc>,
    /// When it stops being remembered (30 days after `created_at`).
    pub expires_at: DateTime<Utc>,
    /// Whether the session asking signed in on (or remembered) this device.
    pub current: bool,
}

/// One signed-in device (a live session) in `GET /sessions`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "db", derive(sqlx::FromRow))]
pub struct SignedInDevice {
    /// From the sign-in's `User-Agent`, e.g. `"Firefox on Windows"`
    /// ([`device_label`](crate::two_factor::device_label)); `"Unknown device"`
    /// for sessions from before labels were kept.
    pub label: String,
    /// When it signed in.
    pub created_at: DateTime<Utc>,
    /// When it last used the API (to the minute).
    pub last_used_at: DateTime<Utc>,
    /// Whether this is the session asking.
    pub current: bool,
}

/// Answer to `DELETE /sessions` (sign out the other devices).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionsEnded {
    /// How many other sessions were signed out.
    pub ended: u64,
}

/// Body of `PUT /password`: the current password and the new one. `Debug`
/// hides both.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasswordChange {
    /// The password the user signs in with now.
    pub current: String,
    /// The new password.
    pub new: String,
}

impl fmt::Debug for PasswordChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasswordChange")
            .field("current", &"***")
            .field("new", &"***")
            .finish()
    }
}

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

/// Response to creating or editing a repeat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepeatSaved {
    /// The repeat as saved.
    pub repeat: Repeat,
    /// Transactions generated for it now.
    pub created: usize,
}

/// Response to making a repeat suggestion a repeat
/// (`POST /repeats/suggestions`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuggestionAccepted {
    /// The repeat as saved.
    pub repeat: Repeat,
    /// Past transactions attached to it.
    pub attached: usize,
    /// Transactions generated for it now, after the latest attached one.
    pub created: usize,
}

/// Response to deleting a repeat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepeatDeleted {
    /// Upcoming transactions deleted with it.
    pub removed: usize,
}

/// Body of `POST /accounts/{id}/reconcile`: the transactions to mark
/// cleared on the account and the statement they should match.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconcileRequest {
    /// Closing date of the statement.
    pub statement_date: NaiveDate,
    /// Closing balance, signed as the app shows balances.
    pub balance: Money,
    /// Transactions to mark cleared on the account's side.
    pub transactions: Vec<TransactionId>,
}

/// Response to reconciling an account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconcileResponse {
    /// The saved reconciliation.
    pub reconciliation: Reconciliation,
    /// Transactions marked cleared.
    pub cleared: usize,
}

/// Body of `PUT /categories/{id}/budget`: one change to the category's
/// monthly budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetChange {
    /// The month the entry starts (any day of it; saved as the 1st).
    pub from_month: NaiveDate,
    /// The monthly amount from that month on (0 = no budget from then on),
    /// or `None` to delete the entry for exactly that month.
    #[serde(default)]
    pub amount: Option<Money>,
}

/// Body of `PUT /categories/{id}/group`: the group a category moves into.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryGroupChange {
    /// The group's name (an existing one matched ignoring case, or a new
    /// group), or `None` for no group.
    #[serde(default)]
    pub group: Option<String>,
}

/// Response to `PUT /categories/{id}/group`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryGrouped {
    /// The group the category is in now (with its members), or `None`.
    pub group: Option<CategoryGroup>,
}

/// Response to `PUT /category-groups/{id}/budget`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupBudgetSaved {
    /// The entry as saved, or `None` when the change removed one.
    pub budget: Option<GroupBudget>,
}

/// Response to `PUT /categories/{id}/budget`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetSaved {
    /// The entry as saved, or `None` when the change removed one.
    pub budget: Option<Budget>,
}

/// Body of `PUT /accounts/{id}/low-balance`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LowBalanceChange {
    /// Warn below this amount, or `None` for no warning.
    #[serde(default)]
    pub limit: Option<Money>,
}

/// Response to `PUT /accounts/{id}/low-balance`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LowBalanceSaved {
    /// The limit as saved, or `None` when the change removed it.
    pub limit: Option<LowBalanceLimit>,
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
    /// Accounts removed.
    pub accounts: u64,
    /// User categories removed.
    pub categories: u64,
}

/// Body of `POST /data/reset`: the user's password, asked again because
/// deleting everything can't be undone. `Debug` hides it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResetRequest {
    /// The password the user signs in with.
    pub password: String,
}

impl fmt::Debug for ResetRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResetRequest")
            .field("password", &"***")
            .finish()
    }
}

/// Body of `POST /restore`: the user's password and the backup that
/// replaces all their data. `Debug` hides the password and shows only the
/// backup's counts.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreRequest {
    /// The password the user signs in with.
    pub password: String,
    /// What to restore.
    pub backup: Backup,
}

impl fmt::Debug for RestoreRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RestoreRequest")
            .field("password", &"***")
            .field("backup", &self.backup.counts())
            .finish()
    }
}

/// Response to restoring a backup.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreSummary {
    /// What was deleted first.
    pub deleted: DataReset,
    /// What the backup held and is now saved
    /// ([`Backup::counts`](crate::backup::Backup::counts)).
    pub restored: BackupCounts,
}

/// Response to `GET /version`: the user's change counters. Apps poll it
/// (see [`sync`](crate::sync)) and reload only what changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Versions {
    /// Moves with every change to the user's data (not settings, and not
    /// the server topping up repeats); [`Snapshot::data_version`](crate::Snapshot::data_version)
    /// is the one a snapshot reflects.
    pub data: u64,
    /// Moves with every save of the user's settings (and a restore);
    /// [`SettingsResponse::settings_version`] is the one a settings load
    /// reflects.
    pub settings: u64,
}

/// Response to `GET /settings`: the settings, plus the version they
/// reflect. In JSON the settings' fields sit at the top level next to
/// `settings_version`, so a client that reads plain
/// [`UserSettings`] ignores the version, and a response without one (an
/// older server) reads as version 0.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsResponse {
    /// The user's settings.
    #[serde(flatten)]
    pub settings: UserSettings,
    /// The [`Versions::settings`] these settings were read at.
    #[serde(default)]
    pub settings_version: u64,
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
    fn debug_hides_passwords_and_tokens() {
        let text = format!(
            "{:?} {:?}",
            PasswordChange {
                current: "hunter2".into(),
                new: "swordfish".into()
            },
            SessionResponse {
                token: "abc123".into(),
                username: "alice".into(),
                device: Some("dev456".into()),
                recovery_codes_left: None,
            }
        );
        assert!(
            !["hunter2", "swordfish", "abc123", "dev456"]
                .iter()
                .any(|secret| text.contains(secret)),
            "{text}"
        );
    }

    #[test]
    fn debug_hides_reset_and_restore_passwords() {
        let backup = Backup::new(
            chrono::DateTime::UNIX_EPOCH,
            crate::settings::UserSettings::default(),
        );
        let text = format!(
            "{:?} {:?}",
            ResetRequest {
                password: "hunter2".into()
            },
            RestoreRequest {
                password: "swordfish".into(),
                backup
            }
        );
        assert!(
            !["hunter2", "swordfish"]
                .iter()
                .any(|secret| text.contains(secret)),
            "{text}"
        );
    }

    mod settings_response {
        use serde_json::json;

        use super::*;
        use crate::settings::Theme;

        fn dark() -> UserSettings {
            UserSettings {
                theme: Theme::Dark,
                ..UserSettings::default()
            }
        }

        #[test]
        fn puts_the_version_next_to_the_settings() {
            let json = serde_json::to_value(SettingsResponse {
                settings: dark(),
                settings_version: 7,
            })
            .unwrap();
            assert_eq!(
                (json["theme"].clone(), json["settings_version"].clone()),
                (json!("dark"), json!(7))
            );
        }

        #[test]
        fn round_trips() {
            let response = SettingsResponse {
                settings: dark(),
                settings_version: 7,
            };
            let json = serde_json::to_string(&response).unwrap();
            assert_eq!(
                serde_json::from_str::<SettingsResponse>(&json).unwrap(),
                response
            );
        }

        #[test]
        fn reads_as_plain_settings() {
            let json = serde_json::to_string(&SettingsResponse {
                settings: dark(),
                settings_version: 7,
            })
            .unwrap();
            assert_eq!(serde_json::from_str::<UserSettings>(&json).unwrap(), dark());
        }

        #[test]
        fn missing_version_reads_as_zero() {
            let response: SettingsResponse =
                serde_json::from_value(json!({ "theme": "dark" })).unwrap();
            assert_eq!(
                response,
                SettingsResponse {
                    settings: dark(),
                    settings_version: 0,
                }
            );
        }

        #[test]
        fn unreadable_fields_still_fall_back() {
            let response: SettingsResponse = serde_json::from_value(
                json!({ "theme": "sepia", "pie_slices": 99, "settings_version": 3 }),
            )
            .unwrap();
            assert_eq!(
                (response.settings.theme, response.settings.pie_slices),
                (Theme::System, 8)
            );
        }
    }

    mod sign_in_response {
        use serde_json::json;

        use super::*;

        fn session() -> SessionResponse {
            SessionResponse {
                token: "tok".into(),
                username: "alice".into(),
                ..SessionResponse::default()
            }
        }

        #[test]
        fn a_session_reads_as_session() {
            let response: SignInResponse =
                serde_json::from_value(json!({ "token": "tok", "username": "alice" })).unwrap();
            assert_eq!(response, SignInResponse::Session(session()));
        }

        #[test]
        fn a_challenge_reads_as_two_factor() {
            let response: SignInResponse =
                serde_json::from_value(json!({ "two_factor": { "challenge": "ch" } })).unwrap();
            assert_eq!(
                response,
                SignInResponse::TwoFactor {
                    two_factor: TwoFactorChallenge {
                        challenge: "ch".into()
                    }
                }
            );
        }

        #[test]
        fn a_challenge_is_written_under_two_factor() {
            let json = serde_json::to_value(SignInResponse::TwoFactor {
                two_factor: TwoFactorChallenge {
                    challenge: "ch".into(),
                },
            })
            .unwrap();
            assert_eq!(json, json!({ "two_factor": { "challenge": "ch" } }));
        }

        #[test]
        fn a_plain_session_omits_device_and_codes_left() {
            let json = serde_json::to_value(SignInResponse::Session(session())).unwrap();
            assert_eq!(json, json!({ "token": "tok", "username": "alice" }));
        }
    }

    #[test]
    fn debug_hides_two_factor_secrets() {
        let text = format!(
            "{:?} {:?} {:?} {:?} {:?} {:?} {:?}",
            SignInRequest {
                username: "alice".into(),
                password: "hunter2".into(),
                device: Some("dev1".into()),
            },
            TwoFactorChallenge {
                challenge: "chal1".into()
            },
            TwoFactorVerify {
                challenge: "chal2".into(),
                code: "123456".into(),
                remember: true
            },
            PasswordRequest {
                password: "swordfish".into()
            },
            CodeRequest {
                code: "654321".into()
            },
            TwoFactorSetup {
                secret: "SECRETKEY".into(),
                uri: "otpauth://x".into()
            },
            RecoveryCodes {
                recovery_codes: vec!["abcd-efgh-jk".into()]
            }
        );
        assert!(
            ![
                "hunter2",
                "dev1",
                "chal1",
                "chal2",
                "123456",
                "swordfish",
                "654321",
                "SECRETKEY",
                "otpauth",
                "abcd-efgh-jk"
            ]
            .iter()
            .any(|secret| text.contains(secret)),
            "{text}"
        );
    }

    #[test]
    fn versions_read_from_json() {
        let versions: Versions = serde_json::from_str(r#"{"data":4,"settings":2}"#).unwrap();
        assert_eq!(
            versions,
            Versions {
                data: 4,
                settings: 2
            }
        );
    }

    #[test]
    fn account_update_reads_empty_object() {
        let update: AccountUpdate = serde_json::from_str("{}").unwrap();
        assert_eq!(update, AccountUpdate::default());
    }
}
