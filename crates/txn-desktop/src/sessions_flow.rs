//! Window-free pieces of the Settings "Signed-in devices" panel: the list's
//! lines (dates in the user's time zone), whether "Sign out other devices"
//! has anything to do, and its confirmation.

use chrono::{DateTime, Local, NaiveDate, Utc};
use txn_core::api::SignedInDevice;
use txn_core::sessions;

fn local_date(time: DateTime<Utc>) -> NaiveDate {
    time.with_timezone(&Local).date_naive()
}

/// The list's lines, in the server's order (this device first).
pub fn device_lines(devices: &[SignedInDevice]) -> Vec<String> {
    devices
        .iter()
        .map(|device| sessions::line(device, local_date))
        .collect()
}

/// Whether another device is signed in (the button has something to do).
pub fn has_others(devices: &[SignedInDevice]) -> bool {
    sessions::other_count(devices) > 0
}

/// The confirmation shown before signing out the others, or `None` when
/// this is the only device.
pub fn confirmation(devices: &[SignedInDevice]) -> Option<String> {
    sessions::confirm_sign_out_others(devices)
}

#[cfg(test)]
mod tests {
    use super::*;
    use txn_core::messages;

    fn device(label: &str, current: bool) -> SignedInDevice {
        // Midday UTC, so the local date is the same day in every zone
        // within ±11 hours.
        let at = DateTime::parse_from_rfc3339("2026-12-17T12:00:00Z")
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
    fn lines_follow_the_server_order() {
        let lines = device_lines(&[device("A", true), device("B", false)]);
        assert_eq!(
            lines,
            [
                sessions::line(&device("A", true), local_date),
                sessions::line(&device("B", false), local_date)
            ]
        );
    }

    #[test]
    fn line_marks_this_device() {
        let lines = device_lines(&[device("Desktop (txn-desktop)", true)]);
        assert!(
            lines[0].starts_with(&format!(
                "Desktop (txn-desktop) ({})",
                messages::THIS_DEVICE
            )),
            "{}",
            lines[0]
        );
    }

    #[test]
    fn alone_has_no_others() {
        assert!(!has_others(&[device("A", true)]));
    }

    #[test]
    fn another_device_counts() {
        assert!(has_others(&[device("A", true), device("B", false)]));
    }

    #[test]
    fn confirmation_names_the_count() {
        assert_eq!(
            confirmation(&[device("A", true), device("B", false), device("C", false)]),
            Some(messages::confirm_sign_out_others(2))
        );
    }

    #[test]
    fn no_confirmation_when_alone() {
        assert_eq!(confirmation(&[device("A", true)]), None);
    }
}
