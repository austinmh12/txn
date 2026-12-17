//! Settings' "Signed-in devices" panel: the user's live sessions (`GET
//! /api/sessions`, this device first) and "Sign out other devices" (`DELETE
//! /api/sessions`). Texts and counting come from core's
//! [`txn_core::sessions`].

use chrono::FixedOffset;
use txn_core::api::SignedInDevice;
use txn_core::messages;
use txn_core::sessions;

use super::api::ApiRequest;
use super::status::Status;

/// One signed-in device in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceRow {
    /// Name, sign-in date and last use (dates at `offset`).
    pub line: String,
    /// Whether it is this browser's session.
    pub current: bool,
}

/// The rows of the list in the server's order, dates at the user's
/// `offset` (the UI passes the browser's local offset).
pub fn device_rows(devices: &[SignedInDevice], offset: FixedOffset) -> Vec<DeviceRow> {
    devices
        .iter()
        .map(|device| DeviceRow {
            line: sessions::line(device, |at| at.with_timezone(&offset).date_naive()),
            current: device.current,
        })
        .collect()
}

/// `GET /api/sessions`.
pub fn list_request() -> ApiRequest {
    ApiRequest::signed_in_devices()
}

/// `DELETE /api/sessions`.
pub fn sign_out_others_request() -> ApiRequest {
    ApiRequest::sign_out_other_devices()
}

/// Whether "Sign out other devices" has anything to do.
pub fn can_sign_out_others(devices: &[SignedInDevice]) -> bool {
    sessions::other_count(devices) > 0
}

/// The browser confirmation before signing out the others, `None` when
/// this is the only device.
pub fn confirm_text(devices: &[SignedInDevice]) -> Option<String> {
    sessions::confirm_sign_out_others(devices)
}

/// Status after the server signed out `ended` other devices.
pub fn signed_out_status(ended: u64) -> Status {
    Status::success(messages::signed_out_others(ended))
}

#[cfg(test)]
#[path = "tests/sessions.rs"]
mod tests;
