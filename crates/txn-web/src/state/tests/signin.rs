use txn_core::api::TwoFactorChallenge;
use txn_core::messages::{
    BAD_LOGIN, CODE_INVALID, CODE_MISSING, MISSING_SECRET_KEY, NOT_SIGNED_IN, SIGN_IN_AGAIN,
    SIGNED_OUT, SIGNING_IN, WRONG_CODE, recovery_codes_left,
};
use txn_core::settings::{StartPage, UserSettings};
use txn_core::{Credentials, Remembered, SignInError, SignInField, SignInFocus};

use super::*;
use crate::state::api::ApiError;
use crate::state::status::{Status, StatusKind};

fn remembered() -> Remembered {
    Remembered {
        server: String::new(),
        username: "austin".into(),
    }
}

fn credentials() -> Credentials {
    Credentials {
        username: "austin".into(),
        password: "secret".into(),
    }
}

fn settings() -> UserSettings {
    UserSettings {
        start_page: StartPage::Repeats,
        ..UserSettings::default()
    }
}

/// A form filled in and ready to submit.
fn filled() -> SignInState {
    let mut state = SignInState::new(Some(remembered()), None);
    state.edit(SignInEdit::Password("secret".into()));
    state
}

mod new {
    use super::*;

    #[test]
    fn fills_in_the_remembered_username() {
        let state = SignInState::new(Some(remembered()), None);
        assert_eq!(state.form.username, "austin");
    }

    #[test]
    fn ignores_a_remembered_server() {
        let older = Remembered {
            server: "db.local".into(),
            username: "austin".into(),
        };
        assert_eq!(SignInState::new(Some(older), None).form.server, "");
    }

    #[test]
    fn ticks_remember_when_something_was_remembered() {
        assert!(SignInState::new(Some(remembered()), None).form.remember);
    }

    #[test]
    fn starts_blank_without_remembered_values() {
        assert_eq!(
            SignInState::new(None, None).form,
            txn_core::SignInForm::default()
        );
    }

    #[test]
    fn shows_the_notice_it_opens_with() {
        let state = SignInState::new(None, Some(Status::success(SIGNED_OUT)));
        assert_eq!(state.notice, Some(Status::success(SIGNED_OUT)));
    }

    #[test]
    fn is_not_busy() {
        assert!(!SignInState::new(None, None).busy);
    }
}

mod edit {
    use super::*;

    #[test]
    fn sets_each_field() {
        let mut state = SignInState::new(None, None);
        state.edit(SignInEdit::Username("u".into()));
        state.edit(SignInEdit::Password("p".into()));
        state.edit(SignInEdit::Remember(true));
        assert_eq!(
            state.form,
            txn_core::SignInForm {
                server: String::new(),
                username: "u".into(),
                password: "p".into(),
                remember: true,
            }
        );
    }

    #[test]
    fn clears_a_validation_error() {
        let mut state = SignInState::new(None, None);
        state.submit();
        state.edit(SignInEdit::Username("austin".into()));
        assert_eq!(state.invalid, None);
    }
}

mod submit {
    use super::*;

    #[test]
    fn gives_the_credentials() {
        assert_eq!(filled().submit(), Some(credentials()));
    }

    #[test]
    fn marks_the_form_busy() {
        let mut state = filled();
        state.submit();
        assert!(state.busy);
    }

    #[test]
    fn shows_signing_in() {
        let mut state = filled();
        state.submit();
        assert_eq!(state.notice, Some(Status::info(SIGNING_IN)));
    }

    #[test]
    fn refuses_while_already_signing_in() {
        let mut state = filled();
        state.submit();
        assert_eq!(state.submit(), None);
    }

    #[test]
    fn refuses_a_blank_username() {
        let mut state = SignInState::new(None, None);
        assert_eq!(state.submit(), None);
    }

    #[test]
    fn records_why_it_refused() {
        let mut state = SignInState::new(None, None);
        state.submit();
        assert_eq!(state.invalid, Some(SignInError::MissingUsername));
    }

    #[test]
    fn stays_idle_when_refused() {
        let mut state = SignInState::new(None, None);
        state.submit();
        assert!(!state.busy);
    }

    #[test]
    fn clears_an_earlier_notice_when_refused() {
        let mut state = SignInState::new(None, Some(Status::success(SIGNED_OUT)));
        state.submit();
        assert_eq!(state.notice, None);
    }
}

