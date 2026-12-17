//! Two-factor sign-in, the parts every app shares (pure, wasm-safe).
//!
//! A user may turn on codes from an authenticator app (TOTP, RFC 6238:
//! SHA-1, [`TOTP_STEP_SECS`]-second steps, [`TOTP_DIGITS`] digits) plus
//! [`RECOVERY_CODE_COUNT`] one-time recovery codes. The server keeps the key
//! (encrypted) and checks codes (`store`, feature `db`); this module holds
//! what the apps need:
//!
//! - [`parse_code`]: what the user typed in the code box, as a [`Code`]
//!   (spaces and dashes ignored, any case), or a [`CodeError`].
//! - [`TwoFactorForm`]: the sign-in page's second step (code + "Remember this
//!   device").
//! - [`otpauth_uri`], [`QrMatrix`] (the QR code every app draws, with
//!   [`QrMatrix::half_block_lines`] for the terminal) and [`format_secret`]
//!   (the key in groups of 4 to type by hand).
//! - [`format_recovery_code`] / [`recovery_code_from_bytes`]: recovery codes
//!   such as `abcd-efgh-jk`.
//! - [`DeviceToken`] and [`RememberedDevices`]: the remembered device token
//!   that terminal and desktop keep per server and username (never the
//!   password or the key); [`device_label`] names a device from its
//!   `User-Agent`.
//! - [`TwoFactorError`]: the store's two-factor refusals, worded by
//!   [`messages`](crate::messages).

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::api::TwoFactorVerify;
use crate::messages;
use crate::signin::ServerUrl;

/// Digits in an authenticator code.
pub const TOTP_DIGITS: u32 = 6;
/// Seconds per authenticator time step.
pub const TOTP_STEP_SECS: u64 = 30;
/// Steps accepted either side of now (clock drift).
pub const TOTP_SKEW_STEPS: u64 = 1;
/// Bytes of a new key (160 bits, as RFC 4226 recommends): 32 base32 characters.
pub const SECRET_BYTES: usize = 20;
/// Recovery codes made at a time.
pub const RECOVERY_CODE_COUNT: usize = 10;
/// Characters in a recovery code (without dashes): 50 random bits.
pub const RECOVERY_CODE_LEN: usize = 10;
/// Recovery code characters: Crockford's base32, lower case (no `i`, `l`,
/// `o` or `u`, so codes are easy to read back).
pub const RECOVERY_ALPHABET: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";
/// Days a ticked "Remember this device" lasts (fixed, from when it was
/// ticked).
pub const REMEMBER_DEVICE_DAYS: i32 = 30;
/// Minutes a sign-in challenge waits for a code.
pub const CHALLENGE_MINUTES: i32 = 5;
/// Codes tried against one challenge before it is used up.
pub const CHALLENGE_TRIES: i32 = 5;
/// Issuer shown in authenticator apps.
pub const ISSUER: &str = "Transactions";
/// Longest device label kept.
pub const MAX_DEVICE_LABEL_CHARS: usize = 60;

/// A typed code, normalised.
#[derive(Clone, PartialEq, Eq)]
pub enum Code {
    /// Six digits from the authenticator app.
    Totp(String),
    /// A recovery code: [`RECOVERY_CODE_LEN`] characters of
    /// [`RECOVERY_ALPHABET`], without dashes.
    Recovery(String),
}

impl Code {
    /// The normalised text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Totp(code) | Self::Recovery(code) => code,
        }
    }
}

impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Totp(_) => f.write_str("Totp(***)"),
            Self::Recovery(_) => f.write_str("Recovery(***)"),
        }
    }
}

/// Why a typed code can't be sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CodeError {
    /// Nothing typed.
    #[error("{}", messages::CODE_MISSING)]
    Missing,
    /// Neither 6 digits nor a recovery code.
    #[error("{}", messages::CODE_INVALID)]
    Invalid,
}

