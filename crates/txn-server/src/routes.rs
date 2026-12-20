//! Handlers for the `/api` routes.

use std::time::Instant;

use axum::Json;
use axum::extract::State;
use axum::http::{Extensions, HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use txn_core::accounts::{AccountMerge, AccountsRenamed, RenameAccounts, TrackAll};
use txn_core::api::{
    AccountUpdate, BudgetChange, BudgetSaved, CategoryGroupChange, CategoryGrouped, CodeRequest,
    DataReset, DeleteCategoryResponse, GroupBudgetSaved, ImportResponse, LowBalanceChange,
    LowBalanceSaved, MergeRequest, NameRequest, PasswordChange, PasswordRequest, RecoveryCodes,
    RepeatDeleted, RepeatSaved, ResetRequest, RestoreRequest, RestoreSummary, SessionResponse,
    SessionsEnded, SettingsResponse, SignInRequest, SignInResponse, SignedInDevice,
    SuggestionAccepted, TrackedResponse, TwoFactorSetup, TwoFactorStatus, TwoFactorVerify,
    Versions,
};
use txn_core::auto_backup::{AutoBackup, AutoBackupId};
use txn_core::backup::Backup;
use txn_core::bulk::{BulkEdit, BulkEdited, UpdateWithMatching, UpdatedWithMatching};
use txn_core::import::ImportBatch;
use txn_core::import_profiles::{ImportProfile, ImportProfileDraft, ProfileSaved};
use txn_core::suggest::{AcceptSuggestion, SuggestionKey};
use txn_core::two_factor::{TwoFactorError, device_label};
use txn_core::undo::{UndoId, UndoPoint, UndoSummary};
use txn_core::{
    Account, AccountId, Category, CategoryGroup, CategoryGroupId, CategoryId, DeviceId,
    ImportProfileId, RepeatDraft, RepeatId, Snapshot, StoreError, Transaction, TransactionDraft,
    TransactionId, User, UserSettings,
};

use crate::error::{ApiError, ApiJson, ApiPath};
use crate::session::{self, AppState, Session};
use crate::throttle::{self, Key};

type ApiResult<T> = Result<T, ApiError>;
type Created<T> = (StatusCode, Json<T>);

// ---- session --------------------------------------------------------------

/// Signs in: checks the username and password. Without two-factor sign-in,
/// or with a valid remembered device token of that user (body `device` or
/// the device cookie), starts a session and returns its token (also set as
/// the session cookie). Otherwise answers a two-factor challenge for
/// [`verify_two_factor`]; the sign-in limits' counts are only cleared once
/// the code is right. Expired sessions, challenges and devices are purged on
/// the way.
pub async fn sign_in(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    ApiJson(request): ApiJson<SignInRequest>,
) -> ApiResult<Response> {
    let store = state.store();
    store.delete_expired_sessions().await?;
    let keys = limit_keys(&state, &headers, &extensions, &request.username);
    refuse_if_locked(&state, &keys)?;
    let user = match store
        .authenticate(&request.username, &request.password)
        .await
    {
        Ok(user) => user,
        Err(error) => {
            tracing::warn!(username = %request.username, "sign-in refused");
            if matches!(error, StoreError::BadLogin) {
                record_failure(&state, &keys);
            }
            return Err(error.into());
        }
    };
    let mut device = None;
    if store.two_factor_enabled(user.id).await? {
        let token = request
            .device
            .as_deref()
            .or_else(|| session::device_cookie(&headers));
        if let Some(token) = token {
            device = store.device_sign_in(user.id, token).await?;
        }
        if device.is_none() {
            let two_factor = store.create_challenge(user.id, state.secret_key()).await?;
            tracing::info!(username = %user.username, "asked for a two-factor code");
            return Ok(Json(SignInResponse::TwoFactor { two_factor }).into_response());
        }
    }
    state.limits().succeeded(&keys);
    start_session(&state, &headers, &user, device, SessionResponse::default()).await
}

/// Answers a two-factor challenge: checks the code (limited like a
/// password: 429 while the user or address is locked, a wrong code counts),
/// then starts the session, remembering this device when asked.
pub async fn verify_two_factor(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    ApiJson(request): ApiJson<TwoFactorVerify>,
) -> ApiResult<Response> {
    let store = state.store();
    let user = store
        .challenge_user(&request.challenge)
        .await?
        .ok_or(StoreError::TwoFactor(TwoFactorError::SignInAgain))?;
    let keys = limit_keys(&state, &headers, &extensions, &user.username);
    refuse_if_locked(&state, &keys)?;
    let verified = match store
        .verify_challenge(
            &request.challenge,
            &request.code,
            state.secret_key(),
            chrono::Utc::now(),
        )
        .await
    {
        Ok(verified) => verified,
        Err(error) => {
            if matches!(error, StoreError::TwoFactor(TwoFactorError::WrongCode)) {
                tracing::warn!(username = %user.username, "wrong two-factor code");
                record_failure(&state, &keys);
            }
            return Err(error.into());
        }
    };
    state.limits().succeeded(&keys);
    let user = verified.user;
    let mut extra = SessionResponse {
        recovery_codes_left: verified.recovery_codes_left,
        ..SessionResponse::default()
    };
    let mut device = None;
    if request.remember {
        let label = device_label(user_agent(&headers));
        let (id, token) = store.remember_device(user.id, &label).await?;
        device = Some(id);
        extra.device = Some(token.as_str().to_owned());
    }
    start_session(&state, &headers, &user, device, extra).await
}

/// Starts a session for `user` (on `device`, if any), sets the session
/// cookie (and the device cookie for a new device in `extra.device`), ends
/// the session the request carried and answers `extra` with the token and
/// username filled in.
async fn start_session(
    state: &AppState,
    headers: &HeaderMap,
    user: &User,
    device: Option<DeviceId>,
    extra: SessionResponse,
) -> ApiResult<Response> {
    let store = state.store();
    let label = device_label(user_agent(headers));
    let token = store
        .create_session_with(user.id, device, Some(&label))
        .await?
        .into_string();
    let cookie = session::set_cookie(&token, state.secure_cookies()).map_err(internal)?;
    let device_cookie = extra
        .device
        .as_deref()
        .map(|device| session::set_device_cookie(device, state.secure_cookies()))
        .transpose()
        .map_err(internal)?;
    if let Some(old) = session::session_token(headers) {
        store.delete_session(old).await?;
    }
    tracing::info!(username = %user.username, remembered_device = device.is_some(), "signed in");
    let body = SessionResponse {
        token,
        username: user.username.clone(),
        ..extra
    };
    let mut response = Json(body).into_response();
    response.headers_mut().append(header::SET_COOKIE, cookie);
    if let Some(device_cookie) = device_cookie {
        response
            .headers_mut()
            .append(header::SET_COOKIE, device_cookie);
    }
    Ok(response)
}

/// The request's `User-Agent`, if it is readable text.
fn user_agent(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
}

/// The user's signed-in devices (live sessions), this one first.
pub async fn signed_in_devices(
    Session { store, token, .. }: Session,
) -> ApiResult<Json<Vec<SignedInDevice>>> {
    Ok(Json(store.signed_in_devices(&token).await?))
}

/// Signs out every other session of the user ("Sign out other devices").
pub async fn sign_out_other_devices(
    State(state): State<AppState>,
    Session { user, token, .. }: Session,
) -> ApiResult<Json<SessionsEnded>> {
    let ended = state.store().delete_other_sessions(user.id, &token).await?;
    tracing::info!(username = %user.username, ended, "signed out other devices");
    Ok(Json(SessionsEnded { ended }))
}

/// Signs out: deletes the request's session (if any) and clears the cookie.
/// Also succeeds when there is no session.
pub async fn sign_out(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Response> {
    if let Some(token) = session::session_token(&headers) {
        state.store().delete_session(token).await?;
    }
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, session::clear_cookie())],
    )
        .into_response())
}

