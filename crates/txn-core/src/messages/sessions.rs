//! Messages and labels for the Settings "Signed-in devices" list.

use chrono::NaiveDate;

use super::{THIS_DEVICE, plural};
use crate::dates::format_date;

/// Heading of the Settings section listing the user's sessions.
pub const SIGNED_IN_DEVICES_TITLE: &str = "Signed-in devices";

/// Hint under the heading.
pub const SIGNED_IN_DEVICES_HINT: &str =
    "Every app and browser signed in to your account. A device signs out by itself after 30 days unused.";

/// Button that signs out every session but this one.
pub const SIGN_OUT_OTHERS_BUTTON: &str = "Sign out other devices";

/// Status when there was nothing else to sign out, and the note under the
/// list when only this device is signed in.
pub const NO_OTHER_DEVICES: &str = "No other devices are signed in";

/// One line of the list: `"Firefox on Windows (this device) · signed in
/// 12/1/2026 · last used 12/17/2026"`.
#[must_use]
pub fn session_line(
    label: &str,
    signed_in: NaiveDate,
    last_used: NaiveDate,
    current: bool,
) -> String {
    let this = if current {
        format!(" ({THIS_DEVICE})")
    } else {
        String::new()
    };
    format!(
        "{label}{this} · signed in {} · last used {}",
        format_date(signed_in),
        format_date(last_used)
    )
}

/// Confirmation before signing out `others` other devices.
#[must_use]
pub fn confirm_sign_out_others(others: usize) -> String {
    format!(
        "Sign out {}? They will need your password to sign in again. This device stays signed in.",
        plural(others, "other device")
    )
}

/// Status after "Sign out other devices" ended `ended` sessions.
#[must_use]
pub fn signed_out_others(ended: u64) -> String {
    if ended == 0 {
        NO_OTHER_DEVICES.to_owned()
    } else {
        let count = usize::try_from(ended).unwrap_or(usize::MAX);
        format!("Signed out {}", plural(count, "other device"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap_or_default()
    }

    #[test]
    fn line_marks_this_device() {
        assert_eq!(
            session_line("Firefox on Windows", day(1), day(17), true),
            "Firefox on Windows (this device) · signed in 12/1/2026 · last used 12/17/2026"
        );
    }

    #[test]
    fn line_of_another_device_has_no_mark() {
        assert_eq!(
            session_line("Terminal (txn-tui)", day(2), day(3), false),
            "Terminal (txn-tui) · signed in 12/2/2026 · last used 12/3/2026"
        );
    }

    #[test]
    fn confirmation_counts_the_others() {
        assert_eq!(
            confirm_sign_out_others(2),
            "Sign out 2 other devices? They will need your password to sign in again. This device stays signed in."
        );
    }

    #[test]
    fn signed_out_one() {
        assert_eq!(signed_out_others(1), "Signed out 1 other device");
    }

    #[test]
    fn signed_out_none() {
        assert_eq!(signed_out_others(0), NO_OTHER_DEVICES);
    }
}