/// Reads a typed code: spaces and dashes are ignored and letters may be any
/// case. Six digits are an authenticator code; [`RECOVERY_CODE_LEN`]
/// characters of [`RECOVERY_ALPHABET`] a recovery code (`i`/`l` read as `1`
/// and `o` as `0`, as in Crockford's base32).
///
/// # Errors
///
/// [`CodeError::Missing`] for nothing, [`CodeError::Invalid`] otherwise.
pub fn parse_code(text: &str) -> Result<Code, CodeError> {
    let compact: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    if compact.is_empty() {
        return Err(CodeError::Missing);
    }
    if compact.len() == TOTP_DIGITS as usize && compact.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(Code::Totp(compact));
    }
    let recovery: Option<String> = compact.chars().map(recovery_char).collect();
    match recovery {
        Some(code) if code.len() == RECOVERY_CODE_LEN => Ok(Code::Recovery(code)),
        _ => Err(CodeError::Invalid),
    }
}

/// One typed character as a [`RECOVERY_ALPHABET`] character.
fn recovery_char(c: char) -> Option<char> {
    let c = c.to_ascii_lowercase();
    let c = match c {
        'i' | 'l' => '1',
        'o' => '0',
        _ => c,
    };
    u8::try_from(c)
        .ok()
        .filter(|b| RECOVERY_ALPHABET.contains(b))
        .map(char::from)
}

/// A recovery code from [`RECOVERY_CODE_LEN`] random bytes (each picks one of
/// the 32 characters, so every character is equally likely), without
/// dashes.
#[must_use]
pub fn recovery_code_from_bytes(bytes: &[u8; RECOVERY_CODE_LEN]) -> String {
    bytes
        .iter()
        .map(|b| char::from(RECOVERY_ALPHABET[usize::from(b % 32)]))
        .collect()
}

/// A recovery code as shown: `abcdefghjk` → `abcd-efgh-jk`.
#[must_use]
pub fn format_recovery_code(code: &str) -> String {
    grouped(code, 4, "-")
}

/// The key in groups of 4 for typing in by hand:
/// `JBSWY3DPEHPK3PXP` → `JBSW Y3DP EHPK 3PXP`.
#[must_use]
pub fn format_secret(secret: &str) -> String {
    grouped(secret, 4, " ")
}

fn grouped(text: &str, size: usize, separator: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    chars
        .chunks(size)
        .map(|chunk| chunk.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(separator)
}

/// The `otpauth://` URI authenticator apps scan:
/// `otpauth://totp/Transactions:alice?secret=…&issuer=Transactions`. The
/// username is percent-encoded.
#[must_use]
pub fn otpauth_uri(username: &str, secret: &str) -> String {
    format!(
        "otpauth://totp/{ISSUER}:{}?secret={secret}&issuer={ISSUER}",
        percent_encode(username)
    )
}

fn percent_encode(text: &str) -> String {
    use std::fmt::Write as _;
    text.bytes().fold(String::new(), |mut out, b| {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
        out
    })
}

/// A QR code as a square of modules, `true` = dark. Every app draws it from
/// this (dark modules on a light background, with a light border of at
/// least 4 modules around it so phones can read it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrMatrix {
    width: usize,
    dark: Vec<bool>,
}

/// Why a QR code couldn't be made (the text is too long).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{}", messages::QR_TOO_LONG)]
pub struct QrError;

/// Modules of light border [`QrMatrix::half_block_lines`] adds by default.
pub const QR_QUIET_ZONE: usize = 2;

impl QrMatrix {
    /// Encodes `text` (e.g. an [`otpauth_uri`]) with medium error correction.
    ///
    /// # Errors
    ///
    /// [`QrError`] when the text is too long for a QR code.
    pub fn new(text: &str) -> Result<Self, QrError> {
        let code = qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::M)
            .map_err(|_| QrError)?;
        Ok(Self {
            width: code.width(),
            dark: code
                .to_colors()
                .into_iter()
                .map(|color| color == qrcode::Color::Dark)
                .collect(),
        })
    }

    /// Modules per side.
    #[must_use]
    pub fn width(&self) -> usize {
        self.width
    }

    /// Whether the module at column `x`, row `y` is dark (`false` outside).
    #[must_use]
    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        x < self.width && y < self.width && self.dark[y * self.width + x]
    }

    /// The rows, top first.
    pub fn rows(&self) -> impl Iterator<Item = &[bool]> {
        self.dark.chunks(self.width)
    }

    /// The code as text for a terminal: two module rows per line with
    /// half-block characters (`█` both dark, `▀` top dark, `▄` bottom dark,
    /// space both light), inside a light border of `quiet` modules. Draw it
    /// dark-on-light (e.g. black text on a white background), so the spaces
    /// are light.
    #[must_use]
    pub fn half_block_lines(&self, quiet: usize) -> Vec<String> {
        let size = self.width + 2 * quiet;
        let dark = |x: usize, y: usize| {
            x.checked_sub(quiet)
                .zip(y.checked_sub(quiet))
                .is_some_and(|(x, y)| self.is_dark(x, y))
        };
        (0..size.div_ceil(2))
            .map(|line| {
                let (top, bottom) = (line * 2, line * 2 + 1);
                (0..size)
                    .map(|x| match (dark(x, top), bottom < size && dark(x, bottom)) {
                        (true, true) => '█',
                        (true, false) => '▀',
                        (false, true) => '▄',
                        (false, false) => ' ',
                    })
                    .collect()
            })
            .collect()
    }
}

