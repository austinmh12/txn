//! The colour theme chosen on the Settings page.
//!
//! The choice is the user's `theme` setting, kept on the server. It is
//! applied as `<html data-theme="...">`; `style.css` picks the dark palette
//! for `dark`, and for `system` when the browser prefers a dark colour
//! scheme. A copy of [`Theme::value`] is cached in the browser under
//! [`THEME_STORAGE_KEY`] only for `index.html`'s pre-paint script.

use std::fmt::Write as _;

use txn_core::chart::{SERIES_COLORS_DARK, SERIES_COLORS_LIGHT};
use txn_core::settings::Theme as ThemeSetting;

use super::format::rgb_hex;

/// Browser storage key caching [`Theme::value`] for the pre-paint script.
pub const THEME_STORAGE_KEY: &str = "txn-web.theme";

/// Colour theme of the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    /// Always the light palette.
    Light,
    /// Always the dark palette.
    Dark,
    /// Follows the browser's `prefers-color-scheme`.
    #[default]
    System,
}

impl Theme {
    /// Every theme, in the order offered on the Settings page.
    pub const ALL: [Self; 3] = [Self::Light, Self::Dark, Self::System];

    /// Label shown on the Settings page.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::System => "System",
        }
    }

    /// Stored value and `data-theme` attribute: `light`, `dark` or `system`.
    pub const fn value(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }

    /// The theme stored as `value`; [`Theme::System`] when nothing (or
    /// something unrecognised) is stored.
    pub fn parse(value: Option<&str>) -> Self {
        Self::ALL
            .into_iter()
            .find(|theme| Some(theme.value()) == value)
            .unwrap_or_default()
    }

    /// Whether the dark palette shows, given whether the browser
    /// `prefers_dark`.
    pub const fn is_dark(self, prefers_dark: bool) -> bool {
        match self {
            Self::Light => false,
            Self::Dark => true,
            Self::System => prefers_dark,
        }
    }
}

/// CSS defining `--series-0` .. `--series-7` (the chart line colours) from
/// the core palettes: light by default, dark for `data-theme="dark"` and for
/// a dark system preference unless light was chosen.
pub fn series_palette_css() -> String {
    let light = series_declarations(&SERIES_COLORS_LIGHT);
    let dark = series_declarations(&SERIES_COLORS_DARK);
    format!(
        ":root {{ {light}}}\n\
         :root[data-theme=\"dark\"] {{ {dark}}}\n\
         @media (prefers-color-scheme: dark) {{ :root:not([data-theme=\"light\"]) {{ {dark}}} }}\n"
    )
}

/// `--series-0: #rrggbb; --series-1: ...; ` for `colors`.
fn series_declarations(colors: &[u32]) -> String {
    colors
        .iter()
        .enumerate()
        .fold(String::new(), |mut css, (slot, &color)| {
            // Writing to a `String` cannot fail.
            let _ = write!(css, "--series-{slot}: {}; ", rgb_hex(color));
            css
        })
}

impl From<ThemeSetting> for Theme {
    fn from(setting: ThemeSetting) -> Self {
        match setting {
            ThemeSetting::Light => Self::Light,
            ThemeSetting::Dark => Self::Dark,
            ThemeSetting::System => Self::System,
        }
    }
}

impl From<Theme> for ThemeSetting {
    fn from(theme: Theme) -> Self {
        match theme {
            Theme::Light => Self::Light,
            Theme::Dark => Self::Dark,
            Theme::System => Self::System,
        }
    }
}

#[cfg(test)]
#[path = "tests/theme.rs"]
mod tests;
