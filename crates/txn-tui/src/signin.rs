//! Sign-in screen state, shown before the main [`App`](crate::app::App) and
//! again after signing out.
//!
//! Like the pages, key handling is pure: [`SignInScreen::handle_key`] edits
//! the [`SignInForm`] and returns a [`SignInAction`] for the event loop,
//! which signs in with [`txn_client::Client::sign_in`] and reports a failure
//! back through [`SignInScreen::failed`]. A user with two-factor sign-in
//! gets a second step ([`SignInStep::Code`]) asking for the authentication
//! code; its keys return [`SignInAction::Verify`] or [`SignInAction::Back`].

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use txn_client::ClientError;
use txn_core::two_factor::{TwoFactorForm, parse_code};
use txn_core::{
    Credentials, Remembered, ServerUrl, SignInError, SignInField, SignInFocus, SignInForm, messages,
};

use crate::app::Status;
use crate::text::{edit_text, is_plain};

/// What the event loop should do after a key on the sign-in screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInAction {
    /// Sign in to `server` ([`messages::SIGNING_IN`] is already in the
    /// status line, so draw once before connecting).
    Submit {
        /// The server's checked address.
        server: ServerUrl,
        /// Username and password.
        credentials: Credentials,
    },
    /// Answer the two-factor challenge with `code` (checked and normalised
    /// by [`parse_code`]), remembering this device when `remember`
    /// ([`messages::SIGNING_IN`] is in the status line).
    Verify {
        /// A 6-digit code or a recovery code.
        code: String,
        /// "Remember this device for 30 days".
        remember: bool,
    },
    /// Esc on the code step: drop the challenge; the screen is on the
    /// password step again.
    Back,
    /// Leave the application.
    Quit,
}

/// Which step of signing in the screen shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SignInStep {
    /// Server, username and password.
    #[default]
    Password,
    /// The authentication code of a user with two-factor sign-in.
    Code,
}

/// The input of the code step with the cursor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CodeFocus {
    /// The code box.
    #[default]
    Code,
    /// "Remember this device for 30 days".
    Remember,
}

/// State of the sign-in screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInScreen {
    /// The values typed so far.
    pub form: SignInForm,
    /// The field with the cursor.
    pub focus: SignInFocus,
    /// The field a validation error or failed sign-in is about, drawn in red.
    pub invalid: Option<SignInField>,
    /// Last message: signing in, signed out or why signing in failed.
    pub status: Option<Status>,
    /// Password step or code step.
    pub step: SignInStep,
    /// The code step's code and tick box (`Debug` hides the code).
    pub code: TwoFactorForm,
    /// The code step's input with the cursor.
    pub code_focus: CodeFocus,
}

impl SignInScreen {
    /// The screen as it opens: filled from `remembered`, with the cursor in
    /// the first field still to fill in.
    pub fn new(remembered: Option<Remembered>) -> Self {
        let form = SignInForm::new(remembered);
        Self {
            focus: form.first_empty_field(),
            form,
            invalid: None,
            status: None,
            step: SignInStep::Password,
            code: TwoFactorForm::default(),
            code_focus: CodeFocus::Code,
        }
    }

    /// Moves to the code step: the password was right and the user has
    /// two-factor sign-in.
    pub fn asks_for_code(&mut self) {
        self.step = SignInStep::Code;
        self.code = TwoFactorForm::default();
        self.code_focus = CodeFocus::Code;
        self.invalid = None;
        self.status = None;
    }

    /// The screen after signing out: like [`SignInScreen::new`], saying
    /// [`messages::SIGNED_OUT`].
    pub fn signed_out(remembered: Option<Remembered>) -> Self {
        Self {
            status: Some(Status::info(messages::SIGNED_OUT)),
            ..Self::new(remembered)
        }
    }