/// The token of a remembered device, given once by
/// `POST /session/two-factor` with `remember`. Terminal and desktop keep it
/// in their device settings file ([`RememberedDevices`]); the web app keeps
/// it only as the `HttpOnly` [`DEVICE_COOKIE`](crate::api::DEVICE_COOKIE).
/// `Debug` hides it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DeviceToken(String);

impl DeviceToken {
    /// Wraps a token from the server or the settings file.
    #[must_use]
    pub fn new(token: impl Into<String>) -> Self {
        Self(token.into())
    }

    /// The token text, to send back when signing in.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for DeviceToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DeviceToken(***)")
    }
}

/// Remembered device tokens of one device, per server and username (the
/// username ignoring case). Terminal and desktop keep this in their device
/// settings file next to the remembered server and username. Signing out
/// keeps it; "Forget" in Settings (or a refused token) removes it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RememberedDevices(BTreeMap<String, DeviceToken>);

impl RememberedDevices {
    fn key(server: &ServerUrl, username: &str) -> String {
        format!("{} {}", server.as_str(), username.trim().to_lowercase())
    }

    /// The token for `username` on `server`, if remembered.
    #[must_use]
    pub fn get(&self, server: &ServerUrl, username: &str) -> Option<&DeviceToken> {
        self.0.get(&Self::key(server, username))
    }

    /// Remembers `token` for `username` on `server`, replacing any older one.
    pub fn set(&mut self, server: &ServerUrl, username: &str, token: DeviceToken) {
        self.0.insert(Self::key(server, username), token);
    }

    /// Forgets the token for `username` on `server`; whether there was one.
    pub fn forget(&mut self, server: &ServerUrl, username: &str) -> bool {
        self.0.remove(&Self::key(server, username)).is_some()
    }

    /// Whether nothing is remembered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// A short name for a device from its `User-Agent`: `"Terminal (txn-tui)"`,
/// `"Desktop (txn-desktop)"`, `"Firefox on Windows"`, or `"Unknown device"`.
#[must_use]
pub fn device_label(user_agent: Option<&str>) -> String {
    let agent = user_agent.map_or("", str::trim);
    if agent.is_empty() {
        return "Unknown device".to_owned();
    }
    if agent.starts_with("txn-tui") {
        return "Terminal (txn-tui)".to_owned();
    }
    if agent.starts_with("txn-desktop") {
        return "Desktop (txn-desktop)".to_owned();
    }
    let browser = [
        ("Edg/", "Edge"),
        ("OPR/", "Opera"),
        ("Firefox/", "Firefox"),
        ("FxiOS/", "Firefox"),
        ("CriOS/", "Chrome"),
        ("Chrome/", "Chrome"),
        ("Safari/", "Safari"),
    ]
    .into_iter()
    .find(|(mark, _)| agent.contains(mark))
    .map(|(_, name)| name);
    let system = [
        ("Windows", "Windows"),
        ("Android", "Android"),
        ("iPhone", "iOS"),
        ("iPad", "iPadOS"),
        ("Macintosh", "macOS"),
        ("CrOS", "ChromeOS"),
        ("Linux", "Linux"),
    ]
    .into_iter()
    .find(|(mark, _)| agent.contains(mark))
    .map(|(_, name)| name);
    match (browser, system) {
        (Some(browser), Some(system)) => format!("{browser} on {system}"),
        (Some(name), None) | (None, Some(name)) => name.to_owned(),
        (None, None) => agent.chars().take(MAX_DEVICE_LABEL_CHARS).collect(),
    }
}

/// The sign-in page's second step: the code box and "Remember this device
/// for 30 days".
#[derive(Clone, Default, PartialEq, Eq)]
pub struct TwoFactorForm {
    /// What is typed in the code box.
    pub code: String,
    /// "Remember this device for 30 days".
    pub remember: bool,
}

impl fmt::Debug for TwoFactorForm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TwoFactorForm")
            .field("code", &"***")
            .field("remember", &self.remember)
            .finish()
    }
}

