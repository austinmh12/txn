//! Repeating transactions entered on the Entry page.
//!
//! A [`Schedule`] repeats a transaction every `every` days, weeks, months or
//! years from its date until an end date, which defaults to the end of the
//! transaction's year. Every occurrence is saved as its own transaction.

use chrono::{Datelike, Days, Months, NaiveDate};

use crate::dates::format_date;
use crate::messages::plural;

/// Most transactions one schedule may create, so a typo such as a daily
/// repeat ending years away can't flood the database.
pub const MAX_OCCURRENCES: usize = 1_000;

/// The unit a [`Schedule`] repeats by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Interval {
    /// Every N days.
    Day,
    /// Every N weeks.
    Week,
    /// Every N months, on the same day of the month (or the month's last
    /// day when it is shorter).
    Month,
    /// Every N years.
    Year,
}

impl Interval {
    /// Every interval, shortest first.
    pub const ALL: [Self; 4] = [Self::Day, Self::Week, Self::Month, Self::Year];

    /// `"Day"`, `"Week"`, `"Month"` or `"Year"`.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Day => "Day",
            Self::Week => "Week",
            Self::Month => "Month",
            Self::Year => "Year",
        }
    }

    /// The interval named `label`, ignoring case.
    #[must_use]
    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|interval| interval.label().eq_ignore_ascii_case(label.trim()))
    }

    /// The `n`th occurrence after `start`, `every` intervals apart; `None`
    /// past the end of the calendar.
    fn nth(self, start: NaiveDate, every: u32, n: u32) -> Option<NaiveDate> {
        let steps = every.checked_mul(n)?;
        match self {
            Self::Day => start.checked_add_days(Days::new(u64::from(steps))),
            Self::Week => start.checked_add_days(Days::new(u64::from(steps) * 7)),
            // Counting from the start keeps the 31st on the 31st after a
            // short month instead of drifting to the 28th.
            Self::Month => start.checked_add_months(Months::new(steps)),
            Self::Year => start.checked_add_months(Months::new(steps.checked_mul(12)?)),
        }
    }
}

/// Why a schedule can't be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScheduleError {
    /// The period is not a whole number of at least 1.
    #[error("repeat every must be a whole number of at least 1")]
    BadPeriod,
    /// The end date text is not a date.
    #[error("\"{0}\" is not an end date")]
    BadEndDate(String),
    /// The end date is before the transaction's date.
    #[error("the end date {} is before the transaction date {}", format_date(*.end), format_date(*.start))]
    EndBeforeStart {
        /// Transaction date.
        start: NaiveDate,
        /// End date.
        end: NaiveDate,
    },
    /// The schedule would create more than [`MAX_OCCURRENCES`] transactions.
    #[error(
        "the repeat would create more than {MAX_OCCURRENCES} transactions; choose an earlier end date"
    )]
    TooMany,
}

/// How a transaction repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Schedule {
    /// How many intervals apart occurrences are; at least 1.
    pub every: u32,
    /// The unit.
    pub interval: Interval,
    /// Last day an occurrence may fall on; `None` means the end of the
    /// starting date's year.
    pub until: Option<NaiveDate>,
}

impl Schedule {
    /// The last day an occurrence may fall on.
    #[must_use]
    pub fn end(&self, start: NaiveDate) -> NaiveDate {
        self.until.unwrap_or_else(|| end_of_year(start))
    }

    /// Every occurrence from `start` (included) through [`Schedule::end`].
    ///
    /// ```
    /// # use chrono::NaiveDate;
    /// use txn_core::schedule::{Interval, Schedule};
    ///
    /// let day = |m, d| NaiveDate::from_ymd_opt(2026, m, d).unwrap();
    /// let weekly = Schedule { every: 1, interval: Interval::Week, until: None };
    /// let dates = weekly.dates(day(12, 10)).unwrap();
    /// assert_eq!(dates, [day(12, 10), day(12, 17), day(12, 24), day(12, 31)]);
    /// ```
    ///
    /// # Errors
    ///
    /// [`ScheduleError::BadPeriod`] for `every == 0`,
    /// [`ScheduleError::EndBeforeStart`] or [`ScheduleError::TooMany`].
    pub fn dates(&self, start: NaiveDate) -> Result<Vec<NaiveDate>, ScheduleError> {
        if self.every == 0 {
            return Err(ScheduleError::BadPeriod);
        }
        let end = self.end(start);
        if end < start {
            return Err(ScheduleError::EndBeforeStart { start, end });
        }
        let mut dates = Vec::new();
        for n in 0.. {
            match self.interval.nth(start, self.every, n) {
                Some(date) if date <= end => {
                    if dates.len() == MAX_OCCURRENCES {
                        return Err(ScheduleError::TooMany);
                    }
                    dates.push(date);
                }
                _ => break,
            }
        }
        Ok(dates)
    }
}

/// December 31 of `date`'s year.
#[must_use]
pub fn end_of_year(date: NaiveDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(date.year(), 12, 31).unwrap_or(date)
}