/// What a wrong password is counted against: the username and, when known,
/// the client address.
fn limit_keys(
    state: &AppState,
    headers: &HeaderMap,
    extensions: &Extensions,
    username: &str,
) -> Vec<Key> {
    let mut keys = vec![Key::username(username)];
    keys.extend(throttle::client_ip(headers, extensions, state.trust_proxy()).map(Key::Ip));
    keys
}

/// Answers 429 while any of `keys` is locked.
fn refuse_if_locked(state: &AppState, keys: &[Key]) -> ApiResult<()> {
    let checked = state.limits().check(keys, Instant::now());
    checked.map_err(|wait| ApiError::TooManySignIns {
        retry_after_secs: throttle::retry_after_secs(wait),
    })
}

/// Counts a wrong password and logs any key it locks.
fn record_failure(state: &AppState, keys: &[Key]) {
    let locked = state.limits().failed(keys, Instant::now());
    for lock in locked {
        match lock.key {
            Key::Username(username) => {
                tracing::warn!(%username, seconds = lock.duration.as_secs(), "username locked");
            }
            Key::Ip(ip) => {
                tracing::warn!(%ip, seconds = lock.duration.as_secs(), "address locked");
            }
        }
    }
}

fn internal(error: impl std::fmt::Display) -> ApiError {
    ApiError::Request {
        status: StatusCode::INTERNAL_SERVER_ERROR,
        message: error.to_string(),
    }
}

