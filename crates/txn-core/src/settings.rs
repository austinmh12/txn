//! Per-user settings, stored on the server and shared by every app.
//!
//! [`UserSettings`] is the body of `GET`/`PUT /api/settings` and the JSON
//! kept in the `user_settings` table. Reading is forgiving: a missing,
//! unknown or unreadable field falls back to its default, so an older or
//! newer app never stops a user from signing in. The terminal ignores the
//! theme and colours.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

use crate::bulk::{self, AmountRule};
use crate::colors::Palette;
use crate::details;

/// Everything a user can choose on the Settings page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserSettings {
    /// The page each app opens on after signing in.
    #[serde(deserialize_with = "or_default")]
    pub start_page: StartPage,
    /// How many categories or accounts each Details pie (Summary page) shows before combining
    /// the rest, kept from [`details::MIN_PIE_SLICES`] to [`details::MAX_PIE_SLICES`].
    #[serde(deserialize_with = "pie_slices")]
    pub pie_slices: u32,
    /// Light, dark or follow the system.
    #[serde(deserialize_with = "or_default")]
    pub theme: Theme,
    /// Colour overrides.
    #[serde(deserialize_with = "or_default")]
    pub colors: Palette,
    /// "Match the amount too for descriptions containing": descriptions
    /// containing one of these words (ignoring case) only match others with
    /// the same amount ([`UserSettings::amount_rule`]). Default
    /// [`bulk::DEFAULT_AMOUNT_WORDS`] (also when missing or unreadable); an
    /// empty list is allowed. Kept within the [`bulk::clean_amount_words`]
    /// rules on load.
    #[serde(deserialize_with = "amount_words")]
    pub amount_words: Vec<String>,
    /// The Summary page's folded sections, each once, in page order
    /// ([`SummarySection::ALL`]). Default: none. Unknown keys are dropped on
    /// load and repeats removed.
    #[serde(deserialize_with = "folded")]
    pub folded: Vec<SummarySection>,
    /// Whether the user hid the Summary page's first-run checklist ("Hide
    /// this"), for good. Default false.
    #[serde(deserialize_with = "or_default")]
    pub checklist_hidden: bool,
    /// "Track new accounts": whether an account the store creates from a
    /// new name (Entry, edits, repeats, import) starts tracked. Default true,
    /// also when missing or unreadable. Accounts the import is told to make
    /// untracked, and those a restore brings back, keep their own flag.
    #[serde(deserialize_with = "or_true")]
    pub track_new_accounts: bool,
    /// How many days after today the Entry page's Upcoming Transactions
    /// lists, 1 to [`MAX_UPCOMING_DAYS`]; `None` (the default, also when
    /// missing, 0 or unreadable) lists every future transaction. Larger
    /// stored values are clamped.
    #[serde(deserialize_with = "upcoming_days")]
    pub upcoming_days: Option<u32>,
}

/// Most days Upcoming Transactions may look ahead (the Lookahead page's
/// limit too).
pub const MAX_UPCOMING_DAYS: u32 = crate::lookahead::MAX_DAYS;

/// Why the typed number of upcoming days was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("Upcoming days must be blank (no limit) or a whole number from 1 to {MAX_UPCOMING_DAYS}")]
pub struct UpcomingDaysError;

/// Parses the "Upcoming Transactions shows the next … days" input, ignoring
/// surrounding spaces: blank is `None` (no limit), otherwise a whole number
/// from 1 to [`MAX_UPCOMING_DAYS`].
///
/// # Errors
///
/// [`UpcomingDaysError`] for non-numeric, zero or too-large input.
pub fn parse_upcoming_days(text: &str) -> Result<Option<u32>, UpcomingDaysError> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    text.parse::<u32>()
        .ok()
        .filter(|n| (1..=MAX_UPCOMING_DAYS).contains(n))
        .map(Some)
        .ok_or(UpcomingDaysError)
}

/// The upcoming days as the Settings input shows them: blank for no limit.
#[must_use]
pub fn format_upcoming_days(days: Option<u32>) -> String {
    days.map(|n| n.to_string()).unwrap_or_default()
}