mod invalid_field {
    use super::*;

    #[test]
    fn highlights_the_field_with_the_error() {
        let mut state = SignInState::new(None, None);
        state.edit(SignInEdit::Username("austin".into()));
        state.submit();
        assert_eq!(
            (
                state.is_invalid(SignInField::Username),
                state.is_invalid(SignInField::Password)
            ),
            (false, true)
        );
    }

    #[test]
    fn error_text_is_the_validation_message() {
        let mut state = SignInState::new(None, None);
        state.submit();
        assert_eq!(
            state.error_text(),
            Some(SignInError::MissingUsername.to_string())
        );
    }
}

mod first_focus {
    use super::*;

    #[test]
    fn is_the_username_on_a_blank_form() {
        assert_eq!(
            SignInState::new(None, None).first_focus(),
            SignInFocus::Username
        );
    }

    #[test]
    fn is_the_password_when_the_username_is_remembered() {
        assert_eq!(
            SignInState::new(Some(remembered()), None).first_focus(),
            SignInFocus::Password
        );
    }

    #[test]
    fn is_the_username_when_only_spaces_are_remembered() {
        let blank = Remembered {
            server: String::new(),
            username: "  ".into(),
        };
        assert_eq!(
            SignInState::new(Some(blank), None).first_focus(),
            SignInFocus::Username
        );
    }
}

mod failed {
    use super::*;

    #[test]
    fn shows_the_server_message() {
        let mut state = filled();
        state.submit();
        state.failed(&ApiError::from_response(
            401,
            &format!(r#"{{"error":"{BAD_LOGIN}"}}"#),
        ));
        assert_eq!(
            state.notice,
            Some(Status {
                kind: StatusKind::Error,
                text: BAD_LOGIN.into()
            })
        );
    }

    #[test]
    fn allows_another_try() {
        let mut state = filled();
        state.submit();
        state.failed(&ApiError::Network("offline".into()));
        assert!(!state.busy);
    }

    #[test]
    fn keeps_what_was_typed() {
        let mut state = filled();
        state.submit();
        state.failed(&ApiError::Network("offline".into()));
        assert_eq!(state.form.password, "secret");
    }
}

mod remembered_storage {
    use super::*;

    #[test]
    fn stores_the_username_when_ticked() {
        let json = remembered_json(&filled().form).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&json).unwrap()["username"],
            "austin"
        );
    }

    #[test]
    fn stores_the_trimmed_username() {
        let mut state = filled();
        state.edit(SignInEdit::Username("  austin ".into()));
        let json = remembered_json(&state.form);
        assert_eq!(parse_remembered(json.as_deref()), Some(remembered()));
    }

    #[test]
    fn reads_what_older_versions_stored() {
        let older = r#"{"host":"db.local","username":"austin"}"#;
        assert_eq!(
            parse_remembered(Some(older)).map(|r| r.username),
            Some("austin".to_owned())
        );
    }

    #[test]
    fn never_stores_the_password() {
        let state = filled();
        let json = remembered_json(&state.form).unwrap();
        assert!(!json.contains("secret"), "{json}");
    }

    #[test]
    fn stores_nothing_when_unticked() {
        let mut state = filled();
        state.edit(SignInEdit::Remember(false));
        assert_eq!(remembered_json(&state.form), None);
    }

    #[test]
    fn parse_reads_what_was_stored() {
        let json = remembered_json(&filled().form);
        assert_eq!(parse_remembered(json.as_deref()), Some(remembered()));
    }

    #[test]
    fn parse_ignores_nothing_stored() {
        assert_eq!(parse_remembered(None), None);
    }

    #[test]
    fn parse_ignores_damaged_values() {
        assert_eq!(parse_remembered(Some("{not json")), None);
    }

    #[test]
    fn key_is_namespaced() {
        assert_eq!(SIGN_IN_STORAGE_KEY, "txn-web.sign-in");
    }
}

mod screen {
    use super::*;

    #[test]
    fn opens_on_the_sign_in_page() {
        assert_eq!(Screen::default(), Screen::SignIn { notice: None });
    }

