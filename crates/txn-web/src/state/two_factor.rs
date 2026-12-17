//! Settings' "Two-factor sign-in" panel: status, remembered devices and the
//! dialog that sets two-factor sign-in up, turns it off or makes new recovery
//! codes.
//!
//! Setting up is three steps in one dialog: the password, then the QR code
//! and key with a box for the code the authenticator app shows, then the
//! recovery codes (shown once). Turning it off and new recovery codes ask
//! for the password only. A wrong password (401 `BAD_LOGIN`) keeps the
//! dialog and the session, like [`crate::state::backup::PasswordDialog`].

use std::fmt::Write as _;

use txn_core::DeviceId;
use txn_core::api::{RecoveryCodes, TwoFactorSetup, TwoFactorStatus};
use txn_core::messages::{
    self, BAD_LOGIN, CONFIRM_TURN_OFF_TWO_FACTOR, NEW_RECOVERY_CODES_BUTTON, RECOVERY_CODES_HINT,
    RECOVERY_CODES_REPLACED, RECOVERY_CODES_TITLE, SCAN_QR_HINT, SET_UP_TWO_FACTOR_BUTTON,
    SETUP_PASSWORD_HINT, TURN_OFF_TWO_FACTOR_BUTTON, TWO_FACTOR_DISABLED, TWO_FACTOR_ENABLED,
    WRONG_PASSWORD,
};
use txn_core::two_factor::{Code, QrMatrix, format_secret, parse_code};

use super::api::{ApiError, ApiRequest};
use super::status::Status;

/// Modules of light border drawn round the QR code (what phones need).
pub const QR_BORDER: usize = 4;

/// Prompt of the New recovery codes dialog.
pub const NEW_CODES_PROMPT: &str = messages::NEW_RECOVERY_CODES_PROMPT;

/// Confirm button of the code step of setting up.
pub const TURN_ON_LABEL: &str = messages::TURN_ON_TWO_FACTOR_BUTTON;

/// Status after Copy put the recovery codes on the clipboard.
pub const CODES_COPIED: &str = messages::RECOVERY_CODES_COPIED;

/// What a dialog does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// Set up (or replace the key of) two-factor sign-in.
    SetUp,
    /// Turn it off.
    TurnOff,
    /// Replace the recovery codes.
    NewCodes,
}

/// What the answer to a [`Call`]'s request is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    /// A `TwoFactorSetup`.
    Setup,
    /// `RecoveryCodes`.
    Codes,
    /// No body (204).
    Nothing,
}

/// A request to send and the kind of answer to expect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    /// The request.
    pub request: ApiRequest,
    /// How to read the answer.
    pub reply: Reply,
}

/// A QR code as one SVG path in a square viewBox of `size` modules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrImage {
    /// Modules per side including the light border.
    pub size: usize,
    /// One `M{x} {y}h1v1h-1z` square per dark module.
    pub path: String,
}

/// The QR code of `matrix`, dark modules only (draw them black on white).
pub fn qr_image(matrix: &QrMatrix) -> QrImage {
    let mut path = String::new();
    for (y, row) in matrix.rows().enumerate() {
        for (x, _) in row.iter().enumerate().filter(|(_, dark)| **dark) {
            // Writing to a `String` can't fail.
            let _ = write!(path, "M{} {}h1v1h-1z", x + QR_BORDER, y + QR_BORDER);
        }
    }
    QrImage {
        size: matrix.width() + 2 * QR_BORDER,
        path,
    }
}

/// The second step of setting up: the new key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scan {
    /// The key in groups of four, to type by hand.
    pub key: String,
    /// The QR code, or why it can't be drawn.
    pub qr: Result<QrImage, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    Password,
    Scan(Scan),
    Codes(Vec<String>),
}

/// The Set up / Turn off / New recovery codes dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TwoFactorDialog {
    /// What the dialog is for.
    pub flow: Flow,
    step: Step,
    /// The typed password (password step).
    pub password: String,
    /// The typed code (setup's code step).
    pub code: String,
    /// What went wrong with the last attempt.
    pub error: Option<String>,
    /// Whether a request is in flight.
    pub busy: bool,
}

