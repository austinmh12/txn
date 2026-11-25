//! Date input parsing shared by every interface.

use chrono::NaiveDate;

/// Parses a typed date as `YYYY-MM-DD` (ISO, as produced by HTML date
/// inputs) or `M/D/YYYY` (as shown in the user's spreadsheet).
///
/// ```
/// # use chrono::NaiveDate;
/// let expected = NaiveDate::from_ymd_opt(2026, 11, 24);
/// assert_eq!(txn_core::parse_date("11/24/2026"), expected);
/// assert_eq!(txn_core::parse_date("2026-11-24"), expected);
/// ```
#[must_use]
pub fn parse_date(input: &str) -> Option<NaiveDate> {
    let input = input.trim();
    ["%Y-%m-%d", "%m/%d/%Y"]
        .iter()
        .find_map(|format| NaiveDate::parse_from_str(input, format).ok())
}

/// Formats a date for display the way the spreadsheet does: `M/D/YYYY`
/// without leading zeros (e.g. `12/6/2026`).
#[must_use]
pub fn format_date(date: NaiveDate) -> String {
    date.format("%-m/%-d/%Y").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::date;

    #[test]
    fn format_date_omits_leading_zeros() {
        assert_eq!(format_date(date(2026, 12, 6)), "12/6/2026");
    }

    #[test]
    fn format_date_round_trips_through_parse() {
        assert_eq!(
            parse_date(&format_date(date(2026, 1, 9))),
            Some(date(2026, 1, 9))
        );
    }

    #[test]
    fn reads_iso_format() {
        assert_eq!(parse_date("2026-11-24"), Some(date(2026, 11, 24)));
    }

    #[test]
    fn reads_us_format() {
        assert_eq!(parse_date("11/24/2026"), Some(date(2026, 11, 24)));
    }

    #[test]
    fn reads_us_format_without_leading_zeros() {
        assert_eq!(parse_date("1/5/2026"), Some(date(2026, 1, 5)));
    }

    #[test]
    fn ignores_surrounding_whitespace() {
        assert_eq!(parse_date(" 2026-11-24 "), Some(date(2026, 11, 24)));
    }

    #[test]
    fn rejects_impossible_date() {
        assert_eq!(parse_date("2026-02-30"), None);
    }

    #[test]
    fn rejects_partial_input() {
        assert_eq!(parse_date("11/24"), None);
    }
}