// ---- settings and password ------------------------------------------------

/// The user's settings with the settings version they reflect.
pub async fn settings(Session { store, .. }: Session) -> ApiResult<Json<SettingsResponse>> {
    Ok(Json(store.settings_with_version().await?))
}

pub async fn save_settings(
    Session { store, .. }: Session,
    ApiJson(settings): ApiJson<UserSettings>,
) -> ApiResult<StatusCode> {
    store.save_settings(&settings).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Changes the signed-in user's password, ends their other sessions and
/// forgets their remembered devices; the one making the change stays signed
/// in.
pub async fn change_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    Session { user, token, .. }: Session,
    ApiJson(change): ApiJson<PasswordChange>,
) -> ApiResult<StatusCode> {
    let store = state.store();
    let keys = limit_keys(&state, &headers, &extensions, &user.username);
    refuse_if_locked(&state, &keys)?;
    match store
        .change_password(user.id, &change.current, &change.new)
        .await
    {
        Ok(()) => state.limits().succeeded(&keys),
        Err(error) => {
            if matches!(error, StoreError::BadLogin) {
                record_failure(&state, &keys);
            }
            return Err(error.into());
        }
    }
    store.delete_other_sessions(user.id, &token).await?;
    tracing::info!(username = %user.username, "password changed");
    Ok(StatusCode::NO_CONTENT)
}

// ---- version and snapshot -------------------------------------------------

/// The user's change counters, polled by every app: one row read, no
/// snapshot and no repeat top-up.
pub async fn versions(Session { store, .. }: Session) -> ApiResult<Json<Versions>> {
    Ok(Json(store.versions().await?))
}

/// The server's local date: what "today" means for repeats.
fn today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}

/// Tops up the user's repeats to 12 months after today, then loads
/// everything. A failure while topping up is logged and the snapshot still
/// loads.
pub async fn snapshot(Session { store, user, .. }: Session) -> ApiResult<Json<Snapshot>> {
    if let Err(error) = store.extend_repeats(today()).await {
        tracing::error!(username = %user.username, %error, "could not top up repeats");
    }
    Ok(Json(store.snapshot().await?))
}

// ---- reset, backup and restore --------------------------------------------

/// Checks the signed-in user's password again before something that can't
/// be undone, limited like `PUT /password`: 429 while locked (before
/// checking), a wrong password is 401 `BAD_LOGIN` and counts as a failure,
/// the right one clears the counts.
async fn check_password(
    state: &AppState,
    headers: &HeaderMap,
    extensions: &Extensions,
    user: &User,
    password: &str,
) -> ApiResult<()> {
    let keys = limit_keys(state, headers, extensions, &user.username);
    refuse_if_locked(state, &keys)?;
    match state.store().authenticate(&user.username, password).await {
        Ok(_) => {
            state.limits().succeeded(&keys);
            Ok(())
        }
        Err(error) => {
            if matches!(error, StoreError::BadLogin) {
                tracing::warn!(username = %user.username, "wrong password for a destructive action");
                record_failure(state, &keys);
            }
            Err(error.into())
        }
    }
}

