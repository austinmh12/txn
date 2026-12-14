//! Sends [`ApiRequest`]s with the browser's `fetch` (via gloo-net).
//!
//! Kept minimal: everything that can be decided without a browser lives in
//! [`crate::state`].

use gloo_net::http::{Request, Response};
use serde::de::DeserializeOwned;
use txn_core::Snapshot;

use crate::state::api::{ApiError, ApiRequest, Method};

/// Sends `request` and returns the response if its status is 2xx.
async fn send(request: &ApiRequest) -> Result<Response, ApiError> {
    let path = request.path.as_str();
    let builder = match request.method {
        Method::Get => Request::get(path),
        Method::Post => Request::post(path),
        Method::Put => Request::put(path),
        Method::Patch => Request::patch(path),
        Method::Delete => Request::delete(path),
    };
    let sent = match &request.body {
        Some(body) => {
            builder
                .header("Content-Type", "application/json")
                .body(body.as_str())
                .map_err(|e| ApiError::Encode(e.to_string()))?
                .send()
                .await
        }
        None => builder.send().await,
    };
    let response = sent.map_err(|e| ApiError::Network(e.to_string()))?;
    if response.ok() {
        return Ok(response);
    }
    // The body is only used for the message; an unreadable one still yields
    // an error describing the status.
    let text = response.text().await.unwrap_or_default();
    Err(ApiError::from_response(response.status(), &text))
}

/// Sends `request` and decodes the JSON response body.
///
/// # Errors
///
/// Any [`ApiError`]: network failure, error status, or an unexpected body.
pub async fn fetch_json<T: DeserializeOwned>(request: &ApiRequest) -> Result<T, ApiError> {
    send(request)
        .await?
        .json()
        .await
        .map_err(|e| ApiError::Decode(e.to_string()))
}

/// Sends `request`, ignoring any response body (e.g. `204 No Content`).
///
/// # Errors
///
/// [`ApiError::Network`] or [`ApiError::Server`].
pub async fn execute(request: &ApiRequest) -> Result<(), ApiError> {
    send(request).await.map(drop)
}

/// Reads a file the user chose as text.
///
/// # Errors
///
/// A description of why the browser could not read it.
pub async fn read_text(file: &web_sys::File) -> Result<String, String> {
    let text = wasm_bindgen_futures::JsFuture::from(file.text())
        .await
        .map_err(|error| format!("{error:?}"))?;
    text.as_string()
        .ok_or_else(|| "the file is not text".to_owned())
}

/// Loads categories, accounts, repeats and transactions in one request.
///
/// # Errors
///
/// Any [`ApiError`] from [`fetch_json`].
pub async fn load_snapshot() -> Result<Snapshot, ApiError> {
    fetch_json(&ApiRequest::snapshot()).await
}