impl TwoFactorForm {
    /// The body of `POST /session/two-factor` for `challenge`.
    ///
    /// # Errors
    ///
    /// [`CodeError`] when the code box can't be sent.
    pub fn to_request(&self, challenge: &str) -> Result<TwoFactorVerify, CodeError> {
        let code = parse_code(&self.code)?;
        Ok(TwoFactorVerify {
            challenge: challenge.to_owned(),
            code: code.as_str().to_owned(),
            remember: self.remember,
        })
    }
}

/// Why the store refused a two-factor step. `Display` is the text to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TwoFactorError {
    /// A wrong or already used code at sign-in (401).
    #[error("{}", messages::WRONG_CODE)]
    WrongCode,
    /// The challenge is unknown, expired or used up (401): sign in again.
    #[error("{}", messages::SIGN_IN_AGAIN)]
    SignInAgain,
    /// The setup's code doesn't match the pending key (422).
    #[error("{}", messages::WRONG_SETUP_CODE)]
    WrongSetupCode,
    /// Turning on without a pending key (409).
    #[error("{}", messages::NO_PENDING_SETUP)]
    NoPendingSetup,
    /// New recovery codes while two-factor sign-in is off (409).
    #[error("{}", messages::TWO_FACTOR_NOT_ENABLED)]
    NotEnabled,
    /// The server has no `TXN_SECRET_KEY` (503).
    #[error("{}", messages::MISSING_SECRET_KEY)]
    MissingSecretKey,
    /// The typed code can't be read (422).
    #[error(transparent)]
    Code(#[from] CodeError),
}

#[cfg(test)]
mod tests {
    use super::*;

    mod parse_code {
        use super::*;

        #[test]
        fn six_digits_are_a_totp_code() {
            assert_eq!(parse_code("123456"), Ok(Code::Totp("123456".into())));
        }

        #[test]
        fn spaces_and_dashes_are_ignored() {
            assert_eq!(parse_code(" 123 - 456 "), Ok(Code::Totp("123456".into())));
        }

        #[test]
        fn a_recovery_code_is_lowercased_without_dashes() {
            assert_eq!(
                parse_code("ABCD-EFGH-JK"),
                Ok(Code::Recovery("abcdefghjk".into()))
            );
        }

        #[test]
        fn look_alike_letters_read_as_digits() {
            assert_eq!(
                parse_code("abcd-efgh-IO"),
                Ok(Code::Recovery("abcdefgh10".into()))
            );
        }

        #[test]
        fn ten_digits_are_a_recovery_code() {
            assert_eq!(
                parse_code("0123456789"),
                Ok(Code::Recovery("0123456789".into()))
            );
        }

        #[test]
        fn blank_is_missing() {
            assert_eq!(parse_code(" - "), Err(CodeError::Missing));
        }

        #[test]
        fn five_digits_are_invalid() {
            assert_eq!(parse_code("12345"), Err(CodeError::Invalid));
        }

        #[test]
        fn a_u_is_invalid() {
            assert_eq!(parse_code("abcd-efgh-ju"), Err(CodeError::Invalid));
        }

        #[test]
        fn non_ascii_is_invalid() {
            assert_eq!(parse_code("abcd-efgh-jé"), Err(CodeError::Invalid));
        }

        #[test]
        fn debug_hides_the_code() {
            assert!(!format!("{:?}", parse_code("123456")).contains("123456"));
        }
    }

    mod recovery_codes {
        use super::*;

        #[test]
        fn bytes_pick_alphabet_characters() {
            assert_eq!(
                recovery_code_from_bytes(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9]),
                "0123456789"
            );
        }

