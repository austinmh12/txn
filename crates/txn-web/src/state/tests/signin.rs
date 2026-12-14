use txn_core::messages::{BAD_LOGIN, NOT_SIGNED_IN, SIGNED_OUT, SIGNING_IN};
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
            Screen::signed_in("austin", settings(), None),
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
            Screen::signed_in("austin", settings(), Some(restored)),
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
        let Screen::App { status, .. } = Screen::signed_in("austin", settings(), Some(damaged))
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
