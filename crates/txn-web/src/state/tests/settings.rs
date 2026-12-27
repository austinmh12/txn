use super::*;

mod pie_slices {
    use txn_core::details::DEFAULT_PIE_SLICES;
    use txn_core::messages::SETTINGS_SAVED;

    use super::*;

    fn typed(text: &str) -> PieSlicesSetting {
        let mut setting = PieSlicesSetting::new(DEFAULT_PIE_SLICES);
        setting.set_text(text.to_owned());
        setting
    }

    #[test]
    fn starts_with_the_users_count() {
        assert_eq!(PieSlicesSetting::new(3).text, "3");
    }

    #[test]
    fn starts_without_an_error() {
        assert_eq!(PieSlicesSetting::new(3).error_text(), None);
    }

    #[test]
    fn invalid_text_shows_the_core_message() {
        assert_eq!(typed("9").error_text(), Some(PieSlicesError.to_string()));
    }

    #[test]
    fn invalid_text_is_kept_as_typed() {
        assert_eq!(typed("abc").text, "abc");
    }

    #[test]
    fn valid_text_clears_the_error() {
        let mut setting = typed("0");
        setting.set_text("4".into());
        assert_eq!(setting.error_text(), None);
    }

    #[test]
    fn a_new_valid_count_is_saved() {
        assert_eq!(pie_slices_commit("3", 5), PieSlicesCommit::Save(3));
    }

    #[test]
    fn the_same_count_is_not_saved_again() {
        assert_eq!(pie_slices_commit(" 5 ", 5), PieSlicesCommit::Unchanged);
    }

    #[test]
    fn a_refused_count_is_an_error() {
        assert_eq!(
            pie_slices_commit("0", 5),
            PieSlicesCommit::Invalid(PieSlicesError)
        );
    }

    #[test]
    fn saving_pie_slices_reports_the_count() {
        assert_eq!(
            save_message(&SettingsEdit::PieSlices(3)),
            "Pie charts show the top 3 categories or accounts"
        );
    }

    #[test]
    fn saving_anything_else_reports_saved() {
        assert_eq!(
            save_message(&SettingsEdit::StartPage(crate::state::pages::Page::Summary)),
            SETTINGS_SAVED
        );
    }
}

mod follow {
    use super::*;

    #[test]
    fn a_remote_count_replaces_the_input() {
        let mut input = PieSlicesSetting::new(5);
        assert!(input.follow(8, false));
        assert_eq!(input.text, "8");
    }

    #[test]
    fn a_remote_count_is_ignored_while_editing() {
        let mut input = PieSlicesSetting::new(5);
        input.set_text("12".into());
        assert!(!input.follow(8, true));
        assert_eq!(input.text, "12");
    }

    #[test]
    fn the_same_count_keeps_the_typed_text() {
        let mut input = PieSlicesSetting::new(5);
        input.set_text("05".into());
        assert!(!input.follow(5, false));
        assert_eq!(input.text, "05");
    }

    #[test]
    fn a_remote_count_clears_an_error() {
        let mut input = PieSlicesSetting::new(5);
        input.set_text("x".into());
        input.follow(8, false);
        assert_eq!(input.error_text(), None);
    }
}

mod upcoming_days {
    use txn_core::settings::UpcomingDaysError;

    use super::*;

    fn typed(text: &str) -> UpcomingDaysSetting {
        let mut setting = UpcomingDaysSetting::new(None);
        setting.set_text(text.to_owned());
        setting
    }

    #[test]
    fn starts_with_the_users_days() {
        assert_eq!(UpcomingDaysSetting::new(Some(30)).text, "30");
    }

    #[test]
    fn starts_blank_without_a_limit() {
        assert_eq!(UpcomingDaysSetting::new(None).text, "");
    }

    #[test]
    fn invalid_text_shows_the_core_message() {
        assert_eq!(
            typed("400").error_text(),
            Some(UpcomingDaysError.to_string())
        );
    }

    #[test]
    fn blank_text_is_accepted() {
        assert_eq!(typed("").error_text(), None);
    }