    /// The screen after the server ended the session (signed out elsewhere,
    /// expired or the password was changed): like [`SignInScreen::new`],
    /// saying [`messages::NOT_SIGNED_IN`].
    pub fn session_ended(remembered: Option<Remembered>) -> Self {
        Self {
            status: Some(Status::error(messages::NOT_SIGNED_IN)),
            ..Self::new(remembered)
        }
    }

    /// Handles a key: Tab/↓ and Shift+Tab/↑ move between fields, typing
    /// edits the focused text field (Backspace, Ctrl+U clears), Space ticks
    /// or unticks "Remember me", Enter signs in from any field and Esc or
    /// Ctrl+C quits.
    ///
    /// On the code step typing edits the code, Space ticks "Remember this
    /// device", Tab or ↑↓ switch between the two, Enter signs in and Esc
    /// goes back to the password step.
    pub fn handle_key(&mut self, key: &KeyEvent) -> Option<SignInAction> {
        if key.kind == KeyEventKind::Release {
            return None;
        }
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return Some(SignInAction::Quit);
        }
        if self.step == SignInStep::Code {
            return self.handle_code_key(key);
        }
        match key.code {
            KeyCode::Esc => return Some(SignInAction::Quit),
            KeyCode::Enter => return self.submit(),
            KeyCode::Tab | KeyCode::Down => self.focus = self.focus.next(),
            KeyCode::BackTab | KeyCode::Up => self.focus = self.focus.previous(),
            KeyCode::Char(' ') if self.focus == SignInFocus::Remember && is_plain(key) => {
                self.form.remember = !self.form.remember;
            }
            _ => self.edit(key),
        }
        None
    }

    /// The keys of the code step.
    fn handle_code_key(&mut self, key: &KeyEvent) -> Option<SignInAction> {
        match key.code {
            KeyCode::Esc => {
                self.back_to_password();
                self.status = None;
                return Some(SignInAction::Back);
            }
            KeyCode::Enter => return self.verify(),
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Up | KeyCode::Down => {
                self.code_focus = match self.code_focus {
                    CodeFocus::Code => CodeFocus::Remember,
                    CodeFocus::Remember => CodeFocus::Code,
                };
            }
            KeyCode::Char(' ') if self.code_focus == CodeFocus::Remember && is_plain(key) => {
                self.code.remember = !self.code.remember;
            }
            _ if self.code_focus == CodeFocus::Code => {
                edit_text(&mut self.code.code, key);
            }
            _ => {}
        }
        None
    }

    /// Checks the typed code; an unusable one is reported and nothing sent.
    fn verify(&mut self) -> Option<SignInAction> {
        match parse_code(&self.code.code) {
            Ok(code) => {
                self.status = Some(Status::info(messages::SIGNING_IN));
                Some(SignInAction::Verify {
                    code: code.as_str().to_owned(),
                    remember: self.code.remember,
                })
            }
            Err(error) => {
                self.status = Some(Status::error(error.to_string()));
                self.code_focus = CodeFocus::Code;
                None
            }
        }
    }

    /// Leaves the code step with the cursor in the password.
    fn back_to_password(&mut self) {
        self.step = SignInStep::Password;
        self.code = TwoFactorForm::default();
        self.focus = SignInFocus::Password;
        self.form.password.clear();
    }

    /// Shows why signing in failed and moves the cursor to the field to fix.
    /// On the code step a wrong code is cleared (the step stays), and a
    /// challenge that ran out goes back to the password step.
    pub fn failed(&mut self, error: &ClientError) {
        self.status = Some(Status::error(error.to_string()));
        if self.step == SignInStep::Code {
            match error {
                ClientError::WrongCode => {
                    self.code.code.clear();
                    self.code_focus = CodeFocus::Code;
                }
                ClientError::SignInAgain => self.back_to_password(),
                _ => {}
            }
            return;
        }
        match error {
            ClientError::BadLogin => {
                self.invalid = None;
                self.focus = SignInFocus::Password;
            }
            ClientError::Unreachable { .. } => {
                self.invalid = Some(SignInField::Server);
                self.focus = SignInFocus::Server;
            }
            ClientError::Unauthorized
            | ClientError::WrongCode
            | ClientError::SignInAgain
            | ClientError::TwoFactorRequired
            | ClientError::Server { .. }
            | ClientError::Encode(_)
            | ClientError::Decode(_) => self.invalid = None,
        }
    }

    /// Whether `field` is drawn as needing a fix.
    pub fn is_invalid(&self, field: SignInFocus) -> bool {
        self.invalid
            .is_some_and(|invalid| focus_of(invalid) == field)
    }

    fn submit(&mut self) -> Option<SignInAction> {
        match self.checked() {
            Ok((server, credentials)) => {
                self.invalid = None;
                self.status = Some(Status::info(messages::SIGNING_IN));
                Some(SignInAction::Submit {
                    server,
                    credentials,
                })
            }
            Err(error) => {
                self.status = Some(Status::error(error.to_string()));
                self.invalid = Some(error.field());
                self.focus = focus_of(error.field());
                None
            }
        }
    }

    /// The server address, then the username and password, checked in the
    /// order the fields are shown.
    fn checked(&self) -> Result<(ServerUrl, Credentials), SignInError> {
        Ok((self.form.server_url()?, self.form.credentials()?))
    }

    /// Types into the focused text field; editing a field marked invalid
    /// clears the mark.
    fn edit(&mut self, key: &KeyEvent) {
        let (text, field) = match self.focus {
            SignInFocus::Server => (&mut self.form.server, SignInField::Server),
            SignInFocus::Username => (&mut self.form.username, SignInField::Username),
            SignInFocus::Password => (&mut self.form.password, SignInField::Password),
            SignInFocus::Remember => return,
        };
        if edit_text(text, key) && self.invalid == Some(field) {
            self.invalid = None;
        }
    }
}