    #[test]
    fn signing_in_shows_the_app_with_the_signed_in_message() {
        assert_eq!(
            Screen::signed_in("austin", settings(), None, None),
            Screen::App {
                status: Status::success("Signed in as austin"),
                username: "austin".into(),
                settings: settings(),
            }
        );
    }

    #[test]
    fn signing_in_mentions_a_restored_import() {
        let restored = Status::success("Restored your unfinished import");
        assert_eq!(
            Screen::signed_in("austin", settings(), Some(restored), None),
            Screen::App {
                status: Status::success("Signed in as austin. Restored your unfinished import"),
                username: "austin".into(),
                settings: settings(),
            }
        );
    }

    #[test]
    fn a_damaged_import_keeps_its_error_kind() {
        let damaged = Status {
            kind: StatusKind::Error,
            text: "bad draft".into(),
        };
        let Screen::App { status, .. } =
            Screen::signed_in("austin", settings(), Some(damaged), None)
        else {
            panic!("expected the app");
        };
        assert_eq!(status.kind, StatusKind::Error);
    }

    #[test]
    fn session_lost_returns_to_sign_in_saying_so() {
        assert_eq!(
            Screen::session_lost(),
            Screen::SignIn {
                notice: Some(Status {
                    kind: StatusKind::Error,
                    text: NOT_SIGNED_IN.into()
                })
            }
        );
    }

    #[test]
    fn signing_out_returns_to_sign_in_saying_so() {
        assert_eq!(
            Screen::after_sign_out(Ok(())),
            Ok(Screen::SignIn {
                notice: Some(Status::success(SIGNED_OUT))
            })
        );
    }

    #[test]
    fn signing_out_of_an_expired_session_still_signs_out() {
        let expired = ApiError::from_response(401, "");
        assert_eq!(
            Screen::after_sign_out(Err(&expired)),
            Ok(Screen::SignIn {
                notice: Some(Status::success(SIGNED_OUT))
            })
        );
    }

    #[test]
    fn a_failed_sign_out_stays_signed_in_with_the_error() {
        let offline = ApiError::Network("offline".into());
        assert_eq!(
            Screen::after_sign_out(Err(&offline)),
            Err(Status::error(&offline))
        );
    }
}

/// A form that got a challenge and is waiting for the code.
fn challenged() -> SignInState {
    let mut state = filled();
    state.submit();
    state.challenged(TwoFactorChallenge {
        challenge: "abc".into(),
    });
    state
}

fn server_error(status: u16, message: &str) -> ApiError {
    ApiError::Server {
        status,
        message: message.into(),
    }
}

mod challenged {
    use super::*;

    #[test]
    fn shows_the_code_step() {
        assert!(challenged().code_step().is_some());
    }

    #[test]
    fn starts_on_the_password_step() {
        assert!(filled().code_step().is_none());
    }

    #[test]
    fn is_no_longer_busy_and_has_no_notice() {
        let state = challenged();
        assert!(!state.busy);
        assert_eq!(state.notice, None);
    }

    #[test]
    fn forgets_the_typed_password() {
        assert_eq!(challenged().form.password, "");
    }

    #[test]
    fn keeps_the_username() {
        assert_eq!(challenged().form.username, "austin");
    }
}

mod submit_code {
    use super::*;

    #[test]
    fn gives_the_request_with_the_challenge_and_normalised_code() {
        let mut state = challenged();
        state.edit_code(CodeEdit::Code("123 456".into()));
        state.edit_code(CodeEdit::Remember(true));
        let request = state.submit_code().unwrap();
        assert_eq!(
            (request.challenge, request.code, request.remember),
            ("abc".to_owned(), "123456".to_owned(), true)
        );
    }

    #[test]
    fn marks_the_page_busy() {
        let mut state = challenged();
        state.edit_code(CodeEdit::Code("123456".into()));
        state.submit_code();
        assert!(state.busy);
    }

    #[test]
    fn refuses_an_empty_code() {
        assert_eq!(challenged().submit_code(), None);
    }

    #[test]
    fn says_why_an_empty_code_was_refused() {
        let mut state = challenged();
        state.submit_code();
        assert_eq!(state.code_error_text(), Some(CODE_MISSING.to_owned()));
    }

    #[test]
    fn says_why_a_malformed_code_was_refused() {
        let mut state = challenged();
        state.edit_code(CodeEdit::Code("12".into()));
        state.submit_code();
        assert_eq!(state.code_error_text(), Some(CODE_INVALID.to_owned()));
    }