/// Note shown under the repeat options, e.g.
/// `Saves 4 transactions: 12/10/2026 to 12/31/2026`.
#[must_use]
pub fn dates_note(dates: &[NaiveDate]) -> String {
    match (dates.first(), dates.last()) {
        (Some(first), Some(last)) if dates.len() > 1 => format!(
            "Saves {}: {} to {}",
            plural(dates.len(), "transaction"),
            format_date(*first),
            format_date(*last)
        ),
        (Some(first), _) => format!("Saves 1 transaction on {}", format_date(*first)),
        _ => "Saves nothing".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::date;

    fn schedule(every: u32, interval: Interval, until: Option<NaiveDate>) -> Schedule {
        Schedule {
            every,
            interval,
            until,
        }
    }

    mod dates {
        use super::*;

        #[test]
        fn weekly_without_end_runs_to_the_end_of_the_year() {
            let dates = schedule(1, Interval::Week, None)
                .dates(date(2026, 12, 10))
                .unwrap();
            assert_eq!(
                dates,
                [
                    date(2026, 12, 10),
                    date(2026, 12, 17),
                    date(2026, 12, 24),
                    date(2026, 12, 31)
                ]
            );
        }

        #[test]
        fn every_two_days_until_an_end_date() {
            let dates = schedule(2, Interval::Day, Some(date(2026, 11, 30)))
                .dates(date(2026, 11, 25))
                .unwrap();
            assert_eq!(
                dates,
                [date(2026, 11, 25), date(2026, 11, 27), date(2026, 11, 29)]
            );
        }

        #[test]
        fn end_date_is_included() {
            let dates = schedule(1, Interval::Day, Some(date(2026, 11, 26)))
                .dates(date(2026, 11, 25))
                .unwrap();
            assert_eq!(dates.last(), Some(&date(2026, 11, 26)));
        }

        #[test]
        fn monthly_on_the_31st_uses_the_last_day_of_short_months() {
            let dates = schedule(1, Interval::Month, Some(date(2027, 3, 31)))
                .dates(date(2027, 1, 31))
                .unwrap();
            assert_eq!(
                dates,
                [date(2027, 1, 31), date(2027, 2, 28), date(2027, 3, 31)]
            );
        }

        #[test]
        fn quarterly() {
            let dates = schedule(3, Interval::Month, None)
                .dates(date(2026, 1, 15))
                .unwrap();
            assert_eq!(
                dates,
                [
                    date(2026, 1, 15),
                    date(2026, 4, 15),
                    date(2026, 7, 15),
                    date(2026, 10, 15)
                ]
            );
        }

        #[test]
        fn yearly_on_leap_day() {
            let dates = schedule(1, Interval::Year, Some(date(2029, 12, 31)))
                .dates(date(2028, 2, 29))
                .unwrap();
            assert_eq!(dates, [date(2028, 2, 29), date(2029, 2, 28)]);
        }

        #[test]
        fn yearly_without_end_is_just_the_start() {
            let dates = schedule(1, Interval::Year, None)
                .dates(date(2026, 11, 25))
                .unwrap();
            assert_eq!(dates, [date(2026, 11, 25)]);
        }

        #[test]
        fn zero_period_is_refused() {
            assert_eq!(
                schedule(0, Interval::Day, None).dates(date(2026, 11, 25)),
                Err(ScheduleError::BadPeriod)
            );
        }

        #[test]
        fn end_before_start_is_refused() {
            assert_eq!(
                schedule(1, Interval::Day, Some(date(2026, 11, 1))).dates(date(2026, 11, 25)),
                Err(ScheduleError::EndBeforeStart {
                    start: date(2026, 11, 25),
                    end: date(2026, 11, 1)
                })
            );
        }

        #[test]
        fn too_many_occurrences_are_refused() {
            assert_eq!(
                schedule(1, Interval::Day, Some(date(2030, 1, 1))).dates(date(2026, 1, 1)),
                Err(ScheduleError::TooMany)
            );
        }

        #[test]
        fn exactly_the_limit_is_allowed() {
            let start = date(2026, 1, 1);
            let until = start
                .checked_add_days(Days::new(u64::try_from(MAX_OCCURRENCES).unwrap() - 1))
                .unwrap();
            assert_eq!(
                schedule(1, Interval::Day, Some(until))
                    .dates(start)
                    .unwrap()
                    .len(),
                MAX_OCCURRENCES
            );
        }
    }

    #[test]
    fn interval_from_label_ignores_case() {
        assert_eq!(Interval::from_label(" week "), Some(Interval::Week));
    }

    #[test]
    fn note_names_count_and_range() {
        assert_eq!(
            dates_note(&[date(2026, 12, 10), date(2026, 12, 17)]),
            "Saves 2 transactions: 12/10/2026 to 12/17/2026"
        );
    }

    #[test]
    fn note_for_a_single_date() {
        assert_eq!(
            dates_note(&[date(2026, 12, 10)]),
            "Saves 1 transaction on 12/10/2026"
        );
    }

    #[test]
    fn end_before_start_message() {
        let error = ScheduleError::EndBeforeStart {
            start: date(2026, 11, 25),
            end: date(2026, 11, 1),
        };
        assert_eq!(
            error.to_string(),
            "the end date 11/1/2026 is before the transaction date 11/25/2026"
        );
    }
}
