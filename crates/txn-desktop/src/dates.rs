//! Conversions between `chrono` dates (used by `txn-core`) and `jiff` dates
//! (used by gpui-component's date picker).
//!
//! Dates shown as text use [`txn_core::format_date`]; the picker formats its
//! own label with [`PICKER_DATE_FORMAT`], which matches it.

use chrono::{Datelike, NaiveDate};
use jiff::civil;

/// `jiff` `strftime` pattern for date pickers, rendering dates exactly like
/// [`txn_core::format_date`] (`M/D/YYYY`, e.g. `1/5/2026`).
pub const PICKER_DATE_FORMAT: &str = "%-m/%-d/%Y";

/// Converts a `chrono` date into the date picker's `jiff` date.
///
/// Returns `None` for years outside `jiff`'s supported range (-9999..=9999).
pub fn to_civil(date: NaiveDate) -> Option<civil::Date> {
    let year = i16::try_from(date.year()).ok()?;
    let month = i8::try_from(date.month()).ok()?;
    let day = i8::try_from(date.day()).ok()?;
    civil::Date::new(year, month, day).ok()
}

/// Converts a date picker date back into a `chrono` date.
pub fn from_civil(date: civil::Date) -> Option<NaiveDate> {
    let month = u32::try_from(date.month()).ok()?;
    let day = u32::try_from(date.day()).ok()?;
    NaiveDate::from_ymd_opt(i32::from(date.year()), month, day)
}

/// Today's date in the local time zone.
pub fn today() -> NaiveDate {
    chrono::Local::now().date_naive()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::date;

    mod to_civil {
        use super::*;

        #[test]
        fn keeps_year_month_and_day() {
            assert_eq!(
                to_civil(date(2026, 11, 24)),
                Some(civil::date(2026, 11, 24))
            );
        }

        #[test]
        fn returns_none_for_year_beyond_jiff_range() {
            assert_eq!(to_civil(date(10_000, 1, 1)), None);
        }
    }

    mod from_civil {
        use super::*;

        #[test]
        fn keeps_year_month_and_day() {
            assert_eq!(
                from_civil(civil::date(2024, 2, 29)),
                Some(date(2024, 2, 29))
            );
        }
    }

    mod picker_date_format {
        use super::*;

        #[test]
        fn matches_core_format_date() {
            let shown = civil::date(2026, 1, 5)
                .strftime(PICKER_DATE_FORMAT)
                .to_string();
            assert_eq!(shown, txn_core::format_date(date(2026, 1, 5)));
        }
    }
}