    #[test]
    fn editing_clears_the_refusal() {
        let mut state = challenged();
        state.submit_code();
        state.edit_code(CodeEdit::Code("1".into()));
        assert_eq!(state.code_error_text(), None);
    }

    #[test]
    fn refuses_while_in_flight() {
        let mut state = challenged();
        state.edit_code(CodeEdit::Code("123456".into()));
        state.submit_code();
        assert_eq!(state.submit_code(), None);
    }

    #[test]
    fn does_nothing_on_the_password_step() {
        assert_eq!(filled().submit_code(), None);
    }
}

mod code_failed {
    use super::*;

    fn failing(error: &ApiError) -> SignInState {
        let mut state = challenged();
        state.edit_code(CodeEdit::Code("123456".into()));
        state.submit_code();
        state.code_failed(error);
        state
    }

    #[test]
    fn a_wrong_code_keeps_the_step() {
        assert!(
            failing(&server_error(401, WRONG_CODE))
                .code_step()
                .is_some()
        );
    }

    #[test]
    fn a_wrong_code_clears_the_code() {
        let state = failing(&server_error(401, WRONG_CODE));
        assert_eq!(state.code_step().unwrap().form.code, "");
    }

    #[test]
    fn a_wrong_code_keeps_remember_ticked() {
        let mut state = challenged();
        state.edit_code(CodeEdit::Remember(true));
        state.edit_code(CodeEdit::Code("123456".into()));
        state.submit_code();
        state.code_failed(&server_error(401, WRONG_CODE));
        assert!(state.code_step().unwrap().form.remember);
    }

    #[test]
    fn a_wrong_code_shows_the_error_and_stops_being_busy() {
        let state = failing(&server_error(401, WRONG_CODE));
        assert_eq!(
            (state.busy, state.notice),
            (false, Some(Status::error(&WRONG_CODE)))
        );
    }

    #[test]
    fn sign_in_again_returns_to_the_password_step() {
        assert!(
            failing(&server_error(401, SIGN_IN_AGAIN))
                .code_step()
                .is_none()
        );
    }

    #[test]
    fn sign_in_again_shows_its_message_and_keeps_the_username() {
        let state = failing(&server_error(401, SIGN_IN_AGAIN));
        assert_eq!(
            (state.form.username.as_str(), state.notice),
            ("austin", Some(Status::error(&SIGN_IN_AGAIN)))
        );
    }

    #[test]
    fn a_limit_error_keeps_the_step_and_shows_its_text() {
        let state = failing(&server_error(429, "Too many sign-ins"));
        assert_eq!(
            (state.code_step().is_some(), state.notice),
            (true, Some(Status::error(&"Too many sign-ins")))
        );
    }

    #[test]
    fn a_missing_key_keeps_the_step() {
        let state = failing(&server_error(503, MISSING_SECRET_KEY));
        assert_eq!(state.notice, Some(Status::error(&MISSING_SECRET_KEY)));
    }
}

mod back {
    use super::*;

    #[test]
    fn returns_to_the_password_step() {
        let mut state = challenged();
        state.back();
        assert!(state.code_step().is_none());
    }

    #[test]
    fn clears_the_notice_and_keeps_the_username() {
        let mut state = challenged();
        state.notice = Some(Status::error(&WRONG_CODE));
        state.back();
        assert_eq!(
            (state.notice, state.form.username.as_str()),
            (None, "austin")
        );
    }

    #[test]
    fn is_ignored_while_in_flight() {
        let mut state = challenged();
        state.edit_code(CodeEdit::Code("123456".into()));
        state.submit_code();
        state.back();
        assert!(state.code_step().is_some());
    }

    #[test]
    fn a_new_password_step_can_sign_in_again() {
        let mut state = challenged();
        state.back();
        state.edit(SignInEdit::Password("secret".into()));
        assert_eq!(state.submit(), Some(credentials()));
    }
}

mod signed_in_with_a_recovery_code {
    use super::*;

    #[test]
    fn says_how_many_codes_are_left() {
        let Screen::App { status, .. } = Screen::signed_in("austin", settings(), None, Some(8))
        else {
            panic!("expected the app");
        };
        assert_eq!(status, Status::success(recovery_codes_left("austin", 8)));
    }
}