/// `days` within the allowed range: 0 means no limit, more than
/// [`MAX_UPCOMING_DAYS`] becomes the most.
fn clamp_upcoming_days(days: Option<u32>) -> Option<u32> {
    days.filter(|&n| n > 0).map(|n| n.min(MAX_UPCOMING_DAYS))
}

/// The JSON key of [`UserSettings::track_new_accounts`], which the store
/// reads inside SQL when it creates an account.
#[cfg(any(feature = "db", test))]
pub(crate) const TRACK_NEW_ACCOUNTS_KEY: &str = "track_new_accounts";

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            start_page: StartPage::default(),
            pie_slices: details::DEFAULT_PIE_SLICES,
            theme: Theme::default(),
            colors: Palette::default(),
            amount_words: default_amount_words(),
            folded: Vec::new(),
            checklist_hidden: false,
            upcoming_days: None,
            track_new_accounts: true,
        }
    }
}

impl UserSettings {
    /// These settings with `pie_slices` brought into its allowed range
    /// ([`details::clamp_pie_slices`]), `amount_words` cleaned
    /// ([`bulk::clean_amount_words`]), `folded` deduplicated in page
    /// order and `upcoming_days` within its range. The store saves this form.
    #[must_use]
    pub fn clamped(self) -> Self {
        Self {
            pie_slices: details::clamp_pie_slices(self.pie_slices),
            amount_words: bulk::clean_amount_words(&self.amount_words),
            folded: clean_folded(&self.folded),
            upcoming_days: clamp_upcoming_days(self.upcoming_days),
            ..self
        }
    }

    /// The rule every description match uses (edit dialog, import).
    #[must_use]
    pub fn amount_rule(&self) -> AmountRule {
        AmountRule::new(&self.amount_words)
    }

    /// Whether the Summary page's `section` is folded.
    #[must_use]
    pub fn is_folded(&self, section: SummarySection) -> bool {
        self.folded.contains(&section)
    }

    /// Folds (`true`) or unfolds `section`, keeping `folded` deduplicated in
    /// page order.
    pub fn set_folded(&mut self, section: SummarySection, folded: bool) {
        self.folded = SummarySection::ALL
            .into_iter()
            .filter(|&s| {
                if s == section {
                    folded
                } else {
                    self.is_folded(s)
                }
            })
            .collect();
    }

    /// Folds `section` if it is unfolded, or unfolds it if folded.
    pub fn toggle_folded(&mut self, section: SummarySection) {
        self.set_folded(section, !self.is_folded(section));
    }

    /// Unfolds every Summary section.
    pub fn unfold_all(&mut self) {
        self.folded.clear();
    }
}

/// `sections` each once, in page order.
fn clean_folded(sections: &[SummarySection]) -> Vec<SummarySection> {
    SummarySection::ALL
        .into_iter()
        .filter(|s| sections.contains(s))
        .collect()
}

/// A part of the Summary page that can be folded (shown as just its
/// heading), remembered in [`UserSettings::folded`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SummarySection {
    /// The start and end balances table.
    Balances,
    /// The balances chart.
    Chart,
    /// The Net worth chart (tracked accounts' total month by month).
    NetWorth,
    /// The Budgets panel (bars).
    Budgets,
    /// The Income, Debit and Transfers month tables (and their pies).
    Month,
    /// The Jan–Dec grid.
    Year,
}

impl SummarySection {
    /// Every section, in page order (also the jump bar's order).
    pub const ALL: [Self; 6] = [
        Self::Balances,
        Self::Chart,
        Self::NetWorth,
        Self::Budgets,
        Self::Month,
        Self::Year,
    ];

    /// The stored name, e.g. `"chart"`.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Balances => "balances",
            Self::Chart => "chart",
            Self::NetWorth => "net_worth",
            Self::Budgets => "budgets",
            Self::Month => "month",
            Self::Year => "year",
        }
    }

    /// The section stored as `key` (exact, as written by
    /// [`SummarySection::key`]).
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == key)
    }

    /// The name shown to the user (headings, jump bar, Settings), e.g.
    /// `"Chart"`.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Balances => "Balances",
            Self::Chart => "Chart",
            Self::NetWorth => crate::messages::NET_WORTH_TITLE,
            Self::Budgets => "Budgets",
            Self::Month => "Month",
            Self::Year => "Year",
        }
    }
}

