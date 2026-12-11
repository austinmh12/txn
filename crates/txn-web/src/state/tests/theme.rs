use super::*;

mod theme {
    use super::*;

    #[test]
    fn default_is_system() {
        assert_eq!(Theme::default(), Theme::System);
    }

    #[test]
    fn options_are_light_dark_system() {
        let labels: Vec<&str> = Theme::ALL.iter().map(|theme| theme.label()).collect();
        assert_eq!(labels, ["Light", "Dark", "System"]);
    }

    #[test]
    fn values_are_lower_case_names() {
        let values: Vec<&str> = Theme::ALL.iter().map(|theme| theme.value()).collect();
        assert_eq!(values, ["light", "dark", "system"]);
    }

    #[test]
    fn parse_round_trips_every_value() {
        let parsed: Vec<Theme> = Theme::ALL
            .iter()
            .map(|theme| Theme::parse(Some(theme.value())))
            .collect();
        assert_eq!(parsed, Theme::ALL);
    }

    #[test]
    fn parse_of_nothing_is_system() {
        assert_eq!(Theme::parse(None), Theme::System);
    }

    #[test]
    fn parse_of_unknown_value_is_system() {
        assert_eq!(Theme::parse(Some("purple")), Theme::System);
    }

    #[test]
    fn storage_key_is_namespaced() {
        assert_eq!(THEME_STORAGE_KEY, "txn-web.theme");
    }
}

mod user_setting {
    use txn_core::settings::Theme as Setting;

    use super::*;

    #[test]
    fn reads_each_setting() {
        let themes = [Setting::Light, Setting::Dark, Setting::System].map(Theme::from);
        assert_eq!(themes, [Theme::Light, Theme::Dark, Theme::System]);
    }

    #[test]
    fn round_trips_each_theme() {
        let back = Theme::ALL.map(|theme| Theme::from(Setting::from(theme)));
        assert_eq!(back, Theme::ALL);
    }
}

mod series_palette_css {
    use super::*;

    #[test]
    fn light_rule_lists_every_slot() {
        assert!(series_palette_css().starts_with(
            ":root { --series-0: #2a78d6; --series-1: #eb6834; --series-2: #1baf7a; \
             --series-3: #eda100; --series-4: #e87ba4; --series-5: #008300; \
             --series-6: #6250d6; --series-7: #e34948; }\n"
        ));
    }

    #[test]
    fn dark_choice_uses_dark_palette() {
        assert!(
            series_palette_css()
                .contains(":root[data-theme=\"dark\"] { --series-0: #3987e5; --series-1: #d95926;")
        );
    }

    #[test]
    fn system_choice_follows_colour_scheme() {
        assert!(series_palette_css().contains(
            "@media (prefers-color-scheme: dark) { :root:not([data-theme=\"light\"]) \
             { --series-0: #3987e5;"
        ));
    }
}

mod is_dark {
    use super::*;

    #[test]
    fn dark_choice_is_dark_whatever_the_browser_prefers() {
        assert!(Theme::Dark.is_dark(false));
    }

    #[test]
    fn light_choice_is_light_whatever_the_browser_prefers() {
        assert!(!Theme::Light.is_dark(true));
    }

    #[test]
    fn system_choice_follows_browser_dark_preference() {
        assert!(Theme::System.is_dark(true));
    }

    #[test]
    fn system_choice_follows_browser_light_preference() {
        assert!(!Theme::System.is_dark(false));
    }
}
