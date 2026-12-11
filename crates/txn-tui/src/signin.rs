//! Sign-in screen state, shown before the main [`App`](crate::app::App) and
//! again after signing out.
//!
//! Like the pages, key handling is pure: [`SignInScreen::handle_key`] edits
//! the [`SignInForm`] and returns a [`SignInAction`] for the event loop,
//! which connects with [`txn_core::Store::sign_in`] and reports a failure
//! back through [`SignInScreen::failed`].

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use txn_core::{
    ConnectError, Credentials, Remembered, SignInField, SignInFocus, SignInForm, messages,
};

use crate::app::Status;
use crate::text::{edit_text, is_plain};

/// What the event loop should do after a key on the sign-in screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInAction {
    /// Connect with these credentials ([`messages::SIGNING_IN`] is already
    /// in the status line, so draw once before connecting).
    Submit(Credentials),
    /// Leave the application.
    Quit,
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
        }
    }

    /// The screen after signing out: like [`SignInScreen::new`], saying
    /// [`messages::SIGNED_OUT`].
    pub fn signed_out(remembered: Option<Remembered>) -> Self {
        Self {
            status: Some(Status::info(messages::SIGNED_OUT)),
            ..Self::new(remembered)
        }
    }

    /// Handles a key: Tab/↓ and Shift+Tab/↑ move between fields, typing
    /// edits the focused text field (Backspace, Ctrl+U clears), Space ticks
    /// or unticks "Remember me", Enter signs in from any field and Esc or
    /// Ctrl+C quits.
    pub fn handle_key(&mut self, key: &KeyEvent) -> Option<SignInAction> {
        if key.kind == KeyEventKind::Release {
            return None;
        }
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return Some(SignInAction::Quit);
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

    /// Shows why signing in failed and moves the cursor to the field to fix.
    pub fn failed(&mut self, error: &ConnectError) {
        self.status = Some(Status::error(error.to_string()));
        match error {
            ConnectError::BadLogin => {
                self.invalid = None;
                self.focus = SignInFocus::Password;
            }
            ConnectError::Unreachable { .. } => {
                self.invalid = Some(SignInField::Host);
                self.focus = SignInFocus::Host;
            }
            ConnectError::CreateDatabase(_) | ConnectError::Store(_) => self.invalid = None,
        }
    }

    /// Whether `field` is drawn as needing a fix.
    pub fn is_invalid(&self, field: SignInFocus) -> bool {
        matches!(
            (self.invalid, field),
            (Some(SignInField::Host), SignInFocus::Host)
                | (Some(SignInField::Username), SignInFocus::Username)
        )
    }

    fn submit(&mut self) -> Option<SignInAction> {
        match self.form.submit() {
            Ok(credentials) => {
                self.invalid = None;
                self.status = Some(Status::info(messages::SIGNING_IN));
                Some(SignInAction::Submit(credentials))
            }
            Err(error) => {
                self.status = Some(Status::error(error.to_string()));
                self.invalid = Some(error.field());
                self.focus = match error.field() {
                    SignInField::Host => SignInFocus::Host,
                    SignInField::Username => SignInFocus::Username,
                };
                None
            }
        }
    }

    /// Types into the focused text field; editing a field marked invalid
    /// clears the mark.
    fn edit(&mut self, key: &KeyEvent) {
        let (text, field) = match self.focus {
            SignInFocus::Host => (&mut self.form.host, Some(SignInField::Host)),
            SignInFocus::Username => (&mut self.form.username, Some(SignInField::Username)),
            SignInFocus::Password => (&mut self.form.password, None),
            SignInFocus::Remember => return,
        };
        if edit_text(text, key) && field.is_some() && self.invalid == field {
            self.invalid = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{ch, ctrl, key};

    fn remembered() -> Remembered {
        Remembered {
            host: "db.local".into(),
            username: "me".into(),
        }
    }

    fn typed(screen: &mut SignInScreen, text: &str) {
        for c in text.chars() {
            screen.handle_key(&ch(c));
        }
    }

    /// A blank screen with `host`, `username` and `password` typed, focus
    /// back on the server field.
    fn filled(host: &str, username: &str, password: &str) -> SignInScreen {
        let mut screen = SignInScreen::new(None);
        typed(&mut screen, host);
        screen.handle_key(&key(KeyCode::Tab));
        typed(&mut screen, username);
        screen.handle_key(&key(KeyCode::Tab));
        typed(&mut screen, password);
        screen.focus = SignInFocus::Host;
        screen
    }

    fn credentials() -> Credentials {
        Credentials {
            host: "db.local".into(),
            username: "me".into(),
            password: "pw".into(),
        }
    }

    mod opening {
        use super::*;

        #[test]
        fn blank_screen_starts_on_the_server() {
            assert_eq!(SignInScreen::new(None).focus, SignInFocus::Host);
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
                    screen.form.host.as_str(),
                    screen.form.username.as_str(),
                    screen.form.remember
                ),
                ("db.local", "me", true)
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
                SignInScreen::signed_out(Some(remembered())).form.host,
                "db.local"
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
            assert_eq!(screen.focus, SignInFocus::Host);
        }
    }

    mod typing {
        use super::*;

        #[test]
        fn fills_the_server() {
            let mut screen = SignInScreen::new(None);
            typed(&mut screen, "localhost");
            assert_eq!(screen.form.host, "localhost");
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
            assert_eq!(screen.form.host, "db");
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
            assert_eq!(
                screen.handle_key(&key(KeyCode::Enter)),
                Some(SignInAction::Submit(credentials()))
            );
        }

        #[test]
        fn enter_signs_in_from_remember_me() {
            let mut screen = filled("db.local", "me", "pw");
            screen.focus = SignInFocus::Remember;
            assert_eq!(
                screen.handle_key(&key(KeyCode::Enter)),
                Some(SignInAction::Submit(credentials()))
            );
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
                Some(Status::error(
                    txn_core::SignInError::MissingHost.to_string()
                ))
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
            assert!(screen.is_invalid(SignInFocus::Host));
        }

        #[test]
        fn password_is_never_marked() {
            let mut screen = filled("", "me", "pw");
            screen.handle_key(&key(KeyCode::Enter));
            assert!(!screen.is_invalid(SignInFocus::Password));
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
        fn shows_the_connect_error() {
            let mut screen = SignInScreen::new(Some(remembered()));
            screen.failed(&ConnectError::BadLogin);
            assert_eq!(
                screen.status,
                Some(Status::error(ConnectError::BadLogin.to_string()))
            );
        }

        #[test]
        fn bad_login_focuses_the_password() {
            let mut screen = filled("db", "me", "pw");
            screen.failed(&ConnectError::BadLogin);
            assert_eq!(screen.focus, SignInFocus::Password);
        }

        #[test]
        fn unreachable_marks_the_server() {
            let mut screen = SignInScreen::new(Some(remembered()));
            screen.failed(&ConnectError::Unreachable {
                host: "db.local".into(),
            });
            assert_eq!(
                (screen.invalid, screen.focus),
                (Some(SignInField::Host), SignInFocus::Host)
            );
        }
    }
}
