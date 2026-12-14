//! Repeating transactions entered on the Entry page and kept as a repeat.
//!
//! A [`Schedule`] repeats a transaction every `every` days, weeks, months or
//! years from its first date, until an end date or (with no end date) for
//! ever. Occurrences are saved as real transactions up to [`horizon`]: 12
//! months ([`HORIZON_MONTHS`]) after today, and more are added as time passes.

use chrono::{Days, Months, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::dates::format_date;

/// Most transactions one schedule may create at once, so a typo such as a
/// daily repeat starting years ago can't flood the database.
pub const MAX_OCCURRENCES: usize = 1_000;

/// How many months after today a repeat's transactions are generated.
pub const HORIZON_MONTHS: u32 = 12;

/// The last day a repeat's transactions are generated through on `today`:
/// [`HORIZON_MONTHS`] months later (the month's last day when shorter).
///
/// ```
/// # use chrono::NaiveDate;
/// let today = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
/// assert_eq!(
///     txn_core::schedule::horizon(today),
///     NaiveDate::from_ymd_opt(2027, 12, 10).unwrap()
/// );
/// ```
#[must_use]
pub fn horizon(today: NaiveDate) -> NaiveDate {
    today
        .checked_add_months(Months::new(HORIZON_MONTHS))
        .unwrap_or(NaiveDate::MAX)
}

/// The unit a [`Schedule`] repeats by. Serialized in lower case (`"day"`,
/// `"week"`, `"month"`, `"year"`), as stored in the database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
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

    /// `"day"`, `"week"`, `"month"` or `"year"`: the stored form.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
            Self::Year => "year",
        }
    }

    /// The interval named `label` (or its key), ignoring case.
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
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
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
    /// The schedule would create more than [`MAX_OCCURRENCES`] transactions
    /// at once.
    #[error(
        "the repeat would create more than {MAX_OCCURRENCES} transactions; choose a later start or an earlier end date"
    )]
    TooMany,
}

/// How a transaction repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Schedule {
    /// How many intervals apart occurrences are; at least 1.
    pub every: u32,
    /// The unit.
    pub interval: Interval,
    /// Last day an occurrence may fall on; `None` means no end.
    #[serde(default)]
    pub until: Option<NaiveDate>,
}

impl Schedule {
    /// Checks the schedule can be used from `start`.
    ///
    /// # Errors
    ///
    /// [`ScheduleError::BadPeriod`] for `every == 0`, or
    /// [`ScheduleError::EndBeforeStart`] when `until` is before `start`.
    pub fn validate(&self, start: NaiveDate) -> Result<(), ScheduleError> {
        if self.every == 0 {
            return Err(ScheduleError::BadPeriod);
        }
        match self.until {
            Some(end) if end < start => Err(ScheduleError::EndBeforeStart { start, end }),
            _ => Ok(()),
        }
    }

