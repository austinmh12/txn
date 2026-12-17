//! Messages for signing in and out and changing the password.

use super::plural;

/// Error when Change password is submitted without the current password.
pub const MISSING_CURRENT_PASSWORD: &str = "Enter your current password";

/// Shown on the sign-in page while connecting.
pub const SIGNING_IN: &str = "Signing in…";

/// Status after signing out (Settings → Sign out).
pub const SIGNED_OUT: &str = "Signed out";

/// Error when the web API is used without signing in (or after the server
/// restarted and forgot the session).
pub const NOT_SIGNED_IN: &str = "Not signed in. Sign in again.";

/// Status after signing in: `"Signed in as alice"`.
#[must_use]
pub fn signed_in(username: &str) -> String {
    format!("Signed in as {username}")
}

/// Error for a wrong username or password (sign-in, or the current password
/// when changing it).
pub const BAD_LOGIN: &str = "Wrong username or password";

/// Error when sign-in (or the current password in Change password) is paused
/// after too many wrong passwords: `"Too many sign-in attempts. Try again in
/// 2 minutes."`. Under a minute it counts seconds; otherwise whole minutes,
/// rounded up.
#[must_use]
pub fn too_many_sign_ins(retry_after_secs: u64) -> String {
    let wait = if retry_after_secs < 60 {
        plural(
            usize::try_from(retry_after_secs).unwrap_or(usize::MAX),
            "second",
        )
    } else {
        plural(
            usize::try_from(retry_after_secs.div_ceil(60)).unwrap_or(usize::MAX),
            "minute",
        )
    };
    format!("Too many sign-in attempts. Try again in {wait}.")
}

/// Status after changing the password in Settings.
pub const PASSWORD_CHANGED: &str = "Password changed";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_in_names_the_user() {
        assert_eq!(signed_in("alice"), "Signed in as alice");
    }

    #[test]
    fn too_many_sign_ins_counts_seconds_under_a_minute() {
        assert_eq!(
            too_many_sign_ins(30),
            "Too many sign-in attempts. Try again in 30 seconds."
        );
    }

    #[test]
    fn too_many_sign_ins_uses_the_singular_for_one_minute() {
        assert_eq!(
            too_many_sign_ins(60),
            "Too many sign-in attempts. Try again in 1 minute."
        );
    }

    #[test]
    fn too_many_sign_ins_rounds_minutes_up() {
        assert_eq!(
            too_many_sign_ins(61),
            "Too many sign-in attempts. Try again in 2 minutes."
        );
    }
}
