//! The user's colours (Settings page) as gpui colours.
//!
//! The active [`Palette`] lives in a gpui [`Global`] so the style helpers can
//! colour money and balance cells with it. Good, Neutral and Bad replace the
//! sheet's green, yellow and red cell backgrounds; Accent overrides the
//! theme's primary colours. Everything here except the [`App`] helpers is a
//! plain function so it can be unit tested without a window.

use gpui_kit::component::{Colorize as _, Theme};
use gpui_kit::{App, Global, Hsla, Rgba, rgb};
use txn_core::Tone;
use txn_core::colors::{ColorRole, Palette, Rgb};

use crate::ui::style::SHEET_TEXT;

/// Text drawn on a dark custom colour.
pub const LIGHT_TEXT: u32 = 0x00ff_ffff;

/// How much darker a pressed accent button is than the accent.
const ACTIVE_DARKEN: f32 = 0.15;
/// Opacity of a hovered accent button, as the default theme does.
const HOVER_OPACITY: f32 = 0.9;

/// The palette in use, stored as a gpui global.
#[derive(Debug, Clone, Copy, Default)]
struct ActivePalette(Palette);

impl Global for ActivePalette {}

/// Background and text colour of a toned cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellColors {
    /// Cell background.
    pub background: Rgb,
    /// Text drawn on it.
    pub text: Rgb,
}

/// The colours of a cell in `role`: the user's colour, else the sheet
/// colour, with text that reads on it.
pub fn cell_colors(palette: &Palette, role: ColorRole) -> CellColors {
    let background = palette.resolve(role, role.light_default());
    CellColors {
        background,
        text: text_on(background),
    }
}

/// Dark sheet text on light colours, white text on dark ones.
pub fn text_on(background: Rgb) -> Rgb {
    Rgb::from_u32(if background.is_light() {
        SHEET_TEXT
    } else {
        LIGHT_TEXT
    })
}

/// Good text on a light window (dark green).
const GOOD_TEXT_LIGHT: u32 = 0x0018_8038;
/// Good text on a dark window (light green).
const GOOD_TEXT_DARK: u32 = 0x0081_c995;
/// Bad text on a light window (dark red).
const BAD_TEXT_LIGHT: u32 = 0x00c5_221f;
/// Bad text on a dark window (light red).
const BAD_TEXT_DARK: u32 = 0x00f2_8b82;

/// The colour of text meaning `role` on a light or `dark` window, or `None`
/// for Neutral (draw it in the normal text colour). The user's colour is
/// used when it reads on that window (dark on light, light on dark);
/// otherwise, and when unset, a built-in green or red that does. The sheet
/// defaults are pale fills, too light to be text.
pub fn role_text(palette: &Palette, role: ColorRole, dark: bool) -> Option<Rgb> {
    let (light_text, dark_text) = match role {
        ColorRole::Good => (GOOD_TEXT_LIGHT, GOOD_TEXT_DARK),
        ColorRole::Bad => (BAD_TEXT_LIGHT, BAD_TEXT_DARK),
        ColorRole::Neutral | ColorRole::Accent => return None,
    };
    let own = palette.get(role).filter(|color| color.is_light() == dark);
    Some(own.unwrap_or_else(|| Rgb::from_u32(if dark { dark_text } else { light_text })))
}

/// The role colouring a money cell: good when positive, bad when negative,
/// none for zero.
pub const fn tone_role(tone: Tone) -> Option<ColorRole> {
    match tone {
        Tone::Positive => Some(ColorRole::Good),
        Tone::Negative => Some(ColorRole::Bad),
        Tone::Zero => None,
    }
}

/// The role colouring a month-end balance by how it moved: good up, bad
/// down, neutral unchanged.
pub const fn change_role(tone: Tone) -> ColorRole {
    match tone {
        Tone::Positive => ColorRole::Good,
        Tone::Negative => ColorRole::Bad,
        Tone::Zero => ColorRole::Neutral,
    }
}

/// `color` as a gpui colour.
pub fn to_hsla(color: Rgb) -> Hsla {
    rgb(color.to_u32()).into()
}

/// The opaque colour nearest `color` (alpha is dropped).
pub fn from_hsla(color: Hsla) -> Rgb {
    let rgba = Rgba::from(color);
    Rgb {
        r: channel(rgba.r),
        g: channel(rgba.g),
        b: channel(rgba.b),
    }
}

/// A `0.0..=1.0` channel as a byte.
fn channel(value: f32) -> u8 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255 first"
    )]
    let byte = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    byte
}

/// The theme colours derived from an accent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AccentColors {
    /// Primary buttons, selected tab, focus ring and links.
    pub base: Hsla,
    /// Hovered primary buttons and links.
    pub hover: Hsla,
    /// Pressed primary buttons and links.
    pub active: Hsla,
    /// Text on the accent.
    pub foreground: Hsla,
}

