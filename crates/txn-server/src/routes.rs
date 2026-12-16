//! Handlers for the `/api` routes.

use std::time::Instant;

use axum::Json;
use axum::extract::State;
use axum::http::{Extensions, HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use txn_core::accounts::{AccountMerge, AccountsRenamed, RenameAccounts, TrackAll};
use txn_core::api::{
    AccountUpdate, BudgetChange, BudgetSaved, DataReset, DeleteCategoryResponse, ImportResponse,
    MergeRequest, NameRequest, PasswordChange, RepeatDeleted, RepeatSaved, ResetRequest,
    RestoreRequest, RestoreSummary, SessionResponse, SettingsResponse, TrackedResponse, Versions,
};
use txn_core::backup::Backup;
use txn_core::bulk::{BulkEdit, BulkEdited, UpdateWithMatching, UpdatedWithMatching};
use txn_core::import::ImportBatch;
use txn_core::undo::{UndoId, UndoPoint, UndoSummary};
use txn_core::{
    Account, AccountId, Category, CategoryId, Credentials, RepeatDraft, RepeatId, Snapshot,
    StoreError, Transaction, TransactionDraft, TransactionId, User, UserSettings,
};

use crate::error::{ApiError, ApiJson, ApiPath};
use crate::session::{self, AppState, Session};
use crate::throttle::{self, Key};

type ApiResult<T> = Result<T, ApiError>;
type Created<T> = (StatusCode, Json<T>);

// ---- session --------------------------------------------------------------

/// Signs in: checks the username and password, starts a session and returns
/// its token (also set as the session cookie). A session the request already
/// carried is ended once the new one exists. Expired sessions are purged on
/// the way.
pub async fn sign_in(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    ApiJson(credentials): ApiJson<Credentials>,
) -> ApiResult<Response> {
    let store = state.store();
    store.delete_expired_sessions().await?;
    let keys = limit_keys(&state, &headers, &extensions, &credentials.username);
    refuse_if_locked(&state, &keys)?;
    let user = match store
        .authenticate(&credentials.username, &credentials.password)
        .await
    {
        Ok(user) => user,
        Err(error) => {
            tracing::warn!(username = %credentials.username, "sign-in refused");
            if matches!(error, StoreError::BadLogin) {
                record_failure(&state, &keys);
            }
            return Err(error.into());
        }
    };
    state.limits().succeeded(&keys);
    let token = store.create_session(user.id).await?.into_string();
    let cookie = session::set_cookie(&token, state.secure_cookies()).map_err(internal)?;
    if let Some(old) = session::session_token(&headers) {
        store.delete_session(old).await?;
    }
    tracing::info!(username = %user.username, "signed in");
    let body = SessionResponse {
        token,
        username: user.username,
    };
    Ok(([(header::SET_COOKIE, cookie)], Json(body)).into_response())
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

/// Changes the signed-in user's password and ends their other sessions; the
/// one making the change stays signed in.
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

// ---- accounts -------------------------------------------------------------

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
