//! Window-free pieces of the two-factor sign-in screens: the Settings status
//! line and remembered-device rows, the QR code as runs of squares, the code
//! checks and the recovery-codes file.

use std::path::Path;

use chrono::{DateTime, Local, Utc};
use txn_core::api::{RememberedDevice, TwoFactorStatus};
use txn_core::messages::{self, CODE_INVALID};
use txn_core::model::DeviceId;
use txn_core::two_factor::{Code, QrMatrix, parse_code};

/// Light border drawn around the QR code, in modules (phones need 4).
pub const QR_BORDER: usize = 4;

/// Confirm button of the set-up dialog.
pub const TURN_ON_BUTTON: &str = messages::TURN_ON_TWO_FACTOR_BUTTON;

/// Prompt of the New recovery codes… dialog.
pub const NEW_CODES_PROMPT: &str = messages::NEW_RECOVERY_CODES_PROMPT;

/// Confirm button of the New recovery codes… dialog.
pub const MAKE_CODES_BUTTON: &str = messages::MAKE_RECOVERY_CODES_BUTTON;

/// Status line after "Copy".
pub const CODES_COPIED: &str = messages::RECOVERY_CODES_COPIED;

/// A run of squares of one colour in a row of the QR code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    /// Dark (black) or light (white).
    pub dark: bool,
    /// Squares in the run.
    pub len: usize,
}

/// The QR code row by row, run-length encoded, inside a light border of
/// `border` modules (so the view draws one box per run, not per module).
pub fn qr_rows(matrix: &QrMatrix, border: usize) -> Vec<Vec<Run>> {
    let size = matrix.width() + 2 * border;
    let light = vec![Run {
        dark: false,
        len: size,
    }];
    let mut rows = vec![light.clone(); border];
    for modules in matrix.rows() {
        let mut row: Vec<Run> = Vec::new();
        let cells = std::iter::repeat_n(false, border)
            .chain(modules.iter().copied())
            .chain(std::iter::repeat_n(false, border));
        for dark in cells {
            match row.last_mut() {
                Some(run) if run.dark == dark => run.len += 1,
                _ => row.push(Run { dark, len: 1 }),
            }
        }
        rows.push(row);
    }
    rows.extend(vec![light; border]);
    rows
}

/// The Settings status line: "On · 8 recovery codes left" or "Off".
pub fn status_text(status: &TwoFactorStatus) -> String {
    messages::two_factor_status(status.enabled, status.recovery_codes_left)
}

/// One remembered device in the Settings list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceRow {
    /// For `Forget`.
    pub id: DeviceId,
    /// The label with last-used and expiry dates.
    pub text: String,
    /// The device this app runs on (forgetting it also forgets the local
    /// token).
    pub current: bool,
}

fn local_date(time: DateTime<Utc>) -> chrono::NaiveDate {
    time.with_timezone(&Local).date_naive()
}

/// The rows of the remembered-devices list, newest first as the server
/// sends them, with dates in the user's time zone.
pub fn device_rows(status: &TwoFactorStatus) -> Vec<DeviceRow> {
    status.devices.iter().map(device_row).collect()
}

fn device_row(device: &RememberedDevice) -> DeviceRow {
    DeviceRow {
        id: device.id,
        text: messages::device_line(
            &device.label,
            local_date(device.last_used_at),
            local_date(device.expires_at),
            device.current,
        ),
        current: device.current,
    }
}

/// Whether forgetting `id` forgets this computer's own token (it is the
/// current device).
pub fn is_current(status: &TwoFactorStatus, id: DeviceId) -> bool {
    status
        .devices
        .iter()
        .any(|device| device.id == id && device.current)
}

/// The set-up dialog's code: six digits from the authenticator app.
///
/// # Errors
///
/// The text to show when nothing is typed or it isn't six digits (a
/// recovery code can't confirm a set-up).
pub fn setup_code(text: &str) -> Result<String, String> {
    match parse_code(text) {
        Ok(Code::Totp(code)) => Ok(code),
        Ok(Code::Recovery(_)) => Err(CODE_INVALID.to_owned()),
        Err(error) => Err(error.to_string()),
    }
}

/// The text of the recovery codes, one per line, for Copy.
pub fn codes_text(codes: &[String]) -> String {
    let mut text = codes.join("\n");
    text.push('\n');
    text
}

