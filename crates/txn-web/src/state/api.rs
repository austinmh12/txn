//! Requests to the `txn-server` JSON API. The builders live in
//! [`txn_core::api::request`] (shared with `txn-client`, and tested there);
//! this module re-exports them for the web's state and UI code.
//! [`crate::http`] sends them from the browser.

pub use txn_core::api::request::{ApiError, ApiRequest, Method};
