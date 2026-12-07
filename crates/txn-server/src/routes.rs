//! Handlers for the `/api` routes.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use txn_core::accounts::{AccountMerge, AccountsRenamed, RenameAccounts, TrackAll};
use txn_core::api::{
    AccountUpdate, CreatedResponse, DataReset, DeleteCategoryResponse, ImportResponse,
    MergeRequest, NameRequest, TrackedResponse,
};
use txn_core::bulk::{BulkEdit, BulkEdited, UpdateWithMatching, UpdatedWithMatching};
use txn_core::import::ImportBatch;
use txn_core::{
    Account, AccountId, Bill, BillDraft, BillId, Category, CategoryId, Snapshot, Store,
    Transaction, TransactionDraft, TransactionId,
};

use crate::error::{ApiError, ApiJson, ApiPath};

type ApiResult<T> = Result<T, ApiError>;
type Created<T> = (StatusCode, Json<T>);

// ---- snapshot -------------------------------------------------------------

pub async fn snapshot(State(store): State<Store>) -> ApiResult<Json<Snapshot>> {
    Ok(Json(store.snapshot().await?))
}

// ---- reset ----------------------------------------------------------------

pub async fn reset_all(State(store): State<Store>) -> ApiResult<Json<DataReset>> {
    Ok(Json(store.reset_all().await?))
}

// ---- categories -----------------------------------------------------------

pub async fn list_categories(State(store): State<Store>) -> ApiResult<Json<Vec<Category>>> {
    Ok(Json(store.categories().await?))
}

pub async fn create_category(
    State(store): State<Store>,
    ApiJson(body): ApiJson<NameRequest>,
) -> ApiResult<Created<Category>> {
    let category = store.create_category(&body.name).await?;
    Ok((StatusCode::CREATED, Json(category)))
}

pub async fn rename_category(
    State(store): State<Store>,
    ApiPath(id): ApiPath<CategoryId>,
    ApiJson(body): ApiJson<NameRequest>,
) -> ApiResult<Json<Category>> {
    Ok(Json(store.rename_category(id, &body.name).await?))
}

pub async fn delete_category(
    State(store): State<Store>,
    ApiPath(id): ApiPath<CategoryId>,
) -> ApiResult<Json<DeleteCategoryResponse>> {
    let moved = store.delete_category(id).await?;
    Ok(Json(DeleteCategoryResponse { moved }))
}

// ---- accounts -------------------------------------------------------------

pub async fn list_accounts(State(store): State<Store>) -> ApiResult<Json<Vec<Account>>> {
    Ok(Json(store.accounts().await?))
}

/// Applies the rename and/or tracked flag in one atomic update. An empty body
/// is a no-op that returns the account as is.
pub async fn update_account(
    State(store): State<Store>,
    ApiPath(id): ApiPath<AccountId>,
    ApiJson(update): ApiJson<AccountUpdate>,
) -> ApiResult<Json<Account>> {
    Ok(Json(store.update_account(id, &update).await?))
}

// ---- bills ----------------------------------------------------------------

pub async fn list_bills(State(store): State<Store>) -> ApiResult<Json<Vec<Bill>>> {
    Ok(Json(store.bills().await?))
}

pub async fn create_bill(
    State(store): State<Store>,
    ApiJson(draft): ApiJson<BillDraft>,
) -> ApiResult<Created<Bill>> {
    let bill = store.create_bill(&draft).await?;
    Ok((StatusCode::CREATED, Json(bill)))
}

pub async fn update_bill(
    State(store): State<Store>,
    ApiPath(id): ApiPath<BillId>,
    ApiJson(draft): ApiJson<BillDraft>,
) -> ApiResult<Json<Bill>> {
    Ok(Json(store.update_bill(id, &draft).await?))
}

pub async fn delete_bill(
    State(store): State<Store>,
    ApiPath(id): ApiPath<BillId>,
) -> ApiResult<StatusCode> {
    store.delete_bill(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- transactions ---------------------------------------------------------

pub async fn list_transactions(State(store): State<Store>) -> ApiResult<Json<Vec<Transaction>>> {
    Ok(Json(store.transactions().await?))
}

pub async fn create_transaction(
    State(store): State<Store>,
    ApiJson(draft): ApiJson<TransactionDraft>,
) -> ApiResult<Created<Transaction>> {
    let txn = store.create_transaction(&draft).await?;
    Ok((StatusCode::CREATED, Json(txn)))
}

pub async fn import_transactions(
    State(store): State<Store>,
    ApiJson(batch): ApiJson<ImportBatch>,
) -> ApiResult<Created<ImportResponse>> {
    let imported = store.import_transactions(&batch).await?;
    Ok((StatusCode::CREATED, Json(ImportResponse { imported })))
}

pub async fn update_transaction(
    State(store): State<Store>,
    ApiPath(id): ApiPath<TransactionId>,
    ApiJson(draft): ApiJson<TransactionDraft>,
) -> ApiResult<Json<Transaction>> {
    Ok(Json(store.update_transaction(id, &draft).await?))
}

pub async fn update_transaction_with_matching(
    State(store): State<Store>,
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
    State(store): State<Store>,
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
    State(store): State<Store>,
    ApiJson(body): ApiJson<TrackAll>,
) -> ApiResult<Json<TrackedResponse>> {
    let changed = store.set_accounts_tracked(&body.ids, body.tracked).await?;
    Ok(Json(TrackedResponse { changed }))
}

pub async fn merge_account(
    State(store): State<Store>,
    ApiPath(id): ApiPath<AccountId>,
    ApiJson(body): ApiJson<MergeRequest>,
) -> ApiResult<Json<AccountMerge>> {
    Ok(Json(store.merge_accounts(id, body.into).await?))
}

// ---- transactions: repeating entries and bulk edits ------------------------

pub async fn create_transactions(
    State(store): State<Store>,
    ApiJson(drafts): ApiJson<Vec<TransactionDraft>>,
) -> ApiResult<Created<CreatedResponse>> {
    let created = store.create_transactions(&drafts).await?;
    Ok((StatusCode::CREATED, Json(CreatedResponse { created })))
}

pub async fn bulk_edit_transactions(
    State(store): State<Store>,
    ApiJson(bulk): ApiJson<BulkEdit>,
) -> ApiResult<Json<BulkEdited>> {
    let changed = store.bulk_edit(&bulk).await?;
    Ok(Json(BulkEdited { changed }))
}

pub async fn rename_accounts(
    State(store): State<Store>,
    ApiJson(body): ApiJson<RenameAccounts>,
) -> ApiResult<Json<AccountsRenamed>> {
    Ok(Json(store.rename_accounts(&body.ids, &body.name).await?))
}