/// Deletes all the user's data after checking their password.
pub async fn reset_all(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    Session { user, store, .. }: Session,
    ApiJson(request): ApiJson<ResetRequest>,
) -> ApiResult<Json<DataReset>> {
    check_password(&state, &headers, &extensions, &user, &request.password).await?;
    let reset = store.reset_all().await?;
    tracing::info!(username = %user.username, "deleted all data");
    Ok(Json(reset))
}

pub async fn backup(Session { store, .. }: Session) -> ApiResult<Json<Backup>> {
    Ok(Json(store.backup().await?))
}

/// Replaces all the user's data with a backup after checking their
/// password.
pub async fn restore(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    Session { user, store, .. }: Session,
    ApiJson(request): ApiJson<RestoreRequest>,
) -> ApiResult<Json<RestoreSummary>> {
    check_password(&state, &headers, &extensions, &user, &request.password).await?;
    let summary = store.restore(&request.backup).await?;
    tracing::info!(username = %user.username, "restored a backup");
    Ok(Json(summary))
}

/// The user's automatic backups, newest first.
pub async fn automatic_backups(Session { store, .. }: Session) -> ApiResult<Json<Vec<AutoBackup>>> {
    Ok(Json(store.automatic_backups().await?))
}

/// One of the user's automatic backups, to download or to send back to
/// [`restore`] (which asks for the password).
pub async fn automatic_backup(
    Session { store, .. }: Session,
    ApiPath(id): ApiPath<AutoBackupId>,
) -> ApiResult<Json<Backup>> {
    Ok(Json(store.automatic_backup(id).await?))
}

// ---- two-factor sign-in ---------------------------------------------------

/// Whether two-factor sign-in is on, recovery codes left and the remembered
/// devices (the one this session signed in on marked `current`).
pub async fn two_factor_status(
    State(state): State<AppState>,
    Session { store, token, .. }: Session,
) -> ApiResult<Json<TwoFactorStatus>> {
    let current = state.store().session_device(&token).await?;
    Ok(Json(store.two_factor_status(current).await?))
}

/// Makes a new pending key after checking the password again.
pub async fn start_two_factor_setup(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    Session { user, store, .. }: Session,
    ApiJson(request): ApiJson<PasswordRequest>,
) -> ApiResult<Json<TwoFactorSetup>> {
    check_password(&state, &headers, &extensions, &user, &request.password).await?;
    Ok(Json(
        store.start_two_factor_setup(state.secret_key()).await?,
    ))
}

/// Turns two-factor sign-in on once the code matches the pending key.
pub async fn enable_two_factor(
    State(state): State<AppState>,
    Session { user, store, .. }: Session,
    ApiJson(request): ApiJson<CodeRequest>,
) -> ApiResult<Json<RecoveryCodes>> {
    let codes = store
        .enable_two_factor(state.secret_key(), &request.code, chrono::Utc::now())
        .await?;
    tracing::info!(username = %user.username, "turned on two-factor sign-in");
    Ok(Json(codes))
}

/// Turns two-factor sign-in off after checking the password again; clears
/// this browser's device cookie.
pub async fn disable_two_factor(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    Session { user, store, .. }: Session,
    ApiJson(request): ApiJson<PasswordRequest>,
) -> ApiResult<Response> {
    check_password(&state, &headers, &extensions, &user, &request.password).await?;
    store.disable_two_factor().await?;
    tracing::info!(username = %user.username, "turned off two-factor sign-in");
    Ok(no_content_clearing_device())
}

/// Replaces the recovery codes after checking the password again.
pub async fn new_recovery_codes(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    Session { user, store, .. }: Session,
    ApiJson(request): ApiJson<PasswordRequest>,
) -> ApiResult<Json<RecoveryCodes>> {
    check_password(&state, &headers, &extensions, &user, &request.password).await?;
    Ok(Json(store.new_recovery_codes().await?))
}

