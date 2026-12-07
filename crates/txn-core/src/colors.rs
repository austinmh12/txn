//! User-chosen colours (Settings page): an accent colour plus the "good",
//! "neutral" and "bad" colours used for balances and amounts.
//!
//! Colours are stored and typed as `#rrggbb` hex. Each interface keeps its
//! own [`Palette`]; a role left unset uses that interface's theme default.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// An opaque 24-bit colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb {
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
}

impl Rgb {
    /// The colour of `0xrrggbb` (higher bits ignored), the form the other
    /// colour constants in this crate use.
    #[must_use]
    pub const fn from_u32(value: u32) -> Self {
        let [_, r, g, b] = value.to_be_bytes();
        Self { r, g, b }
    }

    /// The colour as `0xrrggbb`.
    #[must_use]
    pub const fn to_u32(self) -> u32 {
        u32::from_be_bytes([0, self.r, self.g, self.b])
    }

    /// Whether dark text reads better than light text on this colour
    /// (perceived brightness, ITU-R BT.601 weights, above half).
    #[must_use]
    pub fn is_light(self) -> bool {
        let brightness =
            299 * u32::from(self.r) + 587 * u32::from(self.g) + 114 * u32::from(self.b);
        brightness > 1000 * 128
    }
}

/// `#rrggbb`, lower case.
impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }
}

/// Why text is not a colour.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("\"{0}\" is not a colour; use six hex digits like #b7e1cd")]
pub struct ParseRgbError(pub String);

/// Reads `#rrggbb` or `rrggbb` (any case, surrounding spaces ignored).
impl FromStr for Rgb {
    type Err = ParseRgbError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let trimmed = text.trim();
        let digits = trimmed.strip_prefix('#').unwrap_or(trimmed);
        let valid = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit());
        let value = u32::from_str_radix(digits, 16)
            .ok()
            .filter(|_| valid)
            .ok_or_else(|| ParseRgbError(text.to_owned()))?;
        Ok(Self::from_u32(value))
    }
}

impl Serialize for Rgb {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// A colour the user can change on the Settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColorRole {
    /// Buttons, links, the active tab and focus highlights.
    Accent,
    /// Positive amounts and balances that went up.
    Good,
    /// Balances that stayed the same.
    Neutral,
    /// Negative amounts and balances that went down.
    Bad,
}

impl ColorRole {
    /// Every role, in the order the Settings page shows them.
    pub const ALL: [Self; 4] = [Self::Accent, Self::Good, Self::Neutral, Self::Bad];

    /// Label on the Settings page.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Accent => "Accent",
            Self::Good => "Good",
            Self::Neutral => "Neutral",
            Self::Bad => "Bad",
        }
    }

    /// One-line explanation shown beside the picker.
    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::Accent => "Buttons, links and the selected tab",
            Self::Good => "Positive amounts and balances that went up",
            Self::Neutral => "Balances that stayed the same",
            Self::Bad => "Negative amounts and balances that went down",
        }
    }

    /// Lower-case key for settings files and storage.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Accent => "accent",
            Self::Good => "good",
            Self::Neutral => "neutral",
            Self::Bad => "bad",
        }
    }

    /// The role stored under `key` (ignoring case and spaces).
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        let key = key.trim();
        Self::ALL
            .into_iter()
            .find(|role| role.key().eq_ignore_ascii_case(key))
    }

    /// The light-theme default: the original "Google Sheet" colours, and
    /// the web app's blue accent.
    #[must_use]
    pub const fn light_default(self) -> Rgb {
        Rgb::from_u32(match self {
            Self::Accent => 0x001a_73e8,
            Self::Good => 0x00b7_e1cd,
            Self::Neutral => 0x00fc_e8b2,
            Self::Bad => 0x00e9_9a9a,
        })
    }
}

/// The user's colour overrides; `None` means "use the theme default".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Palette {
    /// Accent colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<Rgb>,
    /// Good (positive / up) colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub good: Option<Rgb>,
    /// Neutral (unchanged) colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub neutral: Option<Rgb>,
    /// Bad (negative / down) colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bad: Option<Rgb>,
}