    #[test]
    fn new_days_are_saved() {
        assert_eq!(
            upcoming_days_commit("30", None),
            UpcomingDaysCommit::Save(Some(30))
        );
    }

    #[test]
    fn a_blank_box_saves_no_limit() {
        assert_eq!(
            upcoming_days_commit("", Some(30)),
            UpcomingDaysCommit::Save(None)
        );
    }

    #[test]
    fn the_same_days_are_not_saved_again() {
        assert_eq!(
            upcoming_days_commit(" 30 ", Some(30)),
            UpcomingDaysCommit::Unchanged
        );
    }

    #[test]
    fn refused_days_are_an_error() {
        assert_eq!(
            upcoming_days_commit("0", None),
            UpcomingDaysCommit::Invalid(UpcomingDaysError)
        );
    }

    #[test]
    fn saving_reports_the_days() {
        assert_eq!(
            save_message(&SettingsEdit::UpcomingDays(Some(30))),
            txn_core::messages::upcoming_days_set(Some(30))
        );
    }

    #[test]
    fn edited_sets_the_days() {
        let next = edited(
            UserSettings::default(),
            SettingsEdit::UpcomingDays(Some(14)),
        );
        assert_eq!(next.upcoming_days, Some(14));
    }

    #[test]
    fn remote_days_replace_the_input() {
        let mut input = UpcomingDaysSetting::new(None);
        assert!(input.follow(Some(7), false));
        assert_eq!(input.text, "7");
    }

    #[test]
    fn remote_days_are_ignored_while_editing() {
        let mut input = typed("12");
        assert!(!input.follow(Some(7), true));
        assert_eq!(input.text, "12");
    }

    #[test]
    fn the_same_days_keep_the_typed_text() {
        let mut input = UpcomingDaysSetting::new(Some(5));
        input.set_text("05".into());
        assert!(!input.follow(Some(5), false));
        assert_eq!(input.text, "05");
    }
}

mod amount_words {
    use txn_core::bulk::AmountWordsError;

    use super::*;

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|&w| w.to_owned()).collect()
    }

    fn typed(text: &str) -> AmountWordsSetting {
        let mut setting = AmountWordsSetting::new(&words(&["PayPal"]));
        setting.set_text(text.to_owned());
        setting
    }

    #[test]
    fn starts_with_the_words_comma_separated() {
        assert_eq!(
            AmountWordsSetting::new(&words(&["PayPal", "Venmo"])).text,
            "PayPal, Venmo"
        );
    }

    #[test]
    fn too_many_words_show_the_core_message() {
        let text = (0..21)
            .map(|i| format!("w{i}"))
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(
            typed(&text).error_text(),
            Some(AmountWordsError::TooMany.to_string())
        );
    }

    #[test]
    fn invalid_text_is_kept_as_typed() {
        let long = "x".repeat(41);
        assert_eq!(typed(&long).text, long);
    }

    #[test]
    fn valid_text_has_no_error() {
        assert_eq!(typed("Venmo, Square").error_text(), None);
    }

    #[test]
    fn commit_saves_changed_words() {
        assert_eq!(
            amount_words_commit("PayPal, Venmo", &words(&["PayPal"])),
            AmountWordsCommit::Save(words(&["PayPal", "Venmo"]))
        );
    }

    #[test]
    fn commit_of_blank_text_saves_an_empty_list() {
        assert_eq!(
            amount_words_commit(" ", &words(&["PayPal"])),
            AmountWordsCommit::Save(vec![])
        );
    }

    #[test]
    fn commit_of_the_saved_words_is_unchanged() {
        assert_eq!(
            amount_words_commit("paypal,", &words(&["paypal"])),
            AmountWordsCommit::Unchanged
        );
    }

    #[test]
    fn commit_of_too_many_words_is_invalid() {
        let text = (0..21)
            .map(|i| format!("w{i}"))
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(
            amount_words_commit(&text, &[]),
            AmountWordsCommit::Invalid(AmountWordsError::TooMany)
        );
    }

    #[test]
    fn saving_reports_the_words() {
        assert_eq!(
            save_message(&SettingsEdit::AmountWords(words(&["PayPal", "Venmo"]))),
            txn_core::messages::amount_words_set(&words(&["PayPal", "Venmo"]))
        );
    }

    #[test]
    fn edited_sets_the_words() {
        let next = edited(
            UserSettings::default(),
            SettingsEdit::AmountWords(words(&["Venmo"])),
        );
        assert_eq!(next.amount_words, words(&["Venmo"]));
    }

    #[test]
    fn a_remote_change_replaces_the_input() {
        let mut input = AmountWordsSetting::new(&words(&["PayPal"]));
        assert!(input.follow(&words(&["Venmo"]), false));
        assert_eq!(input.text, "Venmo");
    }

    #[test]
    fn a_remote_change_is_ignored_while_editing() {
        let mut input = AmountWordsSetting::new(&words(&["PayPal"]));
        input.set_text("Pay".into());
        assert!(!input.follow(&words(&["Venmo"]), true));
        assert_eq!(input.text, "Pay");
    }

    #[test]
    fn the_same_words_keep_the_typed_text() {
        let mut input = AmountWordsSetting::new(&words(&["PayPal"]));
        input.set_text("paypal,".into());
        assert!(!input.follow(&words(&["paypal"]), false));
        assert_eq!(input.text, "paypal,");
    }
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
    fn sets_the_pie_slices() {
        let next = edited(UserSettings::default(), SettingsEdit::PieSlices(3));
        assert_eq!(next.pie_slices, 3);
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
            start_page: StartPage::Repeats,
            ..UserSettings::default()
        };
        let next = edited(before, SettingsEdit::Theme(Theme::Light));
        assert_eq!(next.start_page, StartPage::Repeats);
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

