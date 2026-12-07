use super::*;

const MINT: Rgb = Rgb::from_u32(0x00b7_e1cd);
const MAROON: Rgb = Rgb::from_u32(0x006e_2b2b);

/// `(name, value)` pairs, with `None` for a removed property.
fn pairs(properties: &[StyleProperty]) -> Vec<(&str, Option<&str>)> {
    properties
        .iter()
        .map(|property| (property.name, property.value.as_deref()))
        .collect()
}

mod storage {
    use super::*;

    #[test]
    fn storage_key_is_namespaced() {
        assert_eq!(COLORS_STORAGE_KEY, "txn-web.colors");
    }

    #[test]
    fn parse_of_nothing_is_default() {
        assert_eq!(parse_palette(None), Palette::default());
    }

    #[test]
    fn parse_of_corrupt_json_is_default() {
        assert_eq!(parse_palette(Some("{not json")), Palette::default());
    }

    #[test]
    fn parse_of_bad_colour_is_default() {
        assert_eq!(
            parse_palette(Some(r#"{"good":"green"}"#)),
            Palette::default()
        );
    }

    #[test]
    fn parse_reads_set_roles() {
        assert_eq!(
            parse_palette(Some(r##"{"bad":"#6e2b2b"}"##)),
            Palette {
                bad: Some(MAROON),
                ..Palette::default()
            }
        );
    }

    #[test]
    fn json_omits_unset_roles() {
        let palette = Palette {
            good: Some(MINT),
            ..Palette::default()
        };
        assert_eq!(palette_json(&palette), r##"{"good":"#b7e1cd"}"##);
    }

    #[test]
    fn json_round_trips() {
        let palette = Palette {
            accent: Some(MAROON),
            neutral: Some(MINT),
            ..Palette::default()
        };
        assert_eq!(parse_palette(Some(&palette_json(&palette))), palette);
    }
}

mod defaults {
    use super::*;

    #[test]
    fn css_variables_match_style_css() {
        let names: Vec<&str> = ColorRole::ALL.into_iter().map(css_variable).collect();
        assert_eq!(names, ["--accent", "--pos", "--flat", "--neg"]);
    }

    #[test]
    fn light_defaults_come_from_core() {
        assert!(
            ColorRole::ALL
                .into_iter()
                .all(|role| theme_default(role, false) == role.light_default())
        );
    }

    #[test]
    fn dark_defaults_match_style_css() {
        let dark: Vec<String> = ColorRole::ALL
            .into_iter()
            .map(|role| theme_default(role, true).to_string())
            .collect();
        assert_eq!(dark, ["#8ab4f8", "#1f4d37", "#5a4a14", "#6e2b2b"]);
    }

    #[test]
    fn picker_shows_override_when_set() {
        let palette = Palette {
            good: Some(MAROON),
            ..Palette::default()
        };
        assert_eq!(picker_value(&palette, ColorRole::Good, false), "#6e2b2b");
    }

    #[test]
    fn picker_shows_theme_default_when_unset() {
        assert_eq!(
            picker_value(&Palette::default(), ColorRole::Bad, true),
            "#6e2b2b"
        );
    }
}

mod text {
    use super::*;

    #[test]
    fn dark_text_on_light_colour() {
        assert_eq!(text_on(MINT).to_string(), "#202124");
    }

    #[test]
    fn light_text_on_dark_colour() {
        assert_eq!(text_on(MAROON).to_string(), "#e8eaed");
    }
}

mod properties {
    use super::*;

    #[test]
    fn good_override_sets_colour_and_text() {
        assert_eq!(
            pairs(&role_properties(ColorRole::Good, Some(MINT))),
            [("--pos", Some("#b7e1cd")), ("--pos-text", Some("#202124"))]
        );
    }

    #[test]
    fn neutral_override_uses_flat_variables() {
        assert_eq!(
            pairs(&role_properties(ColorRole::Neutral, Some(MAROON))),
            [
                ("--flat", Some("#6e2b2b")),
                ("--flat-text", Some("#e8eaed"))
            ]
        );
    }

    #[test]
    fn bad_reset_removes_its_variables() {
        assert_eq!(
            pairs(&role_properties(ColorRole::Bad, None)),
            [("--neg", None), ("--neg-text", None)]
        );
    }

    #[test]
    fn dark_accent_override_keeps_link_text_on_light_pages_only() {
        assert_eq!(
            pairs(&role_properties(ColorRole::Accent, Some(MAROON))),
            [
                ("--accent", Some("#6e2b2b")),
                (
                    "--accent-hover",
                    Some("color-mix(in srgb, #6e2b2b 85%, var(--text))")
                ),
                ("--on-accent", Some("#e8eaed")),
                ("--accent-text-light", Some("#6e2b2b")),
                ("--accent-text-dark", Some("var(--text)")),
            ]
        );
    }

    #[test]
    fn light_accent_override_keeps_link_text_on_dark_pages_only() {
        assert_eq!(
            pairs(&role_properties(ColorRole::Accent, Some(MINT))),
            [
                ("--accent", Some("#b7e1cd")),
                (
                    "--accent-hover",
                    Some("color-mix(in srgb, #b7e1cd 85%, var(--text))")
                ),
                ("--on-accent", Some("#202124")),
                ("--accent-text-light", Some("var(--text)")),
                ("--accent-text-dark", Some("#b7e1cd")),
            ]
        );
    }

    #[test]
    fn accent_reset_removes_every_accent_variable() {
        assert!(
            role_properties(ColorRole::Accent, None)
                .iter()
                .all(|property| property.value.is_none())
        );
    }

    #[test]
    fn palette_covers_every_role() {
        let names: Vec<&str> = palette_properties(&Palette::default())
            .iter()
            .map(|property| property.name)
            .collect();
        assert_eq!(
            names,
            [
                "--accent",
                "--accent-hover",
                "--on-accent",
                "--accent-text-light",
                "--accent-text-dark",
                "--pos",
                "--pos-text",
                "--flat",
                "--flat-text",
                "--neg",
                "--neg-text"
            ]
        );
    }
}
