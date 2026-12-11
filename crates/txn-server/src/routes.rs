//! Handlers for the `/api` routes.

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use txn_core::accounts::{AccountMerge, AccountsRenamed, RenameAccounts, TrackAll};
use txn_core::api::{
    AccountUpdate, CreatedResponse, DataReset, DeleteCategoryResponse, ImportResponse,
    MergeRequest, NameRequest, TrackedResponse,
};
use txn_core::bulk::{BulkEdit, BulkEdited, UpdateWithMatching, UpdatedWithMatching};
use txn_core::import::ImportBatch;
use txn_core::{
    Account, AccountId, Bill, BillDraft, BillId, Category, CategoryId, Credentials, Snapshot,
    Transaction, TransactionDraft, TransactionId,
};

use crate::error::{ApiError, ApiJson, ApiPath};
use crate::session::{self, AppState, Session};

type ApiResult<T> = Result<T, ApiError>;
type Created<T> = (StatusCode, Json<T>);

// ---- session --------------------------------------------------------------

/// Signs in: connects with the credentials and starts a new session, ending
/// the browser's previous one (if any) only once the new one works.
pub async fn sign_in(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiJson(credentials): ApiJson<Credentials>,
) -> ApiResult<Response> {
    let (host, username) = (credentials.host.clone(), credentials.username.clone());
    let store = state.connector().connect(credentials).await?;
    let id = state.insert(store).map_err(internal)?;
    let cookie = session::set_cookie(&id).map_err(internal)?;
    if let Some(old) = session::session_id(&headers) {
        state.remove(old).await;
    }
    tracing::info!(%host, %username, "signed in");
    Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response())
}

/// Signs out: closes the session's connections and clears the cookie. Also
/// succeeds when there is no session.
pub async fn sign_out(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(id) = session::session_id(&headers) {
        state.remove(id).await;
    }
    (
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, session::clear_cookie())],
    )
        .into_response()
}

fn internal(error: impl std::fmt::Display) -> ApiError {
    ApiError::Request {
        status: StatusCode::INTERNAL_SERVER_ERROR,
        message: error.to_string(),
    }
}

// ---- snapshot -------------------------------------------------------------

pub async fn snapshot(Session(store): Session) -> ApiResult<Json<Snapshot>> {
    Ok(Json(store.snapshot().await?))
}

// ---- reset ----------------------------------------------------------------

pub async fn reset_all(Session(store): Session) -> ApiResult<Json<DataReset>> {
    Ok(Json(store.reset_all().await?))
}

// ---- categories -----------------------------------------------------------

pub async fn list_categories(Session(store): Session) -> ApiResult<Json<Vec<Category>>> {
    Ok(Json(store.categories().await?))
}

pub async fn create_category(
    Session(store): Session,
    ApiJson(body): ApiJson<NameRequest>,
) -> ApiResult<Created<Category>> {
    let category = store.create_category(&body.name).await?;
    Ok((StatusCode::CREATED, Json(category)))
}

pub async fn rename_category(
    Session(store): Session,
    ApiPath(id): ApiPath<CategoryId>,
    ApiJson(body): ApiJson<NameRequest>,
) -> ApiResult<Json<Category>> {
    Ok(Json(store.rename_category(id, &body.name).await?))
}

pub async fn delete_category(
    Session(store): Session,
    ApiPath(id): ApiPath<CategoryId>,
) -> ApiResult<Json<DeleteCategoryResponse>> {
    let moved = store.delete_category(id).await?;
    Ok(Json(DeleteCategoryResponse { moved }))
}

// ---- accounts -------------------------------------------------------------

pub async fn list_accounts(Session(store): Session) -> ApiResult<Json<Vec<Account>>> {
    Ok(Json(store.accounts().await?))
}

/// Applies the rename and/or tracked flag in one atomic update. An empty body
/// is a no-op that returns the account as is.
pub async fn update_account(
    Session(store): Session,
    ApiPath(id): ApiPath<AccountId>,
    ApiJson(update): ApiJson<AccountUpdate>,
) -> ApiResult<Json<Account>> {
    Ok(Json(store.update_account(id, &update).await?))
}