mod folding {
    use txn_core::SummarySection;

    use super::*;

    #[test]
    fn folding_a_section_adds_it() {
        let next = edited(
            UserSettings::default(),
            SettingsEdit::Fold(SummarySection::Chart, true),
        );
        assert_eq!(next.folded, vec![SummarySection::Chart]);
    }

    #[test]
    fn unfolding_a_section_removes_it() {
        let folded = edited(
            UserSettings::default(),
            SettingsEdit::Fold(SummarySection::Year, true),
        );
        let next = edited(folded, SettingsEdit::Fold(SummarySection::Year, false));
        assert!(next.folded.is_empty());
    }

    #[test]
    fn folding_keeps_page_order() {
        let first = edited(
            UserSettings::default(),
            SettingsEdit::Fold(SummarySection::Year, true),
        );
        let next = edited(first, SettingsEdit::Fold(SummarySection::Balances, true));
        assert_eq!(
            next.folded,
            vec![SummarySection::Balances, SummarySection::Year]
        );
    }

    #[test]
    fn folding_saves_without_a_status_message() {
        assert!(saves_quietly(&SettingsEdit::Fold(
            SummarySection::Chart,
            true
        )));
    }

    #[test]
    fn other_edits_report_saved() {
        assert!(!saves_quietly(&SettingsEdit::PieSlices(3)));
    }

    #[test]
    fn hiding_the_checklist_is_saved() {
        let next = edited(UserSettings::default(), SettingsEdit::ChecklistHidden(true));
        assert!(next.checklist_hidden);
    }

    #[test]
    fn hiding_the_checklist_is_quiet() {
        assert!(saves_quietly(&SettingsEdit::ChecklistHidden(true)));
    }
}

mod track_new_accounts {
    use super::*;

    #[test]
    fn turning_it_off_is_saved() {
        let next = edited(
            UserSettings::default(),
            SettingsEdit::TrackNewAccounts(false),
        );
        assert!(!next.track_new_accounts);
    }

    #[test]
    fn turning_it_off_says_how_new_accounts_start() {
        assert_eq!(
            save_message(&SettingsEdit::TrackNewAccounts(false)),
            txn_core::messages::track_new_accounts_set(false)
        );
    }

    #[test]
    fn is_not_quiet() {
        assert!(!saves_quietly(&SettingsEdit::TrackNewAccounts(true)));
    }
}
