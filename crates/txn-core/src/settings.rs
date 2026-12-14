//! Per-user settings, stored on the server and shared by every app.
//!
//! [`UserSettings`] is the body of `GET`/`PUT /api/settings` and the JSON
//! kept in the `user_settings` table. Reading is forgiving: a missing,
//! unknown or unreadable field falls back to its default, so an older or
//! newer app never stops a user from signing in. The terminal ignores the
//! theme and colours.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::colors::Palette;
use crate::details;
use crate::sync;

/// Everything a user can choose on the Settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserSettings {
    /// The page each app opens on after signing in.
    #[serde(deserialize_with = "or_default")]
    pub start_page: StartPage,
    /// Minutes between automatic syncs, kept from
    /// [`sync::MIN_MINUTES`] to [`sync::MAX_MINUTES`].
    #[serde(deserialize_with = "minutes")]
    pub sync_minutes: u32,
    /// How many categories or accounts each Details pie shows before combining
    /// the rest, kept from [`details::MIN_PIE_SLICES`] to [`details::MAX_PIE_SLICES`].
    #[serde(deserialize_with = "pie_slices")]
    pub pie_slices: u32,
    /// Light, dark or follow the system.
    #[serde(deserialize_with = "or_default")]
    pub theme: Theme,
    /// Colour overrides.
    #[serde(deserialize_with = "or_default")]
    pub colors: Palette,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            start_page: StartPage::default(),
            sync_minutes: sync::DEFAULT_MINUTES,
            pie_slices: details::DEFAULT_PIE_SLICES,
            theme: Theme::default(),
            colors: Palette::default(),
        }
    }
}

impl UserSettings {
    /// These settings with `sync_minutes` and `pie_slices` brought into their allowed
    /// ranges ([`sync::clamp_minutes`], [`details::clamp_pie_slices`]). The store saves
    /// this form.
    #[must_use]
    pub fn clamped(self) -> Self {
        Self {
            sync_minutes: sync::clamp_minutes(self.sync_minutes),
            pie_slices: details::clamp_pie_slices(self.pie_slices),
            ..self
        }
    }
}

/// The page an app opens on after signing in. Each UI maps it to its own
/// page type.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum StartPage {
    /// Summary (the default).
    #[default]
    Summary,
    /// Details.
    Details,
    /// Entry.
    Entry,
    /// Lookahead.
    Lookahead,
    /// Repeats (stored as `"bills"` before bills were removed).
    Repeats,
    /// Categories.
    Categories,
    /// Accounts.
    Accounts,
    /// Transactions.
    Transactions,
    /// Import.
    Import,
    /// Settings.
    Settings,
}

impl StartPage {
    /// Every page, in navigation order.
    pub const ALL: [Self; 10] = [
        Self::Summary,
        Self::Details,
        Self::Entry,
        Self::Lookahead,
        Self::Repeats,
        Self::Categories,
        Self::Accounts,
        Self::Transactions,
        Self::Import,
        Self::Settings,
    ];

    /// The stored name, e.g. `"lookahead"`.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Summary => "summary",
            Self::Details => "details",
            Self::Entry => "entry",
            Self::Lookahead => "lookahead",
            Self::Repeats => "repeats",
            Self::Categories => "categories",
            Self::Accounts => "accounts",
            Self::Transactions => "transactions",
            Self::Import => "import",
            Self::Settings => "settings",
        }
    }

    /// The page stored as `key` (exact, as written by [`StartPage::key`]).
    /// The old `"bills"` key reads as [`StartPage::Repeats`], which replaced
    /// the Bills page.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        if key == "bills" {
            return Some(Self::Repeats);
        }
        Self::ALL.into_iter().find(|page| page.key() == key)
    }

    /// The name shown to the user, e.g. `"Lookahead"`.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Summary => "Summary",
            Self::Details => "Details",
            Self::Entry => "Entry",
            Self::Lookahead => "Lookahead",
            Self::Repeats => "Repeats",
            Self::Categories => "Categories",
            Self::Accounts => "Accounts",
            Self::Transactions => "Transactions",
            Self::Import => "Import",
            Self::Settings => "Settings",
        }
    }
}

impl Serialize for StartPage {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.key())
    }
}

impl<'de> Deserialize<'de> for StartPage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let key = String::deserialize(deserializer)?;
        Self::from_key(&key)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown start page \"{key}\"")))
    }
}

/// Colour scheme of the desktop and web apps.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// Follow the operating system (the default).
    #[default]
    System,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

/// Reads a field, using its default when the stored value doesn't fit.
fn or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(T::deserialize(value).unwrap_or_default())
}

/// Reads `sync_minutes`: clamped into range, or the default when unreadable.
fn minutes<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(match value.as_u64() {
        Some(minutes) => sync::clamp_minutes(u32::try_from(minutes).unwrap_or(u32::MAX)),
        None => sync::DEFAULT_MINUTES,
    })
}