/// Forgets one remembered device (404 for a missing or another user's).
pub async fn forget_device(
    Session { store, .. }: Session,
    ApiPath(id): ApiPath<DeviceId>,
) -> ApiResult<StatusCode> {
    store.forget_device(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Forgets every remembered device; clears this browser's device cookie.
pub async fn forget_all_devices(Session { store, .. }: Session) -> ApiResult<Response> {
    store.forget_all_devices().await?;
    Ok(no_content_clearing_device())
}

fn no_content_clearing_device() -> Response {
    (
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, session::clear_device_cookie())],
    )
        .into_response()
}

// ---- undo -----------------------------------------------------------------

/// The user's restore points, newest first.
pub async fn undo_points(Session { store, .. }: Session) -> ApiResult<Json<Vec<UndoPoint>>> {
    Ok(Json(store.undo_points().await?))
}

/// Puts the user's data back as it was before restore point `id`. No
/// password: it only brings back the user's own recent data, after the app's
/// confirmation.
pub async fn undo(
    Session { user, store, .. }: Session,
    ApiPath(id): ApiPath<UndoId>,
) -> ApiResult<Json<UndoSummary>> {
    let summary = store.undo(id).await?;
    tracing::info!(username = %user.username, kind = summary.point.kind.key(), "undid a change");
    Ok(Json(summary))
}

// ---- categories -----------------------------------------------------------

pub async fn list_categories(Session { store, .. }: Session) -> ApiResult<Json<Vec<Category>>> {
    Ok(Json(store.categories().await?))
}

pub async fn create_category(
    Session { store, .. }: Session,
    ApiJson(body): ApiJson<NameRequest>,
) -> ApiResult<Created<Category>> {
    let category = store.create_category(&body.name).await?;
    Ok((StatusCode::CREATED, Json(category)))
}

pub async fn rename_category(
    Session { store, .. }: Session,
    ApiPath(id): ApiPath<CategoryId>,
    ApiJson(body): ApiJson<NameRequest>,
) -> ApiResult<Json<Category>> {
    Ok(Json(store.rename_category(id, &body.name).await?))
}

pub async fn delete_category(
    Session { store, .. }: Session,
    ApiPath(id): ApiPath<CategoryId>,
) -> ApiResult<Json<DeleteCategoryResponse>> {
    let moved = store.delete_category(id).await?;
    Ok(Json(DeleteCategoryResponse { moved }))
}

/// Sets or removes one entry of the category's monthly budget; `budget` is
/// `None` after a removal.
pub async fn set_budget(
    Session { store, .. }: Session,
    ApiPath(id): ApiPath<CategoryId>,
    ApiJson(change): ApiJson<BudgetChange>,
) -> ApiResult<Json<BudgetSaved>> {
    let budget = store.set_budget(id, &change).await?;
    Ok(Json(BudgetSaved { budget }))
}

// ---- category groups ------------------------------------------------------

/// Moves a category into the named group (created when new) or, with
/// `group: null`, out of its group.
pub async fn set_category_group(
    Session { store, .. }: Session,
    ApiPath(id): ApiPath<CategoryId>,
    ApiJson(change): ApiJson<CategoryGroupChange>,
) -> ApiResult<Json<CategoryGrouped>> {
    let group = store.set_category_group(id, &change).await?;
    Ok(Json(CategoryGrouped { group }))
}

pub async fn rename_category_group(
    Session { store, .. }: Session,
    ApiPath(id): ApiPath<CategoryGroupId>,
    ApiJson(body): ApiJson<NameRequest>,
) -> ApiResult<Json<CategoryGroup>> {
    Ok(Json(store.rename_category_group(id, &body.name).await?))
}

/// Deletes a group (its categories stay, ungrouped), answering it as it was.
pub async fn delete_category_group(
    Session { store, .. }: Session,
    ApiPath(id): ApiPath<CategoryGroupId>,
) -> ApiResult<Json<CategoryGroup>> {
    Ok(Json(store.delete_category_group(id).await?))
}

/// Sets or removes one entry of the group's monthly budget.
pub async fn set_group_budget(
    Session { store, .. }: Session,
    ApiPath(id): ApiPath<CategoryGroupId>,
    ApiJson(change): ApiJson<BudgetChange>,
) -> ApiResult<Json<GroupBudgetSaved>> {
    let budget = store.set_group_budget(id, &change).await?;
    Ok(Json(GroupBudgetSaved { budget }))
}