impl AccentColors {
    /// The colours for `accent`.
    pub fn new(accent: Rgb) -> Self {
        let base = to_hsla(accent);
        Self {
            base,
            hover: base.opacity(HOVER_OPACITY),
            active: base.darken(ACTIVE_DARKEN),
            foreground: to_hsla(text_on(accent)),
        }
    }

    /// Writes these colours over the theme's primary, button, focus ring,
    /// link and selected-tab colours.
    fn paint(self, theme: &mut Theme) {
        theme.primary = self.base;
        theme.primary_hover = self.hover;
        theme.primary_active = self.active;
        theme.primary_foreground = self.foreground;
        theme.button_primary = self.base;
        theme.button_primary_hover = self.hover;
        theme.button_primary_active = self.active;
        theme.button_primary_foreground = self.foreground;
        theme.ring = self.base;
        theme.link = self.base;
        theme.link_hover = self.hover;
        theme.link_active = self.active;
        theme.tab_active = self.base;
        theme.tab_active_foreground = self.foreground;
    }
}

/// The palette in use; the defaults until [`set_active_palette`] is called.
pub fn active_palette(cx: &App) -> Palette {
    cx.try_global::<ActivePalette>()
        .map(|active| active.0)
        .unwrap_or_default()
}

/// Makes `palette` the one cells are drawn with and redraws every window.
pub fn set_active_palette(palette: Palette, cx: &mut App) {
    cx.set_global(ActivePalette(palette));
    cx.refresh_windows();
}