/// Reads `pie_slices`: clamped into range, or the default when unreadable.
fn pie_slices<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(match value.as_u64() {
        Some(n) => details::clamp_pie_slices(u32::try_from(n).unwrap_or(u32::MAX)),
        None => details::DEFAULT_PIE_SLICES,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::colors::Rgb;

    fn read(value: serde_json::Value) -> UserSettings {
        serde_json::from_value(value).unwrap()
    }

    mod defaults {
        use super::*;

        #[test]
        fn are_summary_sixty_minutes_system_and_default_colours() {
            assert_eq!(
                UserSettings::default(),
                UserSettings {
                    start_page: StartPage::Summary,
                    sync_minutes: 60,
                    pie_slices: 5,
                    theme: Theme::System,
                    colors: Palette::default(),
                }
            );
        }

        #[test]
        fn fill_an_empty_object() {
            assert_eq!(read(json!({})), UserSettings::default());
        }

        #[test]
        fn fill_missing_fields() {
            assert_eq!(
                read(json!({ "theme": "dark" })),
                UserSettings {
                    theme: Theme::Dark,
                    ..UserSettings::default()
                }
            );
        }

        #[test]
        fn ignore_unknown_fields() {
            assert_eq!(read(json!({ "font": "big" })), UserSettings::default());
        }

        #[test]
        fn replace_an_unknown_start_page() {
            assert_eq!(
                read(json!({ "start_page": "nowhere" })).start_page,
                StartPage::Summary
            );
        }

        #[test]
        fn replace_an_unknown_theme() {
            assert_eq!(read(json!({ "theme": "sepia" })).theme, Theme::System);
        }

        #[test]
        fn replace_unreadable_minutes() {
            assert_eq!(read(json!({ "sync_minutes": "soon" })).sync_minutes, 60);
        }
    }

    mod pie_slices {
        use super::*;

        #[test]
        fn missing_field_reads_as_five() {
            assert_eq!(read(json!({ "sync_minutes": 10 })).pie_slices, 5);
        }

        #[test]
        fn large_values_are_clamped_to_eight() {
            assert_eq!(read(json!({ "pie_slices": 99 })).pie_slices, 8);
        }

        #[test]
        fn zero_reads_as_one() {
            assert_eq!(read(json!({ "pie_slices": 0 })).pie_slices, 1);
        }

        #[test]
        fn unreadable_reads_as_five() {
            assert_eq!(read(json!({ "pie_slices": "x" })).pie_slices, 5);
        }

        #[test]
        fn a_valid_value_is_kept() {
            assert_eq!(read(json!({ "pie_slices": 3 })).pie_slices, 3);
        }

        #[test]
        fn clamped_brings_them_into_range() {
            let settings = UserSettings {
                pie_slices: 99,
                ..UserSettings::default()
            };
            assert_eq!(settings.clamped().pie_slices, 8);
        }
    }

    mod sync_minutes {
        use super::*;

        #[test]
        fn are_clamped_when_read() {
            assert_eq!(read(json!({ "sync_minutes": 500 })).sync_minutes, 60);
        }

        #[test]
        fn zero_reads_as_the_minimum() {
            assert_eq!(read(json!({ "sync_minutes": 0 })).sync_minutes, 1);
        }

        #[test]
        fn clamped_brings_them_into_range() {
            let settings = UserSettings {
                sync_minutes: 0,
                ..UserSettings::default()
            };
            assert_eq!(settings.clamped().sync_minutes, 1);
        }
    }

    #[test]
    fn round_trips_through_json() {
        let settings = UserSettings {
            start_page: StartPage::Lookahead,
            sync_minutes: 15,
            pie_slices: 3,
            theme: Theme::Light,
            colors: Palette {
                accent: Some(Rgb::from_u32(0x00b7_e1cd)),
                ..Palette::default()
            },
        };
        let json = serde_json::to_value(settings).unwrap();
        assert_eq!(read(json), settings);
    }

    #[test]
    fn serializes_keys_in_lowercase() {
        let json = serde_json::to_value(UserSettings {
            start_page: StartPage::Lookahead,
            theme: Theme::Dark,
            ..UserSettings::default()
        })
        .unwrap();
        assert_eq!(
            (json["start_page"].clone(), json["theme"].clone()),
            (json!("lookahead"), json!("dark"))
        );
    }

    mod start_page {
        use super::*;

        #[test]
        fn key_is_lowercase() {
            assert_eq!(StartPage::Lookahead.key(), "lookahead");
        }

        #[test]
        fn from_key_reads_every_key() {
            assert!(
                StartPage::ALL
                    .into_iter()
                    .all(|page| StartPage::from_key(page.key()) == Some(page))
            );
        }

        #[test]
        fn from_key_reads_old_bills_as_repeats() {
            assert_eq!(StartPage::from_key("bills"), Some(StartPage::Repeats));
        }

        #[test]
        fn repeats_takes_the_old_bills_position() {
            assert_eq!(StartPage::ALL[4], StartPage::Repeats);
        }

        #[test]
        fn repeats_key_and_label() {
            assert_eq!(
                (StartPage::Repeats.key(), StartPage::Repeats.label()),
                ("repeats", "Repeats")
            );
        }

        #[test]
        fn from_key_refuses_unknown() {
            assert_eq!(StartPage::from_key("home"), None);
        }

        #[test]
        fn label_is_capitalised() {
            assert_eq!(StartPage::Transactions.label(), "Transactions");
        }

        #[test]
        fn all_starts_with_summary() {
            assert_eq!(StartPage::ALL[0], StartPage::Summary);
        }
    }
}
