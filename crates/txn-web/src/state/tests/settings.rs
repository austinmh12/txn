use super::*;

#[test]
fn prompt_warns_it_is_permanent() {
    assert!(reset_prompt().contains("cannot be undone"));
}

#[test]
fn prompt_names_what_is_deleted() {
    assert!(reset_prompt().contains("all transactions, bills, categories and accounts"));
}

#[test]
fn prompt_says_built_in_categories_are_kept() {
    assert!(reset_prompt().contains("\"Other\" and \"Start\" categories are kept"));
}

mod edited {
    use txn_core::colors::{ColorRole, Rgb};
    use txn_core::settings::{StartPage, Theme as Setting, UserSettings};

    use super::*;
    use crate::state::pages::Page;
    use crate::state::theme::Theme;

    #[test]
    fn sets_the_theme() {
        let next = edited(UserSettings::default(), SettingsEdit::Theme(Theme::Dark));
        assert_eq!(next.theme, Setting::Dark);
    }

    #[test]
    fn sets_the_start_page() {
        let next = edited(
            UserSettings::default(),
            SettingsEdit::StartPage(Page::Lookahead),
        );
        assert_eq!(next.start_page, StartPage::Lookahead);
    }

    #[test]
    fn sets_the_sync_minutes() {
        let next = edited(UserSettings::default(), SettingsEdit::SyncMinutes(5));
        assert_eq!(next.sync_minutes, 5);
    }

    #[test]
    fn sets_a_colour() {
        let green = Rgb::from_u32(0x00b7_e1cd);
        let next = edited(
            UserSettings::default(),
            SettingsEdit::Color(ColorRole::Good, Some(green)),
        );
        assert_eq!(next.colors.get(ColorRole::Good), Some(green));
    }

    #[test]
    fn resets_a_colour() {
        let green = Rgb::from_u32(0x00b7_e1cd);
        let custom = edited(
            UserSettings::default(),
            SettingsEdit::Color(ColorRole::Good, Some(green)),
        );
        let next = edited(custom, SettingsEdit::Color(ColorRole::Good, None));
        assert_eq!(next.colors.get(ColorRole::Good), None);
    }

    #[test]
    fn keeps_the_other_settings() {
        let before = UserSettings {
            start_page: StartPage::Bills,
            ..UserSettings::default()
        };
        let next = edited(before, SettingsEdit::Theme(Theme::Light));
        assert_eq!(next.start_page, StartPage::Bills);
    }
}

mod appearance_cache {
    use txn_core::colors::{ColorRole, Rgb};
    use txn_core::settings::{Theme as Setting, UserSettings};

    use super::*;
    use crate::state::colors::{COLORS_STORAGE_KEY, parse_palette};
    use crate::state::theme::THEME_STORAGE_KEY;

    fn custom() -> UserSettings {
        let mut settings = UserSettings {
            theme: Setting::Dark,
            ..UserSettings::default()
        };
        settings
            .colors
            .set(ColorRole::Bad, Some(Rgb::from_u32(0x00ff_0000)));
        settings
    }

    #[test]
    fn stores_the_theme_value_for_the_pre_paint_script() {
        let cache = appearance_cache(&custom());
        assert_eq!(cache[0], (THEME_STORAGE_KEY, "dark".to_owned()));
    }

    #[test]
    fn stores_the_colours_as_palette_json() {
        let cache = appearance_cache(&custom());
        assert_eq!(
            (cache[1].0, parse_palette(Some(&cache[1].1))),
            (COLORS_STORAGE_KEY, custom().colors)
        );
    }
}

mod legacy_storage {
    use super::*;

    #[test]
    fn forgets_the_old_device_settings_and_shared_draft() {
        assert_eq!(
            LEGACY_STORAGE_KEYS,
            [
                "txn-web.start-page",
                "txn-web.sync-minutes",
                "txn-web.import-draft"
            ]
        );
    }
}

mod password {
    use txn_core::PasswordError;
    use txn_core::api::PasswordChange;
    use txn_core::messages::{BAD_LOGIN, NOT_SIGNED_IN, PASSWORD_CHANGED};