/// The input a field error is about.
const fn focus_of(field: SignInField) -> SignInFocus {
    match field {
        SignInField::Server => SignInFocus::Server,
        SignInField::Username => SignInFocus::Username,
        SignInField::Password => SignInFocus::Password,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{ch, ctrl, key};

    fn remembered() -> Remembered {
        Remembered {
            server: "http://db.local:3000".into(),
            username: "me".into(),
        }
    }

    fn typed(screen: &mut SignInScreen, text: &str) {
        for c in text.chars() {
            screen.handle_key(&ch(c));
        }
    }

    /// A blank screen with `server`, `username` and `password` typed, focus
    /// back on the server field.
    fn filled(server: &str, username: &str, password: &str) -> SignInScreen {
        let mut screen = SignInScreen::new(None);
        typed(&mut screen, server);
        screen.handle_key(&key(KeyCode::Tab));
        typed(&mut screen, username);
        screen.handle_key(&key(KeyCode::Tab));
        typed(&mut screen, password);
        screen.focus = SignInFocus::Server;
        screen
    }

    /// What signing in with `filled("db.local", "me", "pw")` submits.
    fn submitted() -> SignInAction {
        SignInAction::Submit {
            server: ServerUrl::parse("https://db.local").unwrap(),
            credentials: Credentials {
                username: "me".into(),
                password: "pw".into(),
            },
        }
    }

    mod opening {
        use super::*;

        #[test]
        fn blank_screen_starts_on_the_server() {
            assert_eq!(SignInScreen::new(None).focus, SignInFocus::Server);
        }

        #[test]
        fn remembered_screen_starts_on_the_password() {
            assert_eq!(
                SignInScreen::new(Some(remembered())).focus,
                SignInFocus::Password
            );
        }

        #[test]
        fn remembered_values_are_filled_in() {
            let screen = SignInScreen::new(Some(remembered()));
            assert_eq!(
                (
                    screen.form.server.as_str(),
                    screen.form.username.as_str(),
                    screen.form.remember
                ),
                ("http://db.local:3000", "me", true)
            );
        }

        #[test]
        fn opens_without_a_message() {
            assert_eq!(SignInScreen::new(None).status, None);
        }

        #[test]
        fn after_sign_out_says_signed_out() {
            assert_eq!(
                SignInScreen::signed_out(Some(remembered())).status,
                Some(Status::info(messages::SIGNED_OUT))
            );
        }

        #[test]
        fn after_sign_out_keeps_remembered_values() {
            assert_eq!(
                SignInScreen::signed_out(Some(remembered())).form.server,
                "http://db.local:3000"
            );
        }

        #[test]
        fn after_the_session_ended_says_not_signed_in() {
            assert_eq!(
                SignInScreen::session_ended(Some(remembered())).status,
                Some(Status::error(messages::NOT_SIGNED_IN))
            );
        }

        #[test]
        fn after_the_session_ended_asks_for_the_password() {
            assert_eq!(
                SignInScreen::session_ended(Some(remembered())).focus,
                SignInFocus::Password
            );
        }
    }

    mod moving {
        use super::*;

        #[test]
        fn tab_moves_to_the_next_field() {
            let mut screen = SignInScreen::new(None);
            screen.handle_key(&key(KeyCode::Tab));
            assert_eq!(screen.focus, SignInFocus::Username);
        }

        #[test]
        fn down_moves_to_the_next_field() {
            let mut screen = SignInScreen::new(None);
            screen.handle_key(&key(KeyCode::Down));
            assert_eq!(screen.focus, SignInFocus::Username);
        }

        #[test]
        fn shift_tab_moves_back_and_wraps() {
            let mut screen = SignInScreen::new(None);
            screen.handle_key(&key(KeyCode::BackTab));
            assert_eq!(screen.focus, SignInFocus::Remember);
        }

        #[test]
        fn up_moves_back() {
            let mut screen = SignInScreen::new(Some(remembered()));
            screen.handle_key(&key(KeyCode::Up));
            assert_eq!(screen.focus, SignInFocus::Username);
        }

        #[test]
        fn key_release_is_ignored() {
            let mut screen = SignInScreen::new(None);
            let mut release = key(KeyCode::Tab);
            release.kind = KeyEventKind::Release;
            screen.handle_key(&release);
            assert_eq!(screen.focus, SignInFocus::Server);
        }
    }

    mod typing {
        use super::*;

        #[test]
        fn fills_the_server() {
            let mut screen = SignInScreen::new(None);
            typed(&mut screen, "localhost");
            assert_eq!(screen.form.server, "localhost");
        }

        #[test]
        fn fills_the_password_with_spaces() {
            let mut screen = SignInScreen::new(Some(remembered()));
            typed(&mut screen, "a b");
            assert_eq!(screen.form.password, "a b");
        }

        #[test]
        fn q_is_typed_not_quitting() {
            let mut screen = SignInScreen::new(None);
            assert_eq!(screen.handle_key(&ch('q')), None);
        }

        #[test]
        fn backspace_deletes() {
            let mut screen = SignInScreen::new(None);
            typed(&mut screen, "dbx");
            screen.handle_key(&key(KeyCode::Backspace));
            assert_eq!(screen.form.server, "db");
        }

        #[test]
        fn ctrl_u_clears() {
            let mut screen = SignInScreen::new(Some(remembered()));
            screen.focus = SignInFocus::Username;
            screen.handle_key(&ctrl('u'));
            assert_eq!(screen.form.username, "");
        }

        #[test]
        fn space_ticks_remember_me() {
            let mut screen = SignInScreen::new(None);
            screen.focus = SignInFocus::Remember;
            screen.handle_key(&ch(' '));
            assert!(screen.form.remember);
        }

        #[test]
        fn space_unticks_remember_me() {
            let mut screen = SignInScreen::new(Some(remembered()));
            screen.focus = SignInFocus::Remember;
            screen.handle_key(&ch(' '));
            assert!(!screen.form.remember);
        }

        #[test]
        fn letters_on_remember_me_do_nothing() {
            let mut screen = SignInScreen::new(None);
            screen.focus = SignInFocus::Remember;
            screen.handle_key(&ch('x'));
            assert_eq!(screen.form, SignInForm::default());
        }
    }

    mod submitting {
        use super::*;

        #[test]
        fn enter_signs_in_with_the_typed_values() {
            let mut screen = filled("db.local", "me", "pw");
            assert_eq!(screen.handle_key(&key(KeyCode::Enter)), Some(submitted()));
        }

        #[test]
        fn enter_signs_in_from_remember_me() {
            let mut screen = filled("db.local", "me", "pw");
            screen.focus = SignInFocus::Remember;
            assert_eq!(screen.handle_key(&key(KeyCode::Enter)), Some(submitted()));
        }

        #[test]
        fn says_signing_in() {
            let mut screen = filled("db.local", "me", "pw");
            screen.handle_key(&key(KeyCode::Enter));
            assert_eq!(screen.status, Some(Status::info(messages::SIGNING_IN)));
        }

        #[test]
        fn blank_server_is_refused() {
            let mut screen = filled("", "me", "pw");
            assert_eq!(screen.handle_key(&key(KeyCode::Enter)), None);
        }

        #[test]
        fn blank_server_is_explained() {
            let mut screen = filled("", "me", "pw");
            screen.handle_key(&key(KeyCode::Enter));
            assert_eq!(
                screen.status,
                Some(Status::error(SignInError::MissingServer.to_string()))
            );
        }

        #[test]
        fn blank_username_is_marked_and_focused() {
            let mut screen = filled("db", "", "pw");
            screen.focus = SignInFocus::Password;
            screen.handle_key(&key(KeyCode::Enter));
            assert_eq!(
                (screen.invalid, screen.focus),
                (Some(SignInField::Username), SignInFocus::Username)
            );
        }

        #[test]
        fn fixing_the_marked_field_clears_the_mark() {
            let mut screen = filled("db", "", "pw");
            screen.handle_key(&key(KeyCode::Enter));
            typed(&mut screen, "me");
            assert_eq!(screen.invalid, None);
        }

        #[test]
        fn typing_elsewhere_keeps_the_mark() {
            let mut screen = filled("db", "", "pw");
            screen.handle_key(&key(KeyCode::Enter));
            screen.focus = SignInFocus::Password;
            typed(&mut screen, "x");
            assert_eq!(screen.invalid, Some(SignInField::Username));
        }

        #[test]
        fn marked_field_is_invalid() {
            let mut screen = filled("", "me", "pw");
            screen.handle_key(&key(KeyCode::Enter));
            assert!(screen.is_invalid(SignInFocus::Server));
        }

        #[test]
        fn other_fields_are_not_marked() {
            let mut screen = filled("", "me", "pw");
            screen.handle_key(&key(KeyCode::Enter));
            assert!(!screen.is_invalid(SignInFocus::Password));
        }

        #[test]
        fn invalid_server_is_marked_and_focused() {
            let mut screen = filled("db/path", "me", "pw");
            screen.focus = SignInFocus::Password;
            screen.handle_key(&key(KeyCode::Enter));
            assert_eq!(
                (screen.invalid, screen.focus),
                (Some(SignInField::Server), SignInFocus::Server)
            );
        }

        #[test]
        fn invalid_server_is_explained() {
            let mut screen = filled("db/path", "me", "pw");
            screen.handle_key(&key(KeyCode::Enter));
            assert_eq!(
                screen.status,
                Some(Status::error(SignInError::InvalidServer.to_string()))
            );
        }

        #[test]
        fn blank_password_is_marked_and_focused() {
            let mut screen = filled("db", "me", "");
            screen.handle_key(&key(KeyCode::Enter));
            assert_eq!(
                (screen.invalid, screen.focus),
                (Some(SignInField::Password), SignInFocus::Password)
            );
        }

        #[test]
        fn server_is_normalised() {
            let mut screen = filled("localhost:3000/", "me", "pw");
            let Some(SignInAction::Submit { server, .. }) = screen.handle_key(&key(KeyCode::Enter))
            else {
                panic!("not submitted");
            };
            assert_eq!(server.as_str(), "http://localhost:3000");
        }
    }

    mod quitting {
        use super::*;

        #[test]
        fn esc_quits() {
            assert_eq!(
                SignInScreen::new(None).handle_key(&key(KeyCode::Esc)),
                Some(SignInAction::Quit)
            );
        }

        #[test]
        fn ctrl_c_quits() {
            assert_eq!(
                SignInScreen::new(None).handle_key(&ctrl('c')),
                Some(SignInAction::Quit)
            );
        }
    }

    mod failing {
        use super::*;

        #[test]
        fn shows_the_client_error() {
            let mut screen = SignInScreen::new(Some(remembered()));
            screen.failed(&ClientError::BadLogin);
            assert_eq!(screen.status, Some(Status::error(messages::BAD_LOGIN)));
        }

        #[test]
        fn bad_login_focuses_the_password() {
            let mut screen = filled("db", "me", "pw");
            screen.failed(&ClientError::BadLogin);
            assert_eq!(screen.focus, SignInFocus::Password);
        }

        #[test]
        fn unreachable_marks_the_server() {
            let mut screen = SignInScreen::new(Some(remembered()));
            screen.failed(&ClientError::Unreachable {
                server: "https://db.local".into(),
                reason: "refused".into(),
            });
            assert_eq!(
                (screen.invalid, screen.focus),
                (Some(SignInField::Server), SignInFocus::Server)
            );
        }

        #[test]
        fn server_error_marks_nothing() {
            let mut screen = filled("", "me", "pw");
            screen.handle_key(&key(KeyCode::Enter));
            screen.failed(&ClientError::Server {
                status: 500,
                message: "boom".into(),
            });
            assert_eq!(
                (screen.invalid, screen.status),
                (None, Some(Status::error("boom")))
            );
        }
    }

    mod code_step {
        use super::*;

        fn asking() -> SignInScreen {
            let mut screen = filled("db.local", "me", "pw");
            screen.asks_for_code();
            screen
        }

        fn with_code(text: &str) -> SignInScreen {
            let mut screen = asking();
            typed(&mut screen, text);
            screen
        }

        #[test]
        fn asking_moves_to_the_code_step_without_a_message() {
            let mut screen = filled("db.local", "me", "pw");
            screen.status = Some(Status::info(messages::SIGNING_IN));
            screen.asks_for_code();
            assert_eq!((screen.step, screen.status), (SignInStep::Code, None));
        }

        #[test]
        fn typing_fills_the_code_not_the_password() {
            let screen = with_code("123456");
            assert_eq!(
                (screen.code.code.as_str(), screen.form.password.as_str()),
                ("123456", "pw")
            );
        }

        #[test]
        fn q_is_typed_not_quitting() {
            assert_eq!(asking().handle_key(&ch('q')), None);
        }

        #[test]
        fn enter_verifies_the_normalised_code() {
            let mut screen = with_code("123 456");
            assert_eq!(
                screen.handle_key(&key(KeyCode::Enter)),
                Some(SignInAction::Verify {
                    code: "123456".into(),
                    remember: false
                })
            );
        }

        #[test]
        fn enter_verifies_a_recovery_code() {
            let mut screen = with_code("ABCD-EFGH-JK");
            assert_eq!(
                screen.handle_key(&key(KeyCode::Enter)),
                Some(SignInAction::Verify {
                    code: "abcdefghjk".into(),
                    remember: false
                })
            );
        }

        #[test]
        fn enter_says_signing_in() {
            let mut screen = with_code("123456");
            screen.handle_key(&key(KeyCode::Enter));
            assert_eq!(screen.status, Some(Status::info(messages::SIGNING_IN)));
        }

        #[test]
        fn blank_code_is_refused_with_the_core_text() {
            let mut screen = asking();
            let action = screen.handle_key(&key(KeyCode::Enter));
            assert_eq!(
                (action, screen.status),
                (None, Some(Status::error(messages::CODE_MISSING)))
            );
        }

        #[test]
        fn unusable_code_is_refused_with_the_core_text() {
            let mut screen = with_code("12");
            screen.handle_key(&key(KeyCode::Enter));
            assert_eq!(screen.status, Some(Status::error(messages::CODE_INVALID)));
        }

        #[test]
        fn space_ticks_remember_this_device() {
            let mut screen = with_code("123456");
            screen.handle_key(&key(KeyCode::Tab));
            screen.handle_key(&ch(' '));
            assert_eq!(
                screen.handle_key(&key(KeyCode::Enter)),
                Some(SignInAction::Verify {
                    code: "123456".into(),
                    remember: true
                })
            );
        }

        #[test]
        fn space_in_the_code_box_is_typed() {
            assert_eq!(with_code("12 3").code.code, "12 3");
        }

        #[test]
        fn tab_switches_between_the_code_and_the_tick_box() {
            let mut screen = asking();
            screen.handle_key(&key(KeyCode::Tab));
            assert_eq!(screen.code_focus, CodeFocus::Remember);
        }

        #[test]
        fn letters_on_the_tick_box_do_nothing() {
            let mut screen = asking();
            screen.handle_key(&key(KeyCode::Down));
            screen.handle_key(&ch('x'));
            assert_eq!(screen.code.code, "");
        }

        #[test]
        fn esc_goes_back_to_the_password_step() {
            let mut screen = with_code("123456");
            let action = screen.handle_key(&key(KeyCode::Esc));
            assert_eq!(
                (action, screen.step, screen.focus),
                (
                    Some(SignInAction::Back),
                    SignInStep::Password,
                    SignInFocus::Password
                )
            );
        }

        #[test]
        fn going_back_keeps_the_username_and_drops_the_password_and_code() {
            let mut screen = with_code("123456");
            screen.handle_key(&key(KeyCode::Esc));
            assert_eq!(
                (
                    screen.form.username.as_str(),
                    screen.form.password.as_str(),
                    screen.code.code.as_str()
                ),
                ("me", "", "")
            );
        }

        #[test]
        fn ctrl_c_quits() {
            assert_eq!(asking().handle_key(&ctrl('c')), Some(SignInAction::Quit));
        }

        #[test]
        fn wrong_code_keeps_the_step_and_clears_the_code() {
            let mut screen = with_code("123456");
            screen.failed(&ClientError::WrongCode);
            assert_eq!(
                (screen.step, screen.code.code.as_str(), screen.status),
                (
                    SignInStep::Code,
                    "",
                    Some(Status::error(ClientError::WrongCode.to_string()))
                )
            );
        }

        #[test]
        fn wrong_code_keeps_the_tick_box() {
            let mut screen = with_code("123456");
            screen.code.remember = true;
            screen.failed(&ClientError::WrongCode);
            assert!(screen.code.remember);
        }

        #[test]
        fn sign_in_again_returns_to_the_password_step_with_the_message() {
            let mut screen = with_code("123456");
            screen.failed(&ClientError::SignInAgain);
            assert_eq!(
                (screen.step, screen.focus, screen.status),
                (
                    SignInStep::Password,
                    SignInFocus::Password,
                    Some(Status::error(ClientError::SignInAgain.to_string()))
                )
            );
        }

        #[test]
        fn other_errors_keep_the_code_step() {
            let mut screen = with_code("123456");
            screen.failed(&ClientError::Server {
                status: 429,
                message: "slow down".into(),
            });
            assert_eq!(
                (screen.step, screen.code.code.as_str()),
                (SignInStep::Code, "123456")
            );
        }

        #[test]
        fn debug_hides_the_code() {
            assert!(!format!("{:?}", with_code("123456")).contains("123456"));
        }
    }
}
