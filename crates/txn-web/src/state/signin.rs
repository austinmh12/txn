//! The sign-in page and which screen the app shows.
//!
//! The app opens on the sign-in page ([`Screen::SignIn`]). It asks for a
//! username and password only: the server is the one that served the page.
//! Its fields mirror [`SignInForm`] (whose `server` stays empty). On success
//! the browser holds a session cookie, the user's settings are loaded and
//! the app shows their start page ([`Screen::App`]). Signing out, or any
//! request answered 401 (the session ended), goes back to the sign-in page.
//!
//! An account with two-factor sign-in answers the password with a challenge:
//! the page then shows a second step ([`CodeStep`]) for the authentication
//! code and "Remember this device". The device token is an `HttpOnly`
//! cookie the server sets and reads, so the web never holds it.
//!
//! "Remember me" keeps the username (never the password) in browser storage
//! under [`SIGN_IN_STORAGE_KEY`] as JSON [`Remembered`].

use txn_core::api::{TwoFactorChallenge, TwoFactorVerify};
use txn_core::messages::{
    NOT_SIGNED_IN, SIGN_IN_AGAIN, SIGNED_OUT, SIGNING_IN, WRONG_CODE, recovery_codes_left,
    signed_in,
};
use txn_core::settings::UserSettings;
use txn_core::two_factor::{CodeError, TwoFactorForm};
use txn_core::{Credentials, Remembered, SignInError, SignInField, SignInFocus, SignInForm};

use super::api::ApiError;
use super::status::{Status, StatusKind};

/// Browser storage key holding the remembered username.
pub const SIGN_IN_STORAGE_KEY: &str = "txn-web.sign-in";

/// What the app shows: the sign-in page or the signed-in app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    /// The sign-in page, with a message from how it was reached.
    SignIn {
        /// "Signed out", "Not signed in", or nothing on first load.
        notice: Option<Status>,
    },
    /// The app, opening on the user's start page with `status` in the
    /// status line.
    App {
        /// The first status line message.
        status: Status,
        /// The signed-in user's name, as the server knows it.
        username: String,
        /// The user's settings, loaded from the server after signing in.
        settings: UserSettings,
    },
}

impl Default for Screen {
    fn default() -> Self {
        Self::SignIn { notice: None }
    }
}

impl Screen {
    /// The app after `username` signed in and their `settings` loaded. A
    /// message about an unfinished import restored from storage is added to
    /// the status line (which then takes that message's kind). After a
    /// recovery code (`recovery_codes_left` is `Some`) the status says how
    /// many are left.
    pub fn signed_in(
        username: &str,
        settings: UserSettings,
        restored: Option<Status>,
        recovery_codes_left: Option<u32>,
    ) -> Self {
        let signed = recovery_codes_left.map_or_else(
            || signed_in(username),
            |left| self::recovery_codes_left(username, left),
        );
        let status = match restored {
            Some(Status { kind, text }) => Status {
                kind,
                text: format!("{signed}. {text}"),
            },
            None => Status::success(signed),
        };
        Self::App {
            status,
            username: username.to_owned(),
            settings,
        }
    }

    /// Back to the sign-in page because the server no longer knows the
    /// session.
    pub fn session_lost() -> Self {
        Self::SignIn {
            notice: Some(Status {
                kind: StatusKind::Error,
                text: NOT_SIGNED_IN.to_owned(),
            }),
        }
    }

    /// The screen after `DELETE /api/session` answered `result`: the
    /// sign-in page, also when the session had already ended (401). Any
    /// other failure keeps the app open and gives the error to show.
    ///
    /// # Errors
    ///
    /// The status line message when signing out failed.
    pub fn after_sign_out(result: Result<(), &ApiError>) -> Result<Self, Status> {
        match result {
            Err(error) if !error.is_unauthorized() => Err(Status::error(error)),
            _ => Ok(Self::SignIn {
                notice: Some(Status::success(SIGNED_OUT)),
            }),
        }
    }
}

/// A change typed on the sign-in page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInEdit {
    /// Username.
    Username(String),
    /// Password.
    Password(String),
    /// "Remember me".
    Remember(bool),
}

/// A change typed in the code step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeEdit {
    /// The authentication code box.
    Code(String),
    /// "Remember this device for 30 days".
    Remember(bool),
}

/// The second sign-in step: the challenge being answered and the code box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeStep {
    challenge: TwoFactorChallenge,
    /// What is typed.
    pub form: TwoFactorForm,
    /// Why the code was refused before sending it.
    pub invalid: Option<CodeError>,
}

/// State of the sign-in page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInState {
    /// What is typed.
    pub form: SignInForm,
    /// Whether a sign-in request is in flight (the form is disabled).
    pub busy: bool,
    /// Why the form was refused, if it was.
    pub invalid: Option<SignInError>,
    /// Message above the Sign in button: progress, the server's error, or
    /// how the page was reached.
    pub notice: Option<Status>,
    /// The code step, while the server waits for a code.
    step: Option<CodeStep>,
}

impl SignInState {
    /// The page as it opens, filled from `remembered`. A server address
    /// remembered by an older version is ignored: the web always signs in
    /// to the server that served it.
    pub fn new(remembered: Option<Remembered>, notice: Option<Status>) -> Self {
        let mut form = SignInForm::new(remembered);
        form.server.clear();
        Self {
            form,
            busy: false,
            invalid: None,
            notice,
            step: None,
        }
    }

