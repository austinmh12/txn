//! Syncing with the database: reloading everything so changes saved by
//! another interface (or another copy of this one) show up.
//!
//! Every interface has a Sync action that reloads straight away, and reloads
//! on its own every few minutes. The number of minutes is a saved setting,
//! typed by the user and checked with [`parse_minutes`]; a missing or
//! unreadable saved value falls back to [`DEFAULT_MINUTES`] via
//! [`minutes_or_default`].

use std::time::Duration;

use thiserror::Error;

/// Minutes between automatic syncs when nothing else is saved.
pub const DEFAULT_MINUTES: u32 = 60;

/// Shortest allowed time between automatic syncs, in minutes.
pub const MIN_MINUTES: u32 = 1;

/// Longest allowed time between automatic syncs, in minutes.
pub const MAX_MINUTES: u32 = 60;

/// Status line shown after a sync the user asked for.
pub const SYNCED: &str = "Synced with the database";

/// Why the typed sync interval was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("Sync every must be a whole number of minutes from {MIN_MINUTES} to {MAX_MINUTES}")]
pub struct MinutesError;

/// Parses the "Sync every … minutes" input: a whole number from
/// [`MIN_MINUTES`] to [`MAX_MINUTES`], ignoring surrounding spaces.
///
/// # Errors
///
/// [`MinutesError`] for blank, non-numeric or out-of-range input.
pub fn parse_minutes(text: &str) -> Result<u32, MinutesError> {
    text.trim()
        .parse::<u32>()
        .ok()
        .filter(|minutes| (MIN_MINUTES..=MAX_MINUTES).contains(minutes))
        .ok_or(MinutesError)
}

/// A saved interval, or [`DEFAULT_MINUTES`] when it is missing or invalid,
/// so a hand-edited settings file never stops the app.
#[must_use]
pub fn minutes_or_default(saved: Option<&str>) -> u32 {
    saved
        .and_then(|text| parse_minutes(text).ok())
        .unwrap_or(DEFAULT_MINUTES)
}

/// `minutes` brought into the allowed range, [`MIN_MINUTES`] to
/// [`MAX_MINUTES`], for a stored number that may have been edited by hand.
#[must_use]
pub fn clamp_minutes(minutes: u32) -> u32 {
    minutes.clamp(MIN_MINUTES, MAX_MINUTES)
}

/// Status line after the user saves a new interval, e.g.
/// `"Syncing with the database every 15 minutes"`.
#[must_use]
pub fn interval_set(minutes: u32) -> String {
    format!(
        "Syncing with the database every {}",
        crate::messages::plural(usize::try_from(minutes).unwrap_or(usize::MAX), "minute")
    )
}

/// The time between automatic syncs for an interval in minutes.
#[must_use]
pub fn interval(minutes: u32) -> Duration {
    Duration::from_secs(u64::from(minutes) * 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    mod parse_minutes {
        use super::*;

        #[test]
        fn accepts_a_whole_number() {
            assert_eq!(parse_minutes("15"), Ok(15));
        }

        #[test]
        fn ignores_surrounding_spaces() {
            assert_eq!(parse_minutes(" 5 "), Ok(5));
        }

        #[test]
        fn accepts_the_minimum() {
            assert_eq!(parse_minutes("1"), Ok(MIN_MINUTES));
        }

        #[test]
        fn accepts_the_maximum() {
            assert_eq!(parse_minutes("60"), Ok(MAX_MINUTES));
        }

        #[test]
        fn refuses_zero() {
            assert_eq!(parse_minutes("0"), Err(MinutesError));
        }

        #[test]
        fn refuses_more_than_the_maximum() {
            assert_eq!(parse_minutes("61"), Err(MinutesError));
        }

        #[test]
        fn refuses_blank() {
            assert_eq!(parse_minutes(""), Err(MinutesError));
        }

        #[test]
        fn refuses_negative() {
            assert_eq!(parse_minutes("-5"), Err(MinutesError));
        }

        #[test]
        fn refuses_decimals() {
            assert_eq!(parse_minutes("2.5"), Err(MinutesError));
        }

        #[test]
        fn error_names_the_range() {
            assert_eq!(
                MinutesError.to_string(),
                "Sync every must be a whole number of minutes from 1 to 60"
            );
        }
    }

    mod minutes_or_default {
        use super::*;

        #[test]
        fn uses_a_valid_saved_value() {
            assert_eq!(minutes_or_default(Some("10")), 10);
        }

        #[test]
        fn defaults_when_missing() {
            assert_eq!(minutes_or_default(None), DEFAULT_MINUTES);
        }

        #[test]
        fn defaults_when_invalid() {
            assert_eq!(minutes_or_default(Some("soon")), DEFAULT_MINUTES);
        }

        #[test]
        fn defaults_when_out_of_range() {
            assert_eq!(minutes_or_default(Some("90")), DEFAULT_MINUTES);
        }
    }

    mod clamp_minutes {
        use super::*;

        #[test]
        fn keeps_a_value_in_range() {
            assert_eq!(clamp_minutes(15), 15);
        }

        #[test]
        fn raises_zero_to_the_minimum() {
            assert_eq!(clamp_minutes(0), MIN_MINUTES);
        }

        #[test]
        fn lowers_a_large_value_to_the_maximum() {
            assert_eq!(clamp_minutes(600), MAX_MINUTES);
        }
    }

    mod interval_set {
        use super::*;

        #[test]
        fn names_the_minutes() {
            assert_eq!(
                interval_set(15),
                "Syncing with the database every 15 minutes"
            );
        }

        #[test]
        fn uses_the_singular_for_one_minute() {
            assert_eq!(interval_set(1), "Syncing with the database every 1 minute");
        }
    }

    #[test]
    fn default_is_sixty_minutes() {
        assert_eq!(DEFAULT_MINUTES, 60);
    }

    #[test]
    fn interval_is_in_minutes() {
        assert_eq!(interval(5), Duration::from_secs(300));
    }
}
