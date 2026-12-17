//! Messages and labels for two-factor sign-in.

use super::plural;

use chrono::NaiveDate;

use crate::dates::format_date;

// ---- two-factor sign-in ---------------------------------------------------

/// Heading of the sign-in page's second step and of the Settings section.
pub const TWO_FACTOR_TITLE: &str = "Two-factor sign-in";

/// Label of the code box on the sign-in page's second step (and of the
/// setup's confirmation code).
pub const CODE_LABEL: &str = "Authentication code";

/// Hint under [`CODE_LABEL`] on the sign-in page.
pub const CODE_HINT: &str = "The 6 digits from your authenticator app, or a recovery code";

/// Hint under [`CODE_LABEL`] while setting up.
pub const SETUP_CODE_HINT: &str = "The 6 digits your authenticator app shows for Transactions";

/// Tick box on the sign-in page's second step.
pub const REMEMBER_DEVICE_LABEL: &str = "Remember this device for 30 days";

/// Button that leaves the code step for the password step.
pub const BACK_BUTTON: &str = "Back";

/// Error when the code box is empty.
pub const CODE_MISSING: &str = "Enter the code from your authenticator app";

/// Error when the code is neither 6 digits nor a recovery code.
pub const CODE_INVALID: &str = "Enter the 6 digits from your authenticator app or a recovery code";

/// Error for a wrong (or already used) code on the sign-in page.
pub const WRONG_CODE: &str = "Wrong authentication code";

/// Error when the code step ran out (5 minutes or 5 wrong codes): the app
/// goes back to the password step.
pub const SIGN_IN_AGAIN: &str =
    "That sign-in took too long or had too many wrong codes. Sign in again.";

/// Error when the server has no `TXN_SECRET_KEY`, so it can't check or set up
/// codes.
pub const MISSING_SECRET_KEY: &str = "The server is missing TXN_SECRET_KEY; ask the admin";

/// Error when the setup's code doesn't match the new key.
pub const WRONG_SETUP_CODE: &str =
    "That code doesn't match. Check the key in your authenticator app and try the newest code.";

/// Error when turning two-factor sign-in on without starting the setup.
pub const NO_PENDING_SETUP: &str = "Start the setup again: there is no new key to confirm";

/// Error when asking for new recovery codes while two-factor sign-in is off.
pub const TWO_FACTOR_NOT_ENABLED: &str = "Two-factor sign-in is off";

/// Error when a QR code can't be made (the text is too long).
pub const QR_TOO_LONG: &str = "The QR code can't be drawn; type the key instead";

/// Temporary sign-in error in apps that can't ask for a code yet.
pub const TWO_FACTOR_NOT_SUPPORTED: &str =
    "This account uses two-factor sign-in, which this app can't do yet";

/// Settings status line: `"On · 8 recovery codes left"` or `"Off"`.
#[must_use]
pub fn two_factor_status(enabled: bool, recovery_codes_left: u32) -> String {
    if enabled {
        format!("On · {}", recovery_codes_left_text(recovery_codes_left))
    } else {
        "Off".to_owned()
    }
}

/// `"8 recovery codes left"`, `"1 recovery code left"`, or
/// `"No recovery codes left"`.
#[must_use]
pub fn recovery_codes_left_text(left: u32) -> String {
    match left {
        0 => "No recovery codes left".to_owned(),
        n => format!(
            "{} left",
            plural(usize::try_from(n).unwrap_or(usize::MAX), "recovery code")
        ),
    }
}

/// Status after signing in with a recovery code: `"Signed in as alice with
/// a recovery code. 9 recovery codes left."`, with a nudge to make new ones
/// when few are left.
#[must_use]
pub fn recovery_codes_left(username: &str, left: u32) -> String {
    let text = format!(
        "Signed in as {username} with a recovery code. {}.",
        recovery_codes_left_text(left)
    );
    if left <= 2 {
        format!("{text} Make new ones in Settings → {TWO_FACTOR_TITLE}.")
    } else {
        text
    }
}

/// Settings button that starts the setup.
pub const SET_UP_TWO_FACTOR_BUTTON: &str = "Set up…";
/// Settings button that turns two-factor sign-in off (asks for the password).
pub const TURN_OFF_TWO_FACTOR_BUTTON: &str = "Turn off…";
/// Settings button that replaces the recovery codes (asks for the password).
pub const NEW_RECOVERY_CODES_BUTTON: &str = "New recovery codes…";

/// Button that confirms the code during set-up and turns two-factor on.
pub const TURN_ON_TWO_FACTOR_BUTTON: &str = "Turn on";