    /// Every occurrence anchored at `start` (included), through `until`,
    /// without limit when there is no end. Stops at the end of the calendar.
    pub(crate) fn occurrences(&self, start: NaiveDate) -> impl Iterator<Item = NaiveDate> + '_ {
        // A zero period would repeat `start` for ever.
        let last_n = if self.every == 0 { 0 } else { u32::MAX };
        (0..=last_n)
            .map_while(move |n| self.interval.nth(start, self.every, n))
            .take_while(|date| self.until.is_none_or(|end| *date <= end))
    }

    /// Occurrences anchored at `start`, strictly after `after` (when given)
    /// and on or before the earlier of `until` and `through`.
    ///
    /// ```
    /// # use chrono::NaiveDate;
    /// use txn_core::schedule::{Interval, Schedule};
    ///
    /// let day = |m, d| NaiveDate::from_ymd_opt(2026, m, d).unwrap();
    /// let weekly = Schedule { every: 1, interval: Interval::Week, until: None };
    /// let dates = weekly.dates_in(day(12, 3), Some(day(12, 3)), day(12, 31)).unwrap();
    /// assert_eq!(dates, [day(12, 10), day(12, 17), day(12, 24), day(12, 31)]);
    /// ```
    ///
    /// # Errors
    ///
    /// As [`Schedule::validate`], or [`ScheduleError::TooMany`] for more than
    /// [`MAX_OCCURRENCES`] dates.
    pub fn dates_in(
        &self,
        start: NaiveDate,
        after: Option<NaiveDate>,
        through: NaiveDate,
    ) -> Result<Vec<NaiveDate>, ScheduleError> {
        self.validate(start)?;
        let dates: Vec<NaiveDate> = self
            .occurrences(start)
            .skip_while(|date| after.is_some_and(|after| *date <= after))
            .take_while(|date| *date <= through)
            .take(MAX_OCCURRENCES + 1)
            .collect();
        if dates.len() > MAX_OCCURRENCES {
            return Err(ScheduleError::TooMany);
        }
        Ok(dates)
    }

    /// The first occurrence anchored at `start` on or after `date`; `None`
    /// once the schedule has ended.
    #[must_use]
    pub fn next_on_or_after(&self, start: NaiveDate, date: NaiveDate) -> Option<NaiveDate> {
        self.occurrences(start).find(|d| *d >= date)
    }

    /// `"every month"`, `"every 2 weeks"`.
    #[must_use]
    pub fn every_text(&self) -> String {
        let unit = self.interval.key();
        if self.every == 1 {
            format!("every {unit}")
        } else {
            format!("every {} {unit}s", self.every)
        }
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

    mod dates_in {
        use super::*;

        #[test]
        fn from_the_start_through_a_date() {
            let dates = schedule(1, Interval::Week, None)
                .dates_in(date(2026, 12, 10), None, date(2026, 12, 31))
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
        fn after_is_excluded() {
            let dates = schedule(1, Interval::Week, None)
                .dates_in(
                    date(2026, 12, 10),
                    Some(date(2026, 12, 17)),
                    date(2026, 12, 31),
                )
                .unwrap();
            assert_eq!(dates, [date(2026, 12, 24), date(2026, 12, 31)]);
        }

        #[test]
        fn after_between_occurrences_starts_at_the_next() {
            let dates = schedule(1, Interval::Week, None)
                .dates_in(
                    date(2026, 12, 10),
                    Some(date(2026, 12, 20)),
                    date(2026, 12, 31),
                )
                .unwrap();
            assert_eq!(dates, [date(2026, 12, 24), date(2026, 12, 31)]);
        }

        #[test]
        fn until_before_through_ends_it() {
            let dates = schedule(2, Interval::Day, Some(date(2026, 11, 30)))
                .dates_in(date(2026, 11, 25), None, date(2027, 1, 1))
                .unwrap();
            assert_eq!(
                dates,
                [date(2026, 11, 25), date(2026, 11, 27), date(2026, 11, 29)]
            );
        }

        #[test]
        fn until_is_included() {
            let dates = schedule(1, Interval::Day, Some(date(2026, 11, 26)))
                .dates_in(date(2026, 11, 25), None, date(2027, 1, 1))
                .unwrap();
            assert_eq!(dates.last(), Some(&date(2026, 11, 26)));
        }

        #[test]
        fn through_before_start_is_empty() {
            let dates = schedule(1, Interval::Day, None)
                .dates_in(date(2026, 11, 25), None, date(2026, 11, 1))
                .unwrap();
            assert_eq!(dates.len(), 0);
        }

        #[test]
        fn monthly_on_the_31st_counts_from_the_anchor() {
            let dates = schedule(1, Interval::Month, None)
                .dates_in(
                    date(2027, 1, 31),
                    Some(date(2027, 1, 31)),
                    date(2027, 4, 30),
                )
                .unwrap();
            assert_eq!(
                dates,
                [date(2027, 2, 28), date(2027, 3, 31), date(2027, 4, 30)]
            );
        }

        #[test]
        fn yearly_on_leap_day() {
            let dates = schedule(1, Interval::Year, None)
                .dates_in(date(2028, 2, 29), None, date(2029, 12, 31))
                .unwrap();
            assert_eq!(dates, [date(2028, 2, 29), date(2029, 2, 28)]);
        }

        #[test]
        fn zero_period_is_refused() {
            assert_eq!(
                schedule(0, Interval::Day, None).dates_in(
                    date(2026, 11, 25),
                    None,
                    date(2026, 12, 1)
                ),
                Err(ScheduleError::BadPeriod)
            );
        }

        #[test]
        fn end_before_start_is_refused() {
            assert_eq!(
                schedule(1, Interval::Day, Some(date(2026, 11, 1))).dates_in(
                    date(2026, 11, 25),
                    None,
                    date(2026, 12, 1)
                ),
                Err(ScheduleError::EndBeforeStart {
                    start: date(2026, 11, 25),
                    end: date(2026, 11, 1)
                })
            );
        }

        #[test]
        fn too_many_occurrences_are_refused() {
            assert_eq!(
                schedule(1, Interval::Day, None).dates_in(date(2026, 1, 1), None, date(2030, 1, 1)),
                Err(ScheduleError::TooMany)
            );
        }

        #[test]
        fn exactly_the_limit_is_allowed() {
            let start = date(2026, 1, 1);
            let through = start
                .checked_add_days(Days::new(u64::try_from(MAX_OCCURRENCES).unwrap() - 1))
                .unwrap();
            assert_eq!(
                schedule(1, Interval::Day, None)
                    .dates_in(start, None, through)
                    .unwrap()
                    .len(),
                MAX_OCCURRENCES
            );
        }

        #[test]
        fn the_limit_counts_only_dates_after_after() {
            let dates = schedule(1, Interval::Day, None)
                .dates_in(date(2020, 1, 1), Some(date(2026, 1, 1)), date(2026, 1, 3))
                .unwrap();
            assert_eq!(dates, [date(2026, 1, 2), date(2026, 1, 3)]);
        }
    }

    #[test]
    fn horizon_is_twelve_months_on() {
        assert_eq!(horizon(date(2026, 12, 14)), date(2027, 12, 14));
    }

    #[test]
    fn horizon_from_leap_day_is_the_last_of_february() {
        assert_eq!(horizon(date(2028, 2, 29)), date(2029, 2, 28));
    }

    #[test]
    fn next_on_or_after_includes_the_day_itself() {
        let monthly = schedule(1, Interval::Month, None);
        assert_eq!(
            monthly.next_on_or_after(date(2026, 1, 10), date(2026, 3, 10)),
            Some(date(2026, 3, 10))
        );
    }

    #[test]
    fn next_on_or_after_is_none_once_ended() {
        let monthly = schedule(1, Interval::Month, Some(date(2026, 2, 10)));
        assert_eq!(
            monthly.next_on_or_after(date(2026, 1, 10), date(2026, 3, 1)),
            None
        );
    }

    #[test]
    fn every_text_for_one() {
        assert_eq!(
            schedule(1, Interval::Month, None).every_text(),
            "every month"
        );
    }

    #[test]
    fn every_text_for_several() {
        assert_eq!(
            schedule(2, Interval::Week, None).every_text(),
            "every 2 weeks"
        );
    }

    #[test]
    fn interval_from_label_ignores_case() {
        assert_eq!(Interval::from_label(" week "), Some(Interval::Week));
    }

    #[test]
    fn interval_serializes_as_its_key() {
        assert_eq!(
            serde_json::to_string(&Interval::Month).unwrap(),
            "\"month\""
        );
    }

    #[test]
    fn schedule_without_until_reads_as_no_end() {
        let rule: Schedule = serde_json::from_str(r#"{"every":1,"interval":"day"}"#).unwrap();
        assert_eq!(rule.until, None);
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