    use super::*;
    use crate::state::api::ApiError;
    use crate::state::status::Status;

    fn typed(current: &str, new: &str, confirm: &str) -> PasswordForm {
        let mut form = PasswordForm::default();
        form.edit(PasswordEdit::Current(current.into()));
        form.edit(PasswordEdit::New(new.into()));
        form.edit(PasswordEdit::Confirm(confirm.into()));
        form
    }

    fn valid() -> PasswordForm {
        typed("password123", "longer-secret", "longer-secret")
    }

    fn submitted() -> PasswordForm {
        let mut form = valid();
        form.submit();
        form
    }

    fn server_error(status: u16, message: &str) -> ApiError {
        ApiError::Server {
            status,
            message: message.into(),
        }
    }

    #[test]
    fn submit_gives_the_change() {
        assert_eq!(
            valid().submit(),
            Some(PasswordChange {
                current: "password123".into(),
                new: "longer-secret".into(),
            })
        );
    }

    #[test]
    fn submit_marks_the_form_busy() {
        assert!(submitted().busy);
    }

    #[test]
    fn submit_refuses_while_busy() {
        assert_eq!(submitted().submit(), None);
    }

    #[test]
    fn submit_refuses_a_short_password() {
        let mut form = typed("password123", "short", "short");
        assert_eq!(form.submit(), None);
    }

    #[test]
    fn a_short_password_highlights_new() {
        let mut form = typed("password123", "short", "short");
        form.submit();
        assert_eq!(
            (
                form.is_invalid(PasswordField::New),
                form.is_invalid(PasswordField::Confirm)
            ),
            (true, false)
        );
    }

    #[test]
    fn a_mismatch_is_refused() {
        let mut form = typed("password123", "longer-secret", "longer-secreT");
        form.submit();
        assert_eq!(form.invalid, Some(PasswordError::Mismatch));
    }

    #[test]
    fn a_mismatch_is_on_the_confirm_field() {
        let mut form = typed("password123", "longer-secret", "other-secret");
        form.submit();
        assert!(form.is_invalid(PasswordField::Confirm));
    }

    #[test]
    fn error_text_is_the_validation_message() {
        let mut form = typed("password123", "short", "short");
        form.submit();
        assert_eq!(form.error_text(), Some(PasswordError::TooShort.to_string()));
    }

    #[test]
    fn editing_clears_the_validation_error() {
        let mut form = typed("password123", "short", "short");
        form.submit();
        form.edit(PasswordEdit::New("longer".into()));
        assert_eq!(form.invalid, None);
    }

    #[test]
    fn success_says_the_password_changed() {
        assert_eq!(
            submitted().finished(Ok(())),
            PasswordOutcome::Changed(Status::success(PASSWORD_CHANGED))
        );
    }

    #[test]
    fn success_clears_the_form() {
        let mut form = submitted();
        form.finished(Ok(()));
        assert_eq!(form, PasswordForm::default());
    }

    #[test]
    fn a_wrong_current_password_is_only_an_error() {
        let wrong = server_error(401, BAD_LOGIN);
        assert_eq!(
            submitted().finished(Err(&wrong)),
            PasswordOutcome::Failed(Status::error(&wrong))
        );
    }

    #[test]
    fn a_failure_allows_another_try() {
        let mut form = submitted();
        form.finished(Err(&server_error(401, BAD_LOGIN)));
        assert!(!form.busy);
    }

    #[test]
    fn a_failure_keeps_what_was_typed() {
        let mut form = submitted();
        form.finished(Err(&server_error(422, "too short")));
        assert_eq!(form.new, "longer-secret");
    }

    #[test]
    fn a_lost_session_returns_to_sign_in() {
        assert_eq!(
            submitted().finished(Err(&server_error(401, NOT_SIGNED_IN))),
            PasswordOutcome::SessionLost
        );
    }

    #[test]
    fn debug_hides_the_passwords() {
        let shown = format!("{:?}", valid());
        assert!(
            !shown.contains("password123") && !shown.contains("longer-secret"),
            "{shown}"
        );
    }
}