/// Prompt of the New recovery codes… dialog (asks for the password).
pub const NEW_RECOVERY_CODES_PROMPT: &str =
    "Enter your password to make 10 new recovery codes. The old ones stop working.";

/// Button that makes the new recovery codes.
pub const MAKE_RECOVERY_CODES_BUTTON: &str = "Make new codes";

/// Status after Copy put the recovery codes on the clipboard.
pub const RECOVERY_CODES_COPIED: &str = "Copied the recovery codes";

/// Status after the recovery codes were saved to a file: `Saved the recovery
/// codes to "codes.txt"`.
#[must_use]
pub fn recovery_codes_saved(file: &str) -> String {
    format!("Saved the recovery codes to \"{file}\"")
}
/// Button that forgets one remembered device.
pub const FORGET_DEVICE_BUTTON: &str = "Forget";
/// Button that forgets every remembered device.
pub const FORGET_ALL_DEVICES_BUTTON: &str = "Forget all";
/// Mark beside the device the app is running on.
pub const THIS_DEVICE: &str = "this device";
/// Heading of the remembered devices list.
pub const REMEMBERED_DEVICES_TITLE: &str = "Remembered devices";
/// Shown instead of an empty remembered devices list.
pub const NO_REMEMBERED_DEVICES: &str = "No remembered devices";
/// Setup step 1: asks for the password before showing a new key.
pub const SETUP_PASSWORD_HINT: &str = "Enter your password to set up two-factor sign-in";
/// Setup step 2: under the QR code.
pub const SCAN_QR_HINT: &str = "Scan this QR code with your authenticator app, or type in the key below, then enter the code it shows";
/// Label of the key typed in by hand.
pub const SECRET_KEY_LABEL: &str = "Key";
/// Heading of the recovery codes shown once.
pub const RECOVERY_CODES_TITLE: &str = "Recovery codes";
/// Under the recovery codes.
pub const RECOVERY_CODES_HINT: &str = "Each code works once instead of a code from your app. Keep them somewhere safe: they won't be shown again.";
/// Button that copies the recovery codes.
pub const COPY_CODES_BUTTON: &str = "Copy";
/// Button that saves the recovery codes to a file.
pub const SAVE_CODES_BUTTON: &str = "Save to file…";
/// Button that closes the recovery codes.
pub const SAVED_CODES_BUTTON: &str = "I've saved them";
/// Suggested file name for saved recovery codes.
pub const RECOVERY_CODES_FILE_NAME: &str = "transactions-recovery-codes.txt";
/// Status after turning two-factor sign-in on.
pub const TWO_FACTOR_ENABLED: &str = "Two-factor sign-in is on";
/// Status after turning it off.
pub const TWO_FACTOR_DISABLED: &str =
    "Two-factor sign-in is off. Remembered devices and recovery codes were removed.";
/// Status after making new recovery codes.
pub const RECOVERY_CODES_REPLACED: &str = "New recovery codes made; the old ones no longer work";
/// Status after forgetting every remembered device.
pub const ALL_DEVICES_FORGOTTEN: &str = "Every remembered device was forgotten";
/// Asks before turning two-factor sign-in off.
pub const CONFIRM_TURN_OFF_TWO_FACTOR: &str =
    "Turn off two-factor sign-in? Your recovery codes and remembered devices are removed too.";

/// Status after forgetting one device: `"Forgot Firefox on Windows"`.
#[must_use]
pub fn device_forgotten(label: &str) -> String {
    format!("Forgot {label}")
}

/// One remembered device's details: `"Firefox on Windows · last used
/// 12/16/2026 · until 1/15/2027"`, with `" (this device)"` after the label
/// for the current one.
#[must_use]
pub fn device_line(label: &str, last_used: NaiveDate, expires: NaiveDate, current: bool) -> String {
    let this = if current {
        format!(" ({THIS_DEVICE})")
    } else {
        String::new()
    };
    format!(
        "{label}{this} · last used {} · until {}",
        format_date(last_used),
        format_date(expires)
    )
}

/// What "Save to file…" writes: a heading, the codes one per line and the
/// hint.
#[must_use]
pub fn recovery_codes_file(username: &str, codes: &[String]) -> String {
    let mut text = format!("Transactions recovery codes for {username}\n\n");
    for code in codes {
        text.push_str(code);
        text.push('\n');
    }
    text.push('\n');
    text.push_str(RECOVERY_CODES_HINT);
    text.push('\n');
    text
}
