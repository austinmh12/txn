//! The sign-in page and which screen the app shows.
//!
//! The app opens on the sign-in page ([`Screen::SignIn`]). It asks for a
//! username and password only: the server is the one that served the page.
//! Its fields mirror [`SignInForm`] (whose `server` stays empty). On success
//! the browser holds a session cookie, the user's settings are loaded and
//! the app shows their start page ([`Screen::App`]). Signing out, or any
//! request answered 401 (the session ended), goes back to the sign-in page.
//!
//! "Remember me" keeps the username (never the password) in browser storage
//! under [`SIGN_IN_STORAGE_KEY`] as JSON [`Remembered`].

use txn_core::messages::{NOT_SIGNED_IN, SIGNED_OUT, SIGNING_IN, signed_in};
use txn_core::settings::UserSettings;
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
    /// the status line (which then takes that message's kind).
    pub fn signed_in(username: &str, settings: UserSettings, restored: Option<Status>) -> Self {
        let signed = signed_in(username);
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
        }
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