// ---- bills ----------------------------------------------------------------

pub async fn list_bills(Session(store): Session) -> ApiResult<Json<Vec<Bill>>> {
    Ok(Json(store.bills().await?))
}

pub async fn create_bill(
    Session(store): Session,
    ApiJson(draft): ApiJson<BillDraft>,
) -> ApiResult<Created<Bill>> {
    let bill = store.create_bill(&draft).await?;
    Ok((StatusCode::CREATED, Json(bill)))
}

pub async fn update_bill(
    Session(store): Session,
    ApiPath(id): ApiPath<BillId>,
    ApiJson(draft): ApiJson<BillDraft>,
) -> ApiResult<Json<Bill>> {
    Ok(Json(store.update_bill(id, &draft).await?))
}

pub async fn delete_bill(
    Session(store): Session,
    ApiPath(id): ApiPath<BillId>,
) -> ApiResult<StatusCode> {
    store.delete_bill(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- transactions ---------------------------------------------------------

pub async fn list_transactions(Session(store): Session) -> ApiResult<Json<Vec<Transaction>>> {
    Ok(Json(store.transactions().await?))
}

pub async fn create_transaction(
    Session(store): Session,
    ApiJson(draft): ApiJson<TransactionDraft>,
) -> ApiResult<Created<Transaction>> {
    let txn = store.create_transaction(&draft).await?;
    Ok((StatusCode::CREATED, Json(txn)))
}

pub async fn import_transactions(
    Session(store): Session,
    ApiJson(batch): ApiJson<ImportBatch>,
) -> ApiResult<Created<ImportResponse>> {
    let imported = store.import_transactions(&batch).await?;
    Ok((StatusCode::CREATED, Json(ImportResponse { imported })))
}

pub async fn update_transaction(
    Session(store): Session,
    ApiPath(id): ApiPath<TransactionId>,
    ApiJson(draft): ApiJson<TransactionDraft>,
) -> ApiResult<Json<Transaction>> {
    Ok(Json(store.update_transaction(id, &draft).await?))
}

pub async fn update_transaction_with_matching(
    Session(store): Session,
    ApiPath(id): ApiPath<TransactionId>,
    ApiJson(body): ApiJson<UpdateWithMatching>,
) -> ApiResult<Json<UpdatedWithMatching>> {
    let (transaction, matching) = store
        .update_transaction_with_matching(id, &body.draft, &body.bulk)
        .await?;
    Ok(Json(UpdatedWithMatching {
        transaction,
        matching,
    }))
}

pub async fn delete_transaction(
    Session(store): Session,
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
    Session(store): Session,
    ApiJson(body): ApiJson<TrackAll>,
) -> ApiResult<Json<TrackedResponse>> {
    let changed = store.set_accounts_tracked(&body.ids, body.tracked).await?;
    Ok(Json(TrackedResponse { changed }))
}

pub async fn merge_account(
    Session(store): Session,
    ApiPath(id): ApiPath<AccountId>,
    ApiJson(body): ApiJson<MergeRequest>,
) -> ApiResult<Json<AccountMerge>> {
    Ok(Json(store.merge_accounts(id, body.into).await?))
}

// ---- transactions: repeating entries and bulk edits ------------------------

pub async fn create_transactions(
    Session(store): Session,
    ApiJson(drafts): ApiJson<Vec<TransactionDraft>>,
) -> ApiResult<Created<CreatedResponse>> {
    let created = store.create_transactions(&drafts).await?;
    Ok((StatusCode::CREATED, Json(CreatedResponse { created })))
}

pub async fn bulk_edit_transactions(
    Session(store): Session,
    ApiJson(bulk): ApiJson<BulkEdit>,
) -> ApiResult<Json<BulkEdited>> {
    let changed = store.bulk_edit(&bulk).await?;
    Ok(Json(BulkEdited { changed }))
}

pub async fn rename_accounts(
    Session(store): Session,
    ApiJson(body): ApiJson<RenameAccounts>,
) -> ApiResult<Json<AccountsRenamed>> {
    Ok(Json(store.rename_accounts(&body.ids, &body.name).await?))
}