impl TwoFactorDialog {
    /// A dialog on its password step.
    pub const fn new(flow: Flow) -> Self {
        Self {
            flow,
            step: Step::Password,
            password: String::new(),
            code: String::new(),
            error: None,
            busy: false,
        }
    }

    /// The heading.
    pub fn title(&self) -> &'static str {
        match (&self.step, self.flow) {
            (Step::Codes(_), _) => RECOVERY_CODES_TITLE,
            (_, Flow::SetUp) => SET_UP_TWO_FACTOR_BUTTON.trim_end_matches('…'),
            (_, Flow::TurnOff) => TURN_OFF_TWO_FACTOR_BUTTON.trim_end_matches('…'),
            (_, Flow::NewCodes) => NEW_RECOVERY_CODES_BUTTON.trim_end_matches('…'),
        }
    }

    /// The text under the heading.
    pub fn prompt(&self) -> &'static str {
        match (&self.step, self.flow) {
            (Step::Codes(_), _) => RECOVERY_CODES_HINT,
            (Step::Scan(_), _) => SCAN_QR_HINT,
            (Step::Password, Flow::SetUp) => SETUP_PASSWORD_HINT,
            (Step::Password, Flow::TurnOff) => CONFIRM_TURN_OFF_TWO_FACTOR,
            (Step::Password, Flow::NewCodes) => NEW_CODES_PROMPT,
        }
    }

    /// The label of the confirm button.
    pub fn confirm_label(&self) -> &'static str {
        match &self.step {
            Step::Scan(_) => TURN_ON_LABEL,
            _ => self.title(),
        }
    }

    /// Whether the confirm button is red (turning protection off).
    pub fn is_danger(&self) -> bool {
        self.flow == Flow::TurnOff && matches!(self.step, Step::Password)
    }

    /// The key and QR code, on the code step of setting up.
    pub const fn scan(&self) -> Option<&Scan> {
        match &self.step {
            Step::Scan(scan) => Some(scan),
            _ => None,
        }
    }

    /// Whether the dialog is on the code step of setting up.
    pub const fn is_scanning(&self) -> bool {
        self.scan().is_some()
    }

    /// The recovery codes, once made.
    pub fn codes(&self) -> Option<&[String]> {
        match &self.step {
            Step::Codes(codes) => Some(codes),
            _ => None,
        }
    }

    /// Records the typed password and clears the last error.
    pub fn edit_password(&mut self, password: String) {
        self.password = password;
        self.error = None;
    }

    /// Records the typed code and clears the last error.
    pub fn edit_code(&mut self, code: String) {
        self.code = code;
        self.error = None;
    }

    /// Whether the confirm button is enabled.
    pub fn can_confirm(&self) -> bool {
        !self.busy
            && match &self.step {
                Step::Password => !self.password.is_empty(),
                Step::Scan(_) => !self.code.trim().is_empty(),
                Step::Codes(_) => false,
            }
    }

    /// The request to send, marking the dialog busy. `None` when it can't be
    /// confirmed yet, or the code is refused (then `error` says why).
    pub fn begin(&mut self) -> Option<Call> {
        if !self.can_confirm() {
            return None;
        }
        let built = match (&self.step, self.flow) {
            (Step::Scan(_), _) => match parse_code(&self.code) {
                Ok(Code::Totp(code)) => (ApiRequest::enable_two_factor(&code), Reply::Codes),
                Ok(Code::Recovery(_)) => {
                    self.error = Some(messages::CODE_INVALID.to_owned());
                    return None;
                }
                Err(error) => {
                    self.error = Some(error.to_string());
                    return None;
                }
            },
            (_, Flow::SetUp) => (
                ApiRequest::start_two_factor_setup(&self.password),
                Reply::Setup,
            ),
            (_, Flow::TurnOff) => (
                ApiRequest::disable_two_factor(&self.password),
                Reply::Nothing,
            ),
            (_, Flow::NewCodes) => (ApiRequest::new_recovery_codes(&self.password), Reply::Codes),
        };
        match built {
            (Ok(request), reply) => {
                self.busy = true;
                self.error = None;
                Some(Call { request, reply })
            }
            (Err(error), _) => {
                self.error = Some(error.to_string());
                None
            }
        }
    }

    /// The new key arrived: shows it and the QR code. The password is
    /// dropped.
    pub fn setup_received(&mut self, setup: &TwoFactorSetup) {
        self.busy = false;
        self.error = None;
        self.password.clear();
        self.code.clear();
        self.step = Step::Scan(Scan {
            key: format_secret(&setup.secret),
            qr: QrMatrix::new(&setup.uri)
                .map(|matrix| qr_image(&matrix))
                .map_err(|error| error.to_string()),
        });
    }

    /// The recovery codes arrived: shows them (once). The status says what
    /// happened.
    pub fn codes_received(&mut self, codes: &RecoveryCodes) -> Status {
        self.busy = false;
        self.error = None;
        self.password.clear();
        self.code.clear();
        self.step = Step::Codes(codes.recovery_codes.clone());
        Status::success(match self.flow {
            Flow::SetUp => TWO_FACTOR_ENABLED,
            Flow::TurnOff | Flow::NewCodes => RECOVERY_CODES_REPLACED,
        })
    }

    /// Two-factor sign-in was turned off.
    pub fn turned_off(&mut self) -> Status {
        self.busy = false;
        self.password.clear();
        Status::success(TWO_FACTOR_DISABLED)
    }

    /// The codes one per line, for Copy.
    pub fn copy_text(&self) -> String {
        self.codes().unwrap_or_default().join("\n")
    }

    /// Which step the dialog is on, so the UI can remount its dialog (and
    /// focus the first field) when it changes.
    pub const fn step_key(&self) -> u8 {
        match self.step {
            Step::Password => 0,
            Step::Scan(_) => 1,
            Step::Codes(_) => 2,
        }
    }

    /// The text of the file Save to file… writes.
    pub fn file_text(&self, username: &str) -> String {
        messages::recovery_codes_file(username, self.codes().unwrap_or_default())
    }

    /// Records a failed request. A wrong password (401 `BAD_LOGIN`) clears
    /// the box; a wrong setup code clears the code; any error stays in the
    /// dialog. Returns `true` when the session ended (any other 401).
    pub fn failed(&mut self, error: &ApiError) -> bool {
        self.busy = false;
        match error {
            ApiError::Server {
                status: 401,
                message,
            } if message == BAD_LOGIN => {
                self.password.clear();
                self.error = Some(WRONG_PASSWORD.to_owned());
                false
            }
            _ if error.is_unauthorized() => true,
            _ => {
                if self.is_scanning() {
                    self.code.clear();
                }
                self.error = Some(error.to_string());
                false
            }
        }
    }
}