/// Paints `accent` over the current theme; `None` leaves the theme as it
/// is. [`Theme::change`] reloads the theme's own colours, so call this again
/// after every theme change.
pub fn apply_accent(accent: Option<Rgb>, cx: &mut App) {
    if let Some(accent) = accent {
        let colors = AccentColors::new(accent);
        Theme::update(cx, |theme| colors.paint(theme));
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode};
    use gpui_kit::{TestAppContext, rgb};
    use txn_core::Tone;

    use super::*;

    const MINT: Rgb = Rgb::from_u32(0x00b7_e1cd);
    const MAROON: Rgb = Rgb::from_u32(0x006e_2b2b);

    mod cell_colors {
        use super::*;

        #[test]
        fn unset_role_uses_sheet_colour() {
            let colors = cell_colors(&Palette::default(), ColorRole::Bad);
            assert_eq!(colors.background, ColorRole::Bad.light_default());
        }

        #[test]
        fn unset_role_keeps_dark_sheet_text() {
            let colors = cell_colors(&Palette::default(), ColorRole::Good);
            assert_eq!(colors.text, Rgb::from_u32(SHEET_TEXT));
        }

        #[test]
        fn override_replaces_background() {
            let palette = Palette {
                neutral: Some(MAROON),
                ..Palette::default()
            };
            assert_eq!(cell_colors(&palette, ColorRole::Neutral).background, MAROON);
        }

        #[test]
        fn dark_override_gets_light_text() {
            let palette = Palette {
                bad: Some(MAROON),
                ..Palette::default()
            };
            assert_eq!(
                cell_colors(&palette, ColorRole::Bad).text,
                Rgb::from_u32(LIGHT_TEXT)
            );
        }
    }

    mod role_text {
        use super::*;

        const NAVY: Rgb = Rgb::from_u32(0x0000_0080);

        #[test]
        fn neutral_is_normal_text() {
            assert_eq!(
                role_text(&Palette::default(), ColorRole::Neutral, false),
                None
            );
        }

        #[test]
        fn unset_good_is_dark_green_on_light() {
            assert_eq!(
                role_text(&Palette::default(), ColorRole::Good, false),
                Some(Rgb::from_u32(GOOD_TEXT_LIGHT))
            );
        }

        #[test]
        fn unset_bad_is_light_red_on_dark() {
            assert_eq!(
                role_text(&Palette::default(), ColorRole::Bad, true),
                Some(Rgb::from_u32(BAD_TEXT_DARK))
            );
        }

        #[test]
        fn a_dark_own_colour_is_used_on_light() {
            let palette = Palette {
                good: Some(NAVY),
                ..Palette::default()
            };
            assert_eq!(role_text(&palette, ColorRole::Good, false), Some(NAVY));
        }

        #[test]
        fn a_pale_own_colour_is_replaced_on_light() {
            let palette = Palette {
                good: Some(MINT),
                ..Palette::default()
            };
            assert_eq!(
                role_text(&palette, ColorRole::Good, false),
                Some(Rgb::from_u32(GOOD_TEXT_LIGHT))
            );
        }

        #[test]
        fn a_dark_own_colour_is_replaced_on_dark() {
            let palette = Palette {
                bad: Some(MAROON),
                ..Palette::default()
            };
            assert_eq!(
                role_text(&palette, ColorRole::Bad, true),
                Some(Rgb::from_u32(BAD_TEXT_DARK))
            );
        }
    }

    mod text_on {
        use super::*;

        #[test]
        fn light_background_gets_sheet_text() {
            assert_eq!(text_on(MINT), Rgb::from_u32(SHEET_TEXT));
        }

        #[test]
        fn dark_background_gets_light_text() {
            assert_eq!(text_on(MAROON), Rgb::from_u32(LIGHT_TEXT));
        }
    }

    mod roles {
        use super::*;

        #[test]
        fn positive_money_is_good() {
            assert_eq!(tone_role(Tone::Positive), Some(ColorRole::Good));
        }

        #[test]
        fn negative_money_is_bad() {
            assert_eq!(tone_role(Tone::Negative), Some(ColorRole::Bad));
        }

        #[test]
        fn zero_money_is_plain() {
            assert_eq!(tone_role(Tone::Zero), None);
        }

        #[test]
        fn unchanged_balance_is_neutral() {
            assert_eq!(change_role(Tone::Zero), ColorRole::Neutral);
        }

        #[test]
        fn rising_balance_is_good() {
            assert_eq!(change_role(Tone::Positive), ColorRole::Good);
        }
    }

    mod conversion {
        use super::*;

        #[test]
        fn rgb_round_trips_through_hsla() {
            assert_eq!(from_hsla(to_hsla(MAROON)), MAROON);
        }

        #[test]
        fn hsla_matches_gpui_rgb() {
            assert_eq!(to_hsla(MINT), Hsla::from(rgb(0x00b7_e1cd)));
        }

        #[test]
        fn alpha_is_dropped() {
            let faded = Hsla {
                a: 0.5,
                ..to_hsla(MINT)
            };
            assert_eq!(from_hsla(faded), MINT);
        }
    }

    mod accent {
        use super::*;

        #[test]
        fn base_is_the_colour() {
            assert_eq!(AccentColors::new(MAROON).base, to_hsla(MAROON));
        }

        #[test]
        fn dark_accent_gets_light_foreground() {
            assert_eq!(
                AccentColors::new(MAROON).foreground,
                to_hsla(Rgb::from_u32(LIGHT_TEXT))
            );
        }

        #[test]
        fn light_accent_gets_dark_foreground() {
            assert_eq!(
                AccentColors::new(MINT).foreground,
                to_hsla(Rgb::from_u32(SHEET_TEXT))
            );
        }

        #[test]
        fn active_is_darker() {
            let colors = AccentColors::new(MINT);
            assert!(colors.active.l < colors.base.l);
        }
    }

    mod global {
        use super::*;

        fn init(cx: &mut TestAppContext, mode: ThemeMode) {
            cx.update(|cx| {
                gpui_kit::init(cx);
                Theme::change(mode, None, cx);
            });
        }

        #[gpui_kit::test]
        fn active_palette_defaults_when_unset(cx: &mut TestAppContext) {
            init(cx, ThemeMode::Light);
            assert!(cx.update(|cx| active_palette(cx).is_default()));
        }

        #[gpui_kit::test]
        fn set_active_palette_is_read_back(cx: &mut TestAppContext) {
            init(cx, ThemeMode::Light);
            let palette = Palette {
                good: Some(MAROON),
                ..Palette::default()
            };
            let read = cx.update(|cx| {
                set_active_palette(palette, cx);
                active_palette(cx)
            });
            assert_eq!(read, palette);
        }

        #[gpui_kit::test]
        fn accent_overrides_theme_primary(cx: &mut TestAppContext) {
            init(cx, ThemeMode::Light);
            let primary = cx.update(|cx| {
                apply_accent(Some(MAROON), cx);
                cx.theme().primary
            });
            assert_eq!(primary, to_hsla(MAROON));
        }

        #[gpui_kit::test]
        fn accent_overrides_focus_ring(cx: &mut TestAppContext) {
            init(cx, ThemeMode::Dark);
            let ring = cx.update(|cx| {
                apply_accent(Some(MINT), cx);
                cx.theme().ring
            });
            assert_eq!(ring, to_hsla(MINT));
        }

        #[gpui_kit::test]
        fn accent_overrides_selected_tab(cx: &mut TestAppContext) {
            init(cx, ThemeMode::Light);
            let tab = cx.update(|cx| {
                apply_accent(Some(MAROON), cx);
                (cx.theme().tab_active, cx.theme().tab_active_foreground)
            });
            assert_eq!(tab, (to_hsla(MAROON), to_hsla(Rgb::from_u32(LIGHT_TEXT))));
        }

        #[gpui_kit::test]
        fn no_accent_leaves_theme_alone(cx: &mut TestAppContext) {
            init(cx, ThemeMode::Light);
            let (before, after) = cx.update(|cx| {
                let before = cx.theme().primary;
                apply_accent(None, cx);
                (before, cx.theme().primary)
            });
            assert_eq!(before, after);
        }
    }
}
