//! Settings' "Signed-in devices" list (pure, wasm-safe): the user's live
//! sessions from `GET /api/sessions` and "Sign out other devices".

use chrono::{DateTime, NaiveDate, Utc};

use crate::api::SignedInDevice;
use crate::messages;

/// How many of `devices` are not this one: what "Sign out other devices"
/// would sign out.
#[must_use]
pub fn other_count(devices: &[SignedInDevice]) -> usize {
    devices.iter().filter(|device| !device.current).count()
}

/// The list's line for `device` ([`messages::session_line`]), its times
/// turned into dates by `date` (each UI picks the user's time zone).
#[must_use]
pub fn line(device: &SignedInDevice, date: impl Fn(DateTime<Utc>) -> NaiveDate) -> String {
    messages::session_line(
        &device.label,
        date(device.created_at),
        date(device.last_used_at),
        device.current,
    )
}

/// The confirmation before signing out the others, or `None` when there
/// is nobody else to sign out (the button can then be disabled).
#[must_use]
pub fn confirm_sign_out_others(devices: &[SignedInDevice]) -> Option<String> {
    match other_count(devices) {
        0 => None,
        others => Some(messages::confirm_sign_out_others(others)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(label: &str, current: bool) -> SignedInDevice {
        let at = DateTime::parse_from_rfc3339("2026-12-17T23:30:00Z")
            .unwrap()
            .with_timezone(&Utc);
        SignedInDevice {
            label: label.to_owned(),
            created_at: at,
            last_used_at: at,
            current,
        }
    }

    #[test]
    fn counts_only_the_other_devices() {
        let devices = [device("A", true), device("B", false), device("C", false)];
        assert_eq!(other_count(&devices), 2);
    }

    #[test]
    fn line_uses_the_given_dates() {
        let text = line(&device("A", true), |at| at.date_naive().succ_opt().unwrap());
        assert_eq!(
            text,
            "A (this device) · signed in 12/18/2026 · last used 12/18/2026"
        );
    }

    #[test]
    fn nothing_to_confirm_when_alone() {
        assert_eq!(confirm_sign_out_others(&[device("A", true)]), None);
    }

    #[test]
    fn confirms_the_others() {
        let devices = [device("A", true), device("B", false)];
        assert_eq!(
            confirm_sign_out_others(&devices),
            Some(messages::confirm_sign_out_others(1))
        );
    }
}