/// The panel's status line: `"On · 8 recovery codes left"` or `"Off"`.
pub fn status_line(status: &TwoFactorStatus) -> String {
    messages::two_factor_status(status.enabled, status.recovery_codes_left)
}

/// One remembered device in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceRow {
    /// For [`forget_request`].
    pub id: DeviceId,
    /// The device's name, for the status after forgetting it.
    pub label: String,
    /// Name, last use and expiry (dates in UTC).
    pub line: String,
}

/// The remembered devices, in the server's order (newest first).
pub fn device_rows(status: &TwoFactorStatus) -> Vec<DeviceRow> {
    status
        .devices
        .iter()
        .map(|device| DeviceRow {
            id: device.id,
            label: device.label.clone(),
            line: messages::device_line(
                &device.label,
                device.last_used_at.date_naive(),
                device.expires_at.date_naive(),
                device.current,
            ),
        })
        .collect()
}

/// `DELETE /api/two-factor/devices/{id}`.
pub fn forget_request(id: DeviceId) -> ApiRequest {
    ApiRequest::forget_device(id)
}

/// `DELETE /api/two-factor/devices`.
pub fn forget_all_request() -> ApiRequest {
    ApiRequest::forget_all_devices()
}

/// Status after forgetting the device named `label`.
pub fn forgot_status(label: &str) -> Status {
    Status::success(messages::device_forgotten(label))
}

#[cfg(test)]
#[path = "tests/two_factor.rs"]
mod tests;