impl Serialize for SummarySection {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.key())
    }
}

impl<'de> Deserialize<'de> for SummarySection {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let key = String::deserialize(deserializer)?;
        Self::from_key(&key)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown summary section \"{key}\"")))
    }
}

/// [`bulk::DEFAULT_AMOUNT_WORDS`] as owned strings.
fn default_amount_words() -> Vec<String> {
    bulk::DEFAULT_AMOUNT_WORDS.map(str::to_owned).to_vec()
}

/// The page an app opens on after signing in. Each UI maps it to its own
/// page type.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum StartPage {
    /// Summary (the default): balances, chart and budgets, then the per-category
    /// (or per-account) tables that the separate Details page used to show
    /// (stored as `"details"` before the two pages became one).
    #[default]
    Summary,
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
    pub const ALL: [Self; 9] = [
        Self::Summary,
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
    /// the Bills page, and the old `"details"` key as [`StartPage::Summary`],
    /// which now holds the Details tables.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "bills" => Some(Self::Repeats),
            "details" => Some(Self::Summary),
            _ => Self::ALL.into_iter().find(|page| page.key() == key),
        }
    }

    /// The name shown to the user, e.g. `"Lookahead"`.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Summary => "Summary",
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

/// Reads `upcoming_days`: a number within range, or no limit when missing,
/// 0 or not a number.
fn upcoming_days<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u32>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(clamp_upcoming_days(
        value.as_u64().map(|n| u32::try_from(n).unwrap_or(u32::MAX)),
    ))
}

/// Reads a flag that is on by default: `true` unless the stored value is
/// `false`. The store's SQL in `account_id` reads
/// `TRACK_NEW_ACCOUNTS_KEY` the same way.
fn or_true<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value.as_bool().unwrap_or(true))
}

/// Reads `pie_slices`: clamped into range, or the default when unreadable.
fn pie_slices<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(match value.as_u64() {
        Some(n) => details::clamp_pie_slices(u32::try_from(n).unwrap_or(u32::MAX)),
        None => details::DEFAULT_PIE_SLICES,
    })
}

/// Reads `amount_words`: cleaned, or the default when it isn't a list of
/// strings.
fn amount_words<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(Vec::<String>::deserialize(value).map_or_else(
        |_| default_amount_words(),
        |words| bulk::clean_amount_words(&words),
    ))
}