impl Palette {
    /// The override for `role`, if any.
    #[must_use]
    pub const fn get(&self, role: ColorRole) -> Option<Rgb> {
        match role {
            ColorRole::Accent => self.accent,
            ColorRole::Good => self.good,
            ColorRole::Neutral => self.neutral,
            ColorRole::Bad => self.bad,
        }
    }

    /// Sets (or with `None`, resets) the override for `role`.
    pub fn set(&mut self, role: ColorRole, color: Option<Rgb>) {
        let slot = match role {
            ColorRole::Accent => &mut self.accent,
            ColorRole::Good => &mut self.good,
            ColorRole::Neutral => &mut self.neutral,
            ColorRole::Bad => &mut self.bad,
        };
        *slot = color;
    }

    /// The colour to use for `role`: the override, else `default`.
    #[must_use]
    pub fn resolve(&self, role: ColorRole, default: Rgb) -> Rgb {
        self.get(role).unwrap_or(default)
    }

    /// Whether every role uses its theme default.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINT: Rgb = Rgb {
        r: 0xb7,
        g: 0xe1,
        b: 0xcd,
    };

    mod rgb {
        use super::*;

        #[test]
        fn parses_hash_hex() {
            assert_eq!("#b7e1cd".parse(), Ok(MINT));
        }

        #[test]
        fn parses_bare_upper_case_hex_with_spaces() {
            assert_eq!(" B7E1CD ".parse(), Ok(MINT));
        }

        #[test]
        fn rejects_short_hex() {
            assert!("#fff".parse::<Rgb>().is_err());
        }

        #[test]
        fn rejects_non_hex() {
            assert!("#gggggg".parse::<Rgb>().is_err());
        }

        #[test]
        fn rejects_sign() {
            assert!("+b7e1c".parse::<Rgb>().is_err());
        }

        #[test]
        fn displays_lower_case_hash_hex() {
            assert_eq!(Rgb::from_u32(0x00B7_E1CD).to_string(), "#b7e1cd");
        }

        #[test]
        fn round_trips_u32() {
            assert_eq!(MINT.to_u32(), 0x00b7_e1cd);
        }

        #[test]
        fn sheet_green_is_light() {
            assert!(MINT.is_light());
        }

        #[test]
        fn dark_red_is_not_light() {
            assert!(!Rgb::from_u32(0x006e_2b2b).is_light());
        }

        #[test]
        fn serializes_as_hex_string() {
            assert_eq!(serde_json::to_string(&MINT).unwrap(), r##""#b7e1cd""##);
        }

        #[test]
        fn deserialize_rejects_bad_text() {
            assert!(serde_json::from_str::<Rgb>(r#""nope""#).is_err());
        }
    }

    mod role {
        use super::*;

        #[test]
        fn keys_round_trip() {
            assert!(
                ColorRole::ALL
                    .into_iter()
                    .all(|role| ColorRole::from_key(role.key()) == Some(role))
            );
        }

        #[test]
        fn from_key_ignores_case() {
            assert_eq!(ColorRole::from_key(" Good "), Some(ColorRole::Good));
        }

        #[test]
        fn good_default_is_sheet_green() {
            assert_eq!(ColorRole::Good.light_default(), MINT);
        }
    }

    mod palette {
        use super::*;

        #[test]
        fn starts_default() {
            assert!(Palette::default().is_default());
        }

        #[test]
        fn set_then_get() {
            let mut palette = Palette::default();
            palette.set(ColorRole::Bad, Some(MINT));
            assert_eq!(palette.get(ColorRole::Bad), Some(MINT));
        }

        #[test]
        fn resolve_falls_back_to_default() {
            let fallback = Rgb::from_u32(0x0012_3456);
            assert_eq!(
                Palette::default().resolve(ColorRole::Neutral, fallback),
                fallback
            );
        }

        #[test]
        fn json_omits_unset_roles() {
            let palette = Palette {
                good: Some(MINT),
                ..Palette::default()
            };
            assert_eq!(
                serde_json::to_string(&palette).unwrap(),
                r##"{"good":"#b7e1cd"}"##
            );
        }

        #[test]
        fn json_reads_empty_object() {
            assert_eq!(
                serde_json::from_str::<Palette>("{}").unwrap(),
                Palette::default()
            );
        }
    }
}