        #[test]
        fn bytes_wrap_around_the_alphabet() {
            assert_eq!(
                recovery_code_from_bytes(&[31, 32, 255, 10, 42, 0, 0, 0, 0, 0]),
                "z0zaa00000"
            );
        }

        #[test]
        fn made_codes_parse_back() {
            let code = recovery_code_from_bytes(&[200, 17, 3, 99, 250, 31, 64, 5, 1, 128]);
            assert_eq!(
                parse_code(&format_recovery_code(&code)),
                Ok(Code::Recovery(code))
            );
        }

        #[test]
        fn are_shown_in_groups_of_four() {
            assert_eq!(format_recovery_code("abcdefghjk"), "abcd-efgh-jk");
        }
    }

    #[test]
    fn format_secret_groups_by_four() {
        assert_eq!(
            format_secret("JBSWY3DPEHPK3PXPAB"),
            "JBSW Y3DP EHPK 3PXP AB"
        );
    }

    mod otpauth_uri {
        use super::*;

        #[test]
        fn names_the_issuer_and_user() {
            assert_eq!(
                otpauth_uri("alice", "JBSWY3DPEHPK3PXP"),
                "otpauth://totp/Transactions:alice?secret=JBSWY3DPEHPK3PXP&issuer=Transactions"
            );
        }

        #[test]
        fn percent_encodes_the_username() {
            assert!(otpauth_uri("Bob Smith:1", "K").contains("Transactions:Bob%20Smith%3A1?"));
        }
    }

    mod qr {
        use super::*;

        fn uri() -> String {
            otpauth_uri("alice", "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP")
        }

        #[test]
        fn is_square() {
            let qr = QrMatrix::new(&uri()).unwrap();
            assert!(
                qr.rows().all(|row| row.len() == qr.width()) && qr.rows().count() == qr.width()
            );
        }

        #[test]
        fn has_a_finder_pattern_in_the_corner() {
            let qr = QrMatrix::new(&uri()).unwrap();
            // The top-left finder: a dark 7×7 ring around a light ring.
            assert!(qr.is_dark(0, 0) && qr.is_dark(6, 6) && !qr.is_dark(1, 1) && qr.is_dark(3, 3));
        }

        #[test]
        fn outside_is_light() {
            let qr = QrMatrix::new(&uri()).unwrap();
            assert!(!qr.is_dark(qr.width(), 0));
        }

        #[test]
        fn half_blocks_halve_the_rows_with_the_border() {
            let qr = QrMatrix::new(&uri()).unwrap();
            let lines = qr.half_block_lines(QR_QUIET_ZONE);
            let size = qr.width() + 2 * QR_QUIET_ZONE;
            assert_eq!(
                (lines.len(), lines[0].chars().count()),
                (size.div_ceil(2), size)
            );
        }

        #[test]
        fn half_blocks_start_with_a_light_border() {
            let qr = QrMatrix::new(&uri()).unwrap();
            assert!(qr.half_block_lines(2)[0].chars().all(|c| c == ' '));
        }

        #[test]
        fn half_blocks_draw_the_finder() {
            let qr = QrMatrix::new(&uri()).unwrap();
            // Border 1: line 0 holds the border row (light) above row 0 (dark).
            assert_eq!(qr.half_block_lines(1)[0].chars().nth(1), Some('▄'));
        }

        #[test]
        fn too_long_text_is_refused() {
            assert_eq!(QrMatrix::new(&"x".repeat(5_000)), Err(QrError));
        }
    }

    mod remembered_devices {
        use super::*;

        fn server() -> ServerUrl {
            ServerUrl::parse("localhost:3000").unwrap()
        }

        #[test]
        fn are_kept_per_username_ignoring_case() {
            let mut devices = RememberedDevices::default();
            devices.set(&server(), "Alice", DeviceToken::new("t1"));
            assert_eq!(
                devices.get(&server(), " alice "),
                Some(&DeviceToken::new("t1"))
            );
        }

        #[test]
        fn are_kept_per_server() {
            let mut devices = RememberedDevices::default();
            devices.set(&server(), "alice", DeviceToken::new("t1"));
            let other = ServerUrl::parse("budget.example.com").unwrap();
            assert_eq!(devices.get(&other, "alice"), None);
        }

        #[test]
        fn forget_removes_the_token() {
            let mut devices = RememberedDevices::default();
            devices.set(&server(), "alice", DeviceToken::new("t1"));
            assert!(devices.forget(&server(), "ALICE") && devices.is_empty());
        }

        #[test]
        fn round_trip_as_json() {
            let mut devices = RememberedDevices::default();
            devices.set(&server(), "alice", DeviceToken::new("t1"));
            let json = serde_json::to_string(&devices).unwrap();
            assert_eq!(
                serde_json::from_str::<RememberedDevices>(&json).unwrap(),
                devices
            );
        }

        #[test]
        fn debug_hides_tokens() {
            let mut devices = RememberedDevices::default();
            devices.set(&server(), "alice", DeviceToken::new("secret-token"));
            assert!(!format!("{devices:?}").contains("secret-token"));
        }
    }

    mod device_label {
        use super::*;

        #[test]
        fn names_the_terminal_app() {
            assert_eq!(device_label(Some("txn-tui/0.1.0")), "Terminal (txn-tui)");
        }

        #[test]
        fn names_the_desktop_app() {
            assert_eq!(
                device_label(Some("txn-desktop/0.1.0")),
                "Desktop (txn-desktop)"
            );
        }

        #[test]
        fn names_firefox_on_windows() {
            let agent =
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:133.0) Gecko/20100101 Firefox/133.0";
            assert_eq!(device_label(Some(agent)), "Firefox on Windows");
        }

        #[test]
        fn names_edge_before_chrome() {
            let agent = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0";
            assert_eq!(device_label(Some(agent)), "Edge on Windows");
        }

        #[test]
        fn names_chrome_on_android() {
            let agent = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36";
            assert_eq!(device_label(Some(agent)), "Chrome on Android");
        }

        #[test]
        fn names_safari_on_ios() {
            let agent = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1";
            assert_eq!(device_label(Some(agent)), "Safari on iOS");
        }

        #[test]
        fn names_safari_on_macos() {
            let agent = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Safari/605.1.15";
            assert_eq!(device_label(Some(agent)), "Safari on macOS");
        }

        #[test]
        fn missing_is_unknown() {
            assert_eq!(device_label(None), "Unknown device");
        }

        #[test]
        fn anything_else_is_kept_short() {
            let agent = "curl/8.0 ".repeat(20);
            assert_eq!(
                device_label(Some(&agent)).chars().count(),
                MAX_DEVICE_LABEL_CHARS
            );
        }
    }

    mod form {
        use super::*;

        #[test]
        fn sends_the_normalised_code() {
            let form = TwoFactorForm {
                code: "123 456".into(),
                remember: true,
            };
            assert_eq!(
                form.to_request("ch"),
                Ok(TwoFactorVerify {
                    challenge: "ch".into(),
                    code: "123456".into(),
                    remember: true
                })
            );
        }

        #[test]
        fn refuses_a_blank_code() {
            assert_eq!(
                TwoFactorForm::default().to_request("ch"),
                Err(CodeError::Missing)
            );
        }
    }

    mod messages_text {
        use crate::messages::{recovery_codes_left, recovery_codes_left_text, two_factor_status};

        #[test]
        fn codes_left_counts() {
            assert_eq!(recovery_codes_left_text(9), "9 recovery codes left");
        }

        #[test]
        fn one_code_left_is_singular() {
            assert_eq!(recovery_codes_left_text(1), "1 recovery code left");
        }

        #[test]
        fn none_left_says_so() {
            assert_eq!(recovery_codes_left_text(0), "No recovery codes left");
        }

        #[test]
        fn status_after_a_recovery_code() {
            assert_eq!(
                recovery_codes_left("alice", 9),
                "Signed in as alice with a recovery code. 9 recovery codes left."
            );
        }

        #[test]
        fn few_codes_left_nudges() {
            assert!(recovery_codes_left("alice", 2).contains("Make new ones in Settings"));
        }

        #[test]
        fn settings_status_when_on() {
            assert_eq!(two_factor_status(true, 10), "On · 10 recovery codes left");
        }

        #[test]
        fn settings_status_when_off() {
            assert_eq!(two_factor_status(false, 0), "Off");
        }
    }
}