/// Reads `folded`: the known section keys, each once in page order; nothing
/// folded when it isn't a list.
fn folded<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<SummarySection>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    let keys: Vec<serde_json::Value> = Vec::deserialize(value).unwrap_or_default();
    let sections: Vec<SummarySection> = keys
        .iter()
        .filter_map(|key| key.as_str().and_then(SummarySection::from_key))
        .collect();
    Ok(clean_folded(&sections))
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
        fn are_summary_five_slices_system_and_default_colours() {
            assert_eq!(
                UserSettings::default(),
                UserSettings {
                    start_page: StartPage::Summary,
                    pie_slices: 5,
                    theme: Theme::System,
                    colors: Palette::default(),
                    amount_words: vec!["PayPal".into()],
                    folded: Vec::new(),
                    checklist_hidden: false,
                    upcoming_days: None,
                    track_new_accounts: true,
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
        fn ignore_the_removed_sync_minutes() {
            assert_eq!(
                read(json!({ "sync_minutes": 15, "theme": "dark" })),
                UserSettings {
                    theme: Theme::Dark,
                    ..UserSettings::default()
                }
            );
        }

        #[test]
        fn do_not_write_sync_minutes() {
            let json = serde_json::to_value(UserSettings::default()).unwrap();
            assert_eq!(json.get("sync_minutes"), None);
        }
    }

    mod pie_slices {
        use super::*;

        #[test]
        fn missing_field_reads_as_five() {
            assert_eq!(read(json!({ "theme": "dark" })).pie_slices, 5);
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

    mod amount_words {
        use super::*;

        fn words(list: &[&str]) -> Vec<String> {
            list.iter().map(|&w| w.to_owned()).collect()
        }

        #[test]
        fn missing_field_reads_as_paypal() {
            assert_eq!(
                read(json!({ "theme": "dark", "pie_slices": 3 })).amount_words,
                words(&["PayPal"])
            );
        }

        #[test]
        fn an_empty_list_is_kept() {
            assert_eq!(
                read(json!({ "amount_words": [] })).amount_words,
                Vec::<String>::new()
            );
        }

        #[test]
        fn unreadable_reads_as_paypal() {
            assert_eq!(
                read(json!({ "amount_words": "venmo" })).amount_words,
                words(&["PayPal"])
            );
        }

        #[test]
        fn stored_words_are_cleaned() {
            assert_eq!(
                read(json!({ "amount_words": [" Venmo ", "", "VENMO", "Square"] })).amount_words,
                words(&["Venmo", "Square"])
            );
        }

        #[test]
        fn clamped_cleans_them() {
            let settings = UserSettings {
                amount_words: (0..25).map(|i| format!(" w{i} ")).collect(),
                ..UserSettings::default()
            };
            assert_eq!(settings.clamped().amount_words.len(), 20);
        }

        #[test]
        fn are_written_as_a_list() {
            let json = serde_json::to_value(UserSettings::default()).unwrap();
            assert_eq!(json["amount_words"], json!(["PayPal"]));
        }

        #[test]
        fn rule_uses_the_words() {
            let settings = UserSettings {
                amount_words: words(&["Venmo"]),
                ..UserSettings::default()
            };
            assert_eq!(settings.amount_rule(), AmountRule::new(&["venmo"]));
        }

        #[test]
        fn default_rule_is_paypal() {
            assert_eq!(UserSettings::default().amount_rule(), AmountRule::default());
        }
    }

    mod folded {
        use super::*;

        fn folded(list: &[SummarySection]) -> UserSettings {
            UserSettings {
                folded: list.to_vec(),
                ..UserSettings::default()
            }
        }

        #[test]
        fn missing_field_reads_as_nothing_folded() {
            assert_eq!(
                read(json!({ "theme": "dark" })).folded,
                Vec::<SummarySection>::new()
            );
        }

        #[test]
        fn stored_keys_are_read() {
            assert_eq!(
                read(json!({ "folded": ["chart", "year"] })).folded,
                [SummarySection::Chart, SummarySection::Year]
            );
        }

        #[test]
        fn unknown_keys_are_dropped() {
            assert_eq!(
                read(json!({ "folded": ["pies", "budgets", 7] })).folded,
                [SummarySection::Budgets]
            );
        }

        #[test]
        fn duplicates_are_dropped() {
            assert_eq!(
                read(json!({ "folded": ["year", "chart", "year"] })).folded,
                [SummarySection::Chart, SummarySection::Year]
            );
        }

        #[test]
        fn unreadable_reads_as_nothing_folded() {
            assert_eq!(
                read(json!({ "folded": "chart" })).folded,
                Vec::<SummarySection>::new()
            );
        }

        #[test]
        fn are_written_as_keys() {
            let json = serde_json::to_value(folded(&[SummarySection::Month])).unwrap();
            assert_eq!(json["folded"], json!(["month"]));
        }

        #[test]
        fn clamped_dedupes_and_orders_them() {
            let settings = folded(&[
                SummarySection::Year,
                SummarySection::Balances,
                SummarySection::Year,
            ]);
            assert_eq!(
                settings.clamped().folded,
                [SummarySection::Balances, SummarySection::Year]
            );
        }

        #[test]
        fn is_folded_reads_the_list() {
            let settings = folded(&[SummarySection::Chart]);
            assert_eq!(
                SummarySection::ALL.map(|s| settings.is_folded(s)),
                [false, true, false, false, false, false]
            );
        }

        #[test]
        fn set_folded_adds_once_in_page_order() {
            let mut settings = folded(&[SummarySection::Year]);
            settings.set_folded(SummarySection::Chart, true);
            settings.set_folded(SummarySection::Chart, true);
            assert_eq!(
                settings.folded,
                [SummarySection::Chart, SummarySection::Year]
            );
        }

        #[test]
        fn set_folded_false_removes() {
            let mut settings = folded(&[SummarySection::Chart, SummarySection::Year]);
            settings.set_folded(SummarySection::Chart, false);
            assert_eq!(settings.folded, [SummarySection::Year]);
        }

        #[test]
        fn toggle_folded_flips() {
            let mut settings = folded(&[SummarySection::Chart]);
            settings.toggle_folded(SummarySection::Chart);
            settings.toggle_folded(SummarySection::Month);
            assert_eq!(settings.folded, [SummarySection::Month]);
        }

        #[test]
        fn unfold_all_empties_the_list() {
            let mut settings = folded(&SummarySection::ALL);
            settings.unfold_all();
            assert_eq!(settings.folded, Vec::<SummarySection>::new());
        }
    }

    mod checklist_hidden {
        use super::*;

        #[test]
        fn missing_field_reads_as_shown() {
            assert!(!read(json!({ "theme": "dark" })).checklist_hidden);
        }

        #[test]
        fn stored_true_is_read() {
            assert!(read(json!({ "checklist_hidden": true })).checklist_hidden);
        }

        #[test]
        fn unreadable_reads_as_shown() {
            assert!(!read(json!({ "checklist_hidden": "yes" })).checklist_hidden);
        }
    }

    mod upcoming_days {
        use super::*;

        #[test]
        fn default_is_no_limit() {
            assert_eq!(UserSettings::default().upcoming_days, None);
        }

        #[test]
        fn missing_field_reads_as_no_limit() {
            assert_eq!(read(json!({ "theme": "dark" })).upcoming_days, None);
        }

        #[test]
        fn stored_days_are_read() {
            assert_eq!(read(json!({ "upcoming_days": 30 })).upcoming_days, Some(30));
        }

        #[test]
        fn null_reads_as_no_limit() {
            assert_eq!(read(json!({ "upcoming_days": null })).upcoming_days, None);
        }

        #[test]
        fn zero_reads_as_no_limit() {
            assert_eq!(read(json!({ "upcoming_days": 0 })).upcoming_days, None);
        }

        #[test]
        fn too_many_days_are_clamped() {
            assert_eq!(
                read(json!({ "upcoming_days": 5000 })).upcoming_days,
                Some(MAX_UPCOMING_DAYS)
            );
        }

        #[test]
        fn unreadable_reads_as_no_limit() {
            assert_eq!(read(json!({ "upcoming_days": "30" })).upcoming_days, None);
        }

        #[test]
        fn clamped_brings_them_into_range() {
            let settings = UserSettings {
                upcoming_days: Some(0),
                ..UserSettings::default()
            };
            assert_eq!(settings.clamped().upcoming_days, None);
        }

        #[test]
        fn parse_reads_blank_as_no_limit() {
            assert_eq!(parse_upcoming_days("  "), Ok(None));
        }

        #[test]
        fn parse_reads_a_number_ignoring_spaces() {
            assert_eq!(parse_upcoming_days(" 30 "), Ok(Some(30)));
        }

        #[test]
        fn parse_accepts_the_ends_of_the_range() {
            assert_eq!(
                (parse_upcoming_days("1"), parse_upcoming_days("365")),
                (Ok(Some(1)), Ok(Some(365)))
            );
        }

        #[test]
        fn parse_refuses_bad_input() {
            for text in ["0", "366", "x", "-1", "2.5"] {
                assert_eq!(
                    parse_upcoming_days(text),
                    Err(UpcomingDaysError),
                    "{text:?}"
                );
            }
        }

        #[test]
        fn the_error_names_the_range() {
            assert_eq!(
                UpcomingDaysError.to_string(),
                "Upcoming days must be blank (no limit) or a whole number from 1 to 365"
            );
        }

        #[test]
        fn format_is_blank_for_no_limit() {
            assert_eq!(
                (format_upcoming_days(None), format_upcoming_days(Some(30))),
                (String::new(), "30".to_owned())
            );
        }
    }

    mod track_new_accounts {
        use super::*;

        #[test]
        fn is_on_by_default() {
            assert!(UserSettings::default().track_new_accounts);
        }

        #[test]
        fn missing_field_reads_as_on() {
            assert!(read(json!({ "theme": "dark" })).track_new_accounts);
        }

        #[test]
        fn stored_false_is_read() {
            assert!(!read(json!({ "track_new_accounts": false })).track_new_accounts);
        }

        #[test]
        fn unreadable_reads_as_on() {
            assert!(read(json!({ "track_new_accounts": "no" })).track_new_accounts);
        }

        #[test]
        fn is_written_under_its_key() {
            let json = serde_json::to_value(UserSettings {
                track_new_accounts: false,
                ..UserSettings::default()
            })
            .unwrap();
            assert_eq!(json[TRACK_NEW_ACCOUNTS_KEY], json!(false));
        }
    }

    mod summary_section {
        use super::*;

        #[test]
        fn all_is_in_page_order() {
            assert_eq!(
                SummarySection::ALL.map(SummarySection::key),
                ["balances", "chart", "net_worth", "budgets", "month", "year"]
            );
        }

        #[test]
        fn labels_are_capitalised() {
            assert_eq!(
                SummarySection::ALL.map(SummarySection::label),
                ["Balances", "Chart", "Net worth", "Budgets", "Month", "Year"]
            );
        }

        #[test]
        fn from_key_reads_every_key() {
            assert!(
                SummarySection::ALL
                    .into_iter()
                    .all(|s| SummarySection::from_key(s.key()) == Some(s))
            );
        }

        #[test]
        fn net_worth_folds_and_is_stored_by_key() {
            let settings = UserSettings {
                folded: vec![SummarySection::NetWorth],
                ..UserSettings::default()
            };
            let json = serde_json::to_value(settings).unwrap();
            assert_eq!(json["folded"], json!(["net_worth"]));
        }

        #[test]
        fn from_key_refuses_unknown() {
            assert_eq!(SummarySection::from_key("pies"), None);
        }
    }

    #[test]
    fn old_json_without_the_new_keys_loads_the_defaults() {
        let settings = read(json!({
            "start_page": "entry",
            "pie_slices": 4,
            "theme": "light",
            "colors": {},
            "amount_words": ["Venmo"],
        }));
        assert_eq!(
            (settings.folded, settings.checklist_hidden),
            (Vec::new(), false)
        );
    }

    #[test]
    fn round_trips_through_json() {
        let settings = UserSettings {
            start_page: StartPage::Lookahead,
            pie_slices: 3,
            theme: Theme::Light,
            colors: Palette {
                accent: Some(Rgb::from_u32(0x00b7_e1cd)),
                ..Palette::default()
            },
            amount_words: vec!["Venmo".into(), "Square".into()],
            folded: vec![SummarySection::Chart, SummarySection::Year],
            checklist_hidden: true,
            upcoming_days: Some(30),
            track_new_accounts: false,
        };
        let json = serde_json::to_value(&settings).unwrap();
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
            assert_eq!(StartPage::ALL[3], StartPage::Repeats);
        }

        #[test]
        fn from_key_reads_old_details_as_summary() {
            assert_eq!(StartPage::from_key("details"), Some(StartPage::Summary));
        }

        #[test]
        fn all_has_nine_pages_without_details() {
            assert_eq!(
                StartPage::ALL.map(StartPage::key),
                [
                    "summary",
                    "entry",
                    "lookahead",
                    "repeats",
                    "categories",
                    "accounts",
                    "transactions",
                    "import",
                    "settings"
                ]
            );
        }

        #[test]
        fn stored_details_start_page_loads_as_summary() {
            assert_eq!(
                read(json!({ "start_page": "details", "theme": "dark" })),
                UserSettings {
                    start_page: StartPage::Summary,
                    theme: Theme::Dark,
                    ..UserSettings::default()
                }
            );
        }

        #[test]
        fn old_details_start_page_saves_as_summary() {
            let settings = read(json!({ "start_page": "details" }));
            assert_eq!(
                serde_json::to_value(&settings).unwrap()["start_page"],
                json!("summary")
            );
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
