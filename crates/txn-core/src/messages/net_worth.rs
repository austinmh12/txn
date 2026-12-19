//! Messages for the Summary page's Net worth chart.

use chrono::NaiveDate;

use super::budgets::short_month;
use super::change_text;
use crate::dates::format_date;
use crate::money::Money;
use crate::summary::Month;

/// Heading of the Net worth section (and its jump bar and Settings label).
pub const NET_WORTH_TITLE: &str = "Net worth";

/// Note under the Net worth heading: what the line shows.
pub const NET_WORTH_HINT: &str = "The total of your tracked accounts at the end of each \
month, up to today.";

/// A month on the Net worth chart's x axis: `"Jan 2026"`.
#[must_use]
pub fn net_worth_month(month: Month) -> String {
    short_month(month)
}

/// The Net worth panel's heading: `"Net worth · Jan 2025 – Dec 2026"`, or
/// `"Net worth · Dec 2026"` when only one month is charted.
#[must_use]
pub fn net_worth_title(first: Month, last: Month) -> String {
    if first == last {
        format!("{NET_WORTH_TITLE} · {}", short_month(last))
    } else {
        format!(
            "{NET_WORTH_TITLE} · {} – {}",
            short_month(first),
            short_month(last)
        )
    }
}

/// Hover text of one point of the Net worth chart. A past month reads
/// `"End of Nov 2026: $12,345.67 · ▲ $200.00 vs Oct 2026"`; the current
/// month, taken today, `"Today (12/19/2026): $12,345.67 · ▼ $50.00 vs Nov
/// 2026"`. The comparison is left off for the first point (`previous` is
/// `None`).
#[must_use]
pub fn net_worth_point(
    month: Month,
    taken: NaiveDate,
    total: Money,
    today: NaiveDate,
    previous: Option<(Month, Money)>,
) -> String {
    let when = if taken == today {
        format!("Today ({})", format_date(taken))
    } else {
        format!("End of {}", short_month(month))
    };
    match previous {
        Some((month, before)) => format!(
            "{when}: {total} · {} vs {}",
            change_text(total, before),
            short_month(month)
        ),
        None => format!("{when}: {total}"),
    }
}

/// The line under the Net worth heading: `"$12,345.67 now · ▲ $2,000.00
/// since Jan 2025"` (just `"$12,345.67 now"` with one month charted).
#[must_use]
pub fn net_worth_line(now: Money, since: Option<(Month, Money)>) -> String {
    match since {
        Some((month, then)) => format!(
            "{now} now · {} since {}",
            change_text(now, then),
            short_month(month)
        ),
        None => format!("{now} now"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::date;

    fn month(year: i32, number: u32) -> Month {
        Month::new(year, number).unwrap()
    }

    #[test]
    fn title_names_the_first_and_last_month() {
        assert_eq!(
            net_worth_title(month(2025, 1), month(2026, 12)),
            "Net worth · Jan 2025 – Dec 2026"
        );
    }

    #[test]
    fn title_of_one_month_names_it_once() {
        assert_eq!(
            net_worth_title(month(2026, 12), month(2026, 12)),
            "Net worth · Dec 2026"
        );
    }

    #[test]
    fn past_point_says_end_of_month_and_change() {
        let text = net_worth_point(
            month(2026, 11),
            date(2026, 11, 30),
            Money::from_cents(1_234_567),
            date(2026, 12, 19),
            Some((month(2026, 10), Money::from_cents(1_214_567))),
        );
        assert_eq!(text, "End of Nov 2026: $12,345.67 · ▲ $200.00 vs Oct 2026");
    }

    #[test]
    fn todays_point_says_today() {
        let text = net_worth_point(
            month(2026, 12),
            date(2026, 12, 19),
            Money::from_cents(10_000),
            date(2026, 12, 19),
            Some((month(2026, 11), Money::from_cents(15_000))),
        );
        assert_eq!(text, "Today (12/19/2026): $100.00 · ▼ $50.00 vs Nov 2026");
    }

    #[test]
    fn first_point_has_no_comparison() {
        let text = net_worth_point(
            month(2025, 1),
            date(2025, 1, 31),
            Money::from_cents(10_000),
            date(2026, 12, 19),
            None,
        );
        assert_eq!(text, "End of Jan 2025: $100.00");
    }

    #[test]
    fn line_gives_now_and_change_since_the_first_month() {
        assert_eq!(
            net_worth_line(
                Money::from_cents(1_234_567),
                Some((month(2025, 1), Money::from_cents(1_034_567)))
            ),
            "$12,345.67 now · ▲ $2,000.00 since Jan 2025"
        );
    }

    #[test]
    fn line_of_one_month_is_just_now() {
        assert_eq!(net_worth_line(Money::from_cents(500), None), "$5.00 now");
    }
}