/// Writes the recovery-codes file to `path`; returns the status text.
///
/// # Errors
///
/// The message to show when the file can't be written.
pub fn write_codes(path: &Path, username: &str, codes: &[String]) -> Result<String, String> {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    std::fs::write(path, messages::recovery_codes_file(username, codes))
        .map(|()| messages::recovery_codes_saved(&name))
        .map_err(|error| format!("Could not save \"{name}\": {error}"))
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone as _;

    use super::*;

    fn matrix() -> QrMatrix {
        QrMatrix::new("otpauth://totp/Transactions:me?secret=JBSWY3DP").unwrap()
    }

    fn device(id: i64, current: bool) -> RememberedDevice {
        let time = Utc.with_ymd_and_hms(2026, 12, 16, 12, 0, 0).unwrap();
        RememberedDevice {
            id: DeviceId(id),
            label: "Firefox on Windows".into(),
            created_at: time,
            last_used_at: time,
            expires_at: time + chrono::Duration::days(30),
            current,
        }
    }

    fn status(devices: Vec<RememberedDevice>) -> TwoFactorStatus {
        TwoFactorStatus {
            enabled: true,
            recovery_codes_left: 8,
            devices,
        }
    }

    mod qr {
        use super::*;

        #[test]
        fn every_row_is_as_wide_as_the_code_plus_the_border() {
            let m = matrix();
            let wide = m.width() + 2 * QR_BORDER;
            assert!(
                qr_rows(&m, QR_BORDER).iter().all(|row| row
                    .iter()
                    .map(|run| run.len)
                    .sum::<usize>()
                    == wide)
            );
        }

        #[test]
        fn there_are_as_many_rows_as_columns() {
            let m = matrix();
            assert_eq!(qr_rows(&m, QR_BORDER).len(), m.width() + 2 * QR_BORDER);
        }

        #[test]
        fn the_border_is_light() {
            let rows = qr_rows(&matrix(), QR_BORDER);
            assert!(
                rows[..QR_BORDER]
                    .iter()
                    .all(|row| row.iter().all(|r| !r.dark))
            );
        }

        #[test]
        fn runs_alternate_colours() {
            assert!(
                qr_rows(&matrix(), QR_BORDER)
                    .iter()
                    .all(|row| { row.windows(2).all(|pair| pair[0].dark != pair[1].dark) })
            );
        }

        #[test]
        fn the_dark_squares_match_the_modules() {
            let m = matrix();
            let rows = qr_rows(&m, QR_BORDER);
            let drawn: usize = rows
                .iter()
                .flatten()
                .filter(|run| run.dark)
                .map(|run| run.len)
                .sum();
            let expected = m.rows().flatten().filter(|dark| **dark).count();
            assert_eq!(drawn, expected);
        }
    }

    mod status {
        use super::*;

        #[test]
        fn names_the_recovery_codes_left() {
            assert_eq!(status_text(&status(vec![])), "On · 8 recovery codes left");
        }

        #[test]
        fn off_when_not_enabled() {
            assert_eq!(status_text(&TwoFactorStatus::default()), "Off");
        }

        #[test]
        fn rows_mark_the_current_device() {
            let rows = device_rows(&status(vec![device(1, false), device(2, true)]));
            assert_eq!(
                rows.iter().map(|row| row.current).collect::<Vec<_>>(),
                [false, true]
            );
        }

        #[test]
        fn row_text_names_the_device() {
            let rows = device_rows(&status(vec![device(1, true)]));
            assert!(
                rows[0]
                    .text
                    .starts_with("Firefox on Windows (this device) · last used")
            );
        }

        #[test]
        fn forgetting_the_current_device_is_known() {
            let s = status(vec![device(1, false), device(2, true)]);
            assert_eq!(
                (is_current(&s, DeviceId(1)), is_current(&s, DeviceId(2))),
                (false, true)
            );
        }
    }

    mod codes {
        use super::*;

        #[test]
        fn setup_takes_six_digits() {
            assert_eq!(setup_code("123 456"), Ok("123456".to_owned()));
        }

        #[test]
        fn setup_refuses_a_recovery_code() {
            assert_eq!(setup_code("abcd-efgh-jk"), Err(CODE_INVALID.to_owned()));
        }

        #[test]
        fn setup_refuses_nothing() {
            assert_eq!(setup_code(""), Err(messages::CODE_MISSING.to_owned()));
        }

        #[test]
        fn copied_text_has_a_code_per_line() {
            let codes = vec!["abcd-efgh-jk".to_owned(), "mnpq-rstv-wx".to_owned()];
            assert_eq!(codes_text(&codes), "abcd-efgh-jk\nmnpq-rstv-wx\n");
        }

        #[test]
        fn the_file_holds_the_codes_and_the_user() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("codes.txt");
            let codes = vec!["abcd-efgh-jk".to_owned()];
            write_codes(&path, "alice", &codes).unwrap();
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(text.contains("alice") && text.contains("abcd-efgh-jk"));
        }

        #[test]
        fn saving_reports_the_file_name() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("codes.txt");
            assert_eq!(
                write_codes(&path, "alice", &[]).unwrap(),
                "Saved the recovery codes to \"codes.txt\""
            );
        }

        #[test]
        fn an_unwritable_path_is_reported() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("missing").join("codes.txt");
            assert!(
                write_codes(&path, "alice", &[])
                    .unwrap_err()
                    .starts_with("Could not save \"codes.txt\": ")
            );
        }
    }
}