// ---- import profiles ------------------------------------------------------

/// The user's import profiles, by name ignoring case.
pub async fn list_import_profiles(
    Session { store, .. }: Session,
) -> ApiResult<Json<Vec<ImportProfile>>> {
    Ok(Json(store.import_profiles().await?))
}

/// Saves an import profile, replacing one of the same name ignoring case.
pub async fn save_import_profile(
    Session { store, .. }: Session,
    ApiJson(draft): ApiJson<ImportProfileDraft>,
) -> ApiResult<Json<ProfileSaved>> {
    Ok(Json(store.save_import_profile(&draft).await?))
}

/// Deletes an import profile and answers it.
pub async fn delete_import_profile(
    Session { store, .. }: Session,
    ApiPath(id): ApiPath<ImportProfileId>,
) -> ApiResult<Json<ImportProfile>> {
    Ok(Json(store.delete_import_profile(id).await?))
}

// ---- accounts -------------------------------------------------------------

/// Sets or removes the account's low-balance limit; `limit` is `None` after
/// a removal.
pub async fn set_low_balance_limit(
    Session { store, .. }: Session,
    ApiPath(id): ApiPath<AccountId>,
    ApiJson(change): ApiJson<LowBalanceChange>,
) -> ApiResult<Json<LowBalanceSaved>> {
    let limit = store.set_low_balance_limit(id, &change).await?;
    Ok(Json(LowBalanceSaved { limit }))
}

pub async fn list_accounts(Session { store, .. }: Session) -> ApiResult<Json<Vec<Account>>> {
    Ok(Json(store.accounts().await?))
}

/// Applies the rename and/or tracked flag in one atomic update. An empty body
/// is a no-op that returns the account as is.
pub async fn update_account(
    Session { store, .. }: Session,
    ApiPath(id): ApiPath<AccountId>,
    ApiJson(update): ApiJson<AccountUpdate>,
) -> ApiResult<Json<Account>> {
    Ok(Json(store.update_account(id, &update).await?))
}

// ---- transactions ---------------------------------------------------------

pub async fn list_transactions(
    Session { store, .. }: Session,
) -> ApiResult<Json<Vec<Transaction>>> {
    Ok(Json(store.transactions().await?))
}

pub async fn create_transaction(
    Session { store, .. }: Session,
    ApiJson(draft): ApiJson<TransactionDraft>,
) -> ApiResult<Created<Transaction>> {
    let txn = store.create_transaction(&draft).await?;
    Ok((StatusCode::CREATED, Json(txn)))
}

pub async fn import_transactions(
    Session { store, .. }: Session,
    ApiJson(batch): ApiJson<ImportBatch>,
) -> ApiResult<Created<ImportResponse>> {
    let imported = store.import_transactions(&batch).await?;
    Ok((StatusCode::CREATED, Json(ImportResponse { imported })))
}

pub async fn update_transaction(
    Session { store, .. }: Session,
    ApiPath(id): ApiPath<TransactionId>,
    ApiJson(draft): ApiJson<TransactionDraft>,
) -> ApiResult<Json<Transaction>> {
    Ok(Json(store.update_transaction(id, &draft).await?))
}

pub async fn update_transaction_with_matching(
    Session { store, .. }: Session,
    ApiPath(id): ApiPath<TransactionId>,
    ApiJson(body): ApiJson<UpdateWithMatching>,
) -> ApiResult<Json<UpdatedWithMatching>> {
    let (transaction, matching) = store
        .update_transaction_with_matching(id, &body.draft, &body.bulk, body.scope)
        .await?;
    Ok(Json(UpdatedWithMatching {
        transaction,
        matching,
    }))
}