    /// The code step, or `None` on the password step.
    pub const fn code_step(&self) -> Option<&CodeStep> {
        self.step.as_ref()
    }

    /// The server asked for a code: shows the code step. The typed password
    /// is dropped; the username stays.
    pub fn challenged(&mut self, challenge: TwoFactorChallenge) {
        self.busy = false;
        self.notice = None;
        self.form.password.clear();
        self.step = Some(CodeStep {
            challenge,
            form: TwoFactorForm::default(),
            invalid: None,
        });
    }

    /// Applies a change typed in the code step and clears its validation
    /// error.
    pub fn edit_code(&mut self, edit: CodeEdit) {
        if let Some(step) = &mut self.step {
            match edit {
                CodeEdit::Code(code) => step.form.code = code,
                CodeEdit::Remember(remember) => step.form.remember = remember,
            }
            step.invalid = None;
        }
    }

    /// Checks the code. Gives the request to send and marks the page busy,
    /// or records why it was refused. `None` while a request is in flight or
    /// on the password step.
    pub fn submit_code(&mut self) -> Option<TwoFactorVerify> {
        if self.busy {
            return None;
        }
        let step = self.step.as_mut()?;
        match step.form.to_request(&step.challenge.challenge) {
            Ok(request) => {
                self.busy = true;
                step.invalid = None;
                self.notice = None;
                Some(request)
            }
            Err(error) => {
                step.invalid = Some(error);
                None
            }
        }
    }

    /// Records that the code request failed. A wrong code (401
    /// [`WRONG_CODE`]) keeps the step and clears the box; an expired
    /// challenge (401 [`SIGN_IN_AGAIN`]) returns to the password step. Other
    /// errors keep the step. None of these 401s is a lost session.
    pub fn code_failed(&mut self, error: &ApiError) {
        self.busy = false;
        self.notice = Some(Status::error(error));
        let message = match error {
            ApiError::Server {
                status: 401,
                message,
            } => message.as_str(),
            _ => return,
        };
        if message == SIGN_IN_AGAIN {
            self.step = None;
        } else if message == WRONG_CODE
            && let Some(step) = &mut self.step
        {
            step.form.code.clear();
        }
    }

    /// Returns from the code step to the password step. Ignored while a
    /// request is in flight.
    pub fn back(&mut self) {
        if !self.busy {
            self.step = None;
            self.notice = None;
        }
    }

    /// The validation message of the code box, if the code was refused.
    pub fn code_error_text(&self) -> Option<String> {
        self.step
            .as_ref()
            .and_then(|step| step.invalid)
            .map(|error| error.to_string())
    }

    /// Applies a typed change and clears any validation error.
    pub fn edit(&mut self, edit: SignInEdit) {
        match edit {
            SignInEdit::Username(username) => self.form.username = username,
            SignInEdit::Password(password) => self.form.password = password,
            SignInEdit::Remember(remember) => self.form.remember = remember,
        }
        self.invalid = None;
    }

    /// Checks the form. Gives the credentials to send and marks the page
    /// busy, or records why the form was refused. `None` while a sign-in
    /// is already in flight.
    pub fn submit(&mut self) -> Option<Credentials> {
        if self.busy {
            return None;
        }
        match self.form.credentials() {
            Ok(credentials) => {
                self.busy = true;
                self.invalid = None;
                self.notice = Some(Status::info(SIGNING_IN));
                Some(credentials)
            }
            Err(error) => {
                self.invalid = Some(error);
                self.notice = None;
                None
            }
        }
    }

    /// Records that the sign-in request failed with `error`.
    pub fn failed(&mut self, error: &ApiError) {
        self.busy = false;
        self.notice = Some(Status::error(error));
    }

    /// The field the cursor should start in: Password when the username is
    /// remembered, otherwise Username. The page has no Server field, so
    /// [`SignInForm::first_empty_field`] (which asks for the server first)
    /// is not used.
    pub fn first_focus(&self) -> SignInFocus {
        if self.form.username.trim().is_empty() {
            SignInFocus::Username
        } else {
            SignInFocus::Password
        }
    }

    /// Whether `field` should be highlighted.
    pub fn is_invalid(&self, field: SignInField) -> bool {
        self.invalid.is_some_and(|error| error.field() == field)
    }

    /// The validation message, if the form was refused.
    pub fn error_text(&self) -> Option<String> {
        self.invalid.map(|error| error.to_string())
    }
}

/// The JSON to store under [`SIGN_IN_STORAGE_KEY`] after signing in with
/// `form`, or `None` to remove what is stored ("Remember me" off).
pub fn remembered_json(form: &SignInForm) -> Option<String> {
    form.to_remember()
        .and_then(|remembered| serde_json::to_string(&remembered).ok())
}

/// The remembered username from storage; nothing stored or a damaged value
/// gives `None`.
pub fn parse_remembered(stored: Option<&str>) -> Option<Remembered> {
    serde_json::from_str(stored?).ok()
}

#[cfg(test)]
#[path = "tests/signin.rs"]
mod tests;