pub async fn delete_transaction(
    Session { store, .. }: Session,
    ApiPath(id): ApiPath<TransactionId>,
) -> ApiResult<StatusCode> {
    store.delete_transaction(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- fallback -------------------------------------------------------------

pub async fn not_found() -> ApiError {
    ApiError::Request {
        status: StatusCode::NOT_FOUND,
        message: "no such API route".to_owned(),
    }
}

pub async fn method_not_allowed() -> ApiError {
    ApiError::Request {
        status: StatusCode::METHOD_NOT_ALLOWED,
        message: "method not allowed for this API route".to_owned(),
    }
}

// ---- accounts: track all and merge -----------------------------------------

pub async fn track_accounts(
    Session { store, .. }: Session,
    ApiJson(body): ApiJson<TrackAll>,
) -> ApiResult<Json<TrackedResponse>> {
    let changed = store.set_accounts_tracked(&body.ids, body.tracked).await?;
    Ok(Json(TrackedResponse { changed }))
}

pub async fn merge_account(
    Session { store, .. }: Session,
    ApiPath(id): ApiPath<AccountId>,
    ApiJson(body): ApiJson<MergeRequest>,
) -> ApiResult<Json<AccountMerge>> {
    Ok(Json(store.merge_accounts(id, body.into).await?))
}

// ---- repeats --------------------------------------------------------------

pub async fn create_repeat(
    Session { store, .. }: Session,
    ApiJson(draft): ApiJson<RepeatDraft>,
) -> ApiResult<Created<RepeatSaved>> {
    let (repeat, created) = store.create_repeat(&draft, today()).await?;
    Ok((StatusCode::CREATED, Json(RepeatSaved { repeat, created })))
}

pub async fn update_repeat(
    Session { store, .. }: Session,
    ApiPath(id): ApiPath<RepeatId>,
    ApiJson(draft): ApiJson<RepeatDraft>,
) -> ApiResult<Json<RepeatSaved>> {
    let (repeat, created) = store.update_repeat(id, &draft, today()).await?;
    Ok(Json(RepeatSaved { repeat, created }))
}

/// Makes a repeat suggestion a repeat, attaching its past transactions.
pub async fn accept_suggestion(
    Session { store, .. }: Session,
    ApiJson(accept): ApiJson<AcceptSuggestion>,
) -> ApiResult<Created<SuggestionAccepted>> {
    let (repeat, attached, created) = store.accept_suggestion(&accept, today()).await?;
    Ok((
        StatusCode::CREATED,
        Json(SuggestionAccepted {
            repeat,
            attached,
            created,
        }),
    ))
}

/// Dismisses a repeat suggestion so it is not suggested again.
pub async fn dismiss_suggestion(
    Session { store, .. }: Session,
    ApiJson(key): ApiJson<SuggestionKey>,
) -> ApiResult<Json<SuggestionKey>> {
    Ok(Json(store.dismiss_suggestion(&key).await?))
}

pub async fn delete_repeat(
    Session { store, .. }: Session,
    ApiPath(id): ApiPath<RepeatId>,
) -> ApiResult<Json<RepeatDeleted>> {
    let removed = store.delete_repeat(id, today()).await?;
    Ok(Json(RepeatDeleted { removed }))
}

// ---- transactions: bulk edits ----------------------------------------------

pub async fn bulk_edit_transactions(
    Session { store, .. }: Session,
    ApiJson(bulk): ApiJson<BulkEdit>,
) -> ApiResult<Json<BulkEdited>> {
    let changed = store.bulk_edit(&bulk).await?;
    Ok(Json(BulkEdited { changed }))
}

pub async fn rename_accounts(
    Session { store, .. }: Session,
    ApiJson(body): ApiJson<RenameAccounts>,
) -> ApiResult<Json<AccountsRenamed>> {
    Ok(Json(store.rename_accounts(&body.ids, &body.name).await?))
}

// ---- accounts: reconcile ----------------------------------------------------

/// Clears the listed transactions on account `id` and saves the
/// reconciliation. Another user's account is 404; a transaction that isn't
/// on the account, or a cleared balance that doesn't match, is 422.
pub async fn reconcile_account(
    Session { store, .. }: Session,
    ApiPath(id): ApiPath<AccountId>,
    ApiJson(body): ApiJson<txn_core::api::ReconcileRequest>,
) -> ApiResult<Json<txn_core::api::ReconcileResponse>> {
    let (reconciliation, cleared) = store.reconcile(id, &body).await?;
    Ok(Json(txn_core::api::ReconcileResponse {
        reconciliation,
        cleared,
    }))
}
