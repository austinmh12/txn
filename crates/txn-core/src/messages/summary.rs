//! Messages for the Summary page: comparisons, section lines and folding.

use super::budgets::short_month;

use crate::money::Money;
use crate::settings::SummarySection;
use crate::summary::Month;

// ---- summary comparisons --------------------------------------------------

/// A comparison cell of the Summary month table, from the selected month's
/// `amount` and the `compared` month's: `"▲ $120.00"` for a rise, `"▼
/// $45.00"` for a fall, `"$0.00"` when both are the same non-zero amount and
/// `"—"` when both are zero.
#[must_use]
pub fn change_text(amount: Money, compared: Money) -> String {
    let change = amount - compared;
    if change.is_positive() {
        format!("▲ {change}")
    } else if change.is_negative() {
        format!("▼ {}", -change)
    } else if amount == Money::ZERO {
        "—".to_owned()
    } else {
        change.to_string()
    }
}

/// `change` as a whole percentage of `base` (rounded half away from zero):
/// `"+12%"`, `"−99%"` (a real minus sign), `"0%"` for no change, `"+0%"` for
/// a rise too small to round up. Empty when `base` is zero.
#[must_use]
pub fn percent_change(change: Money, base: Money) -> String {
    let base = i128::from(base.cents()).abs();
    if base == 0 {
        return String::new();
    }
    let size = i128::from(change.cents()).abs();
    let percent = (size * 200 + base) / (base * 2);
    let sign = match change.cents().signum() {
        1 => "+",
        -1 => "−",
        _ => "",
    };
    format!("{sign}{percent}%")
}

/// Explanation of a comparison cell: `"Nov 2026 $2,526.99 → Dec 2026 $26.99
/// (−99%)"`; `"Nov 2026 nothing → Dec 2026 $26.99"` when the compared month
/// is zero (and `"… → Dec 2026 nothing (−100%)"` the other way round);
/// `"Nothing in Nov 2026 or Dec 2026"` when both are.
#[must_use]
pub fn compare_explain(
    compared: Month,
    compared_amount: Money,
    month: Month,
    amount: Money,
) -> String {
    let (from, to) = (short_month(compared), short_month(month));
    let figure = |m: Money| {
        if m == Money::ZERO {
            "nothing".to_owned()
        } else {
            m.to_string()
        }
    };
    match (compared_amount == Money::ZERO, amount == Money::ZERO) {
        (true, true) => format!("Nothing in {from} or {to}"),
        (true, false) => format!("{from} nothing → {to} {amount}"),
        (false, _) => format!(
            "{from} {compared_amount} → {to} {} ({})",
            figure(amount),
            percent_change(amount - compared_amount, compared_amount)
        ),
    }
}

// ---- summary section lines ------------------------------------------------

/// Joins the pieces of a section line: `" · "`.
pub const SECTION_LINE_SEPARATOR: &str = " · ";

/// A section line's first piece: the section `heading` and the month's
/// total, e.g. `"Debit $748.46"`, `"Transfers out $400.00"`.
#[must_use]
pub fn section_total(heading: &str, amount: Money) -> String {
    format!("{heading} {amount}")
}

/// A section line's change against the compared month, whose column
/// heading is `vs` (`"vs Nov"`, [`Compare::heading`](crate::details::Compare::heading)):
/// `"▼ $5,250.95 vs Nov"`, `"▲ $200.00 vs Dec 2025"`, `"no change vs Nov"`
/// when both months moved the same non-zero amount. `None` when both are
/// zero.
#[must_use]
pub fn section_change(vs: &str, amount: Money, compared: Money) -> Option<String> {
    if amount == compared {
        return (amount != Money::ZERO).then(|| format!("no change {vs}"));
    }
    Some(format!("{} {vs}", change_text(amount, compared)))
}

/// A section line's budget piece: `"$2,324.83 left of $2,351.82"`, or
/// `"$45.00 over $2,351.82"` when more was spent than budgeted.
#[must_use]
pub fn section_budget(budget: Money, spent: Money) -> String {
    let left = budget - spent;
    if left.is_negative() {
        format!("{} over {budget}", -left)
    } else {
        format!("{left} left of {budget}")
    }
}

// ---- summary folding ------------------------------------------------------

/// Tooltip / accessible label of a Summary section heading's ▾/▸ toggle:
/// `"Fold this section"` when it is open, `"Unfold this section"` when
/// folded.
#[must_use]
pub const fn fold_toggle(folded: bool) -> &'static str {
    if folded {
        "Unfold this section"
    } else {
        "Fold this section"
    }
}

/// The ▾ mark of an open section heading.
pub const UNFOLDED_MARK: &str = "▾";

/// The ▸ mark of a folded section heading.
pub const FOLDED_MARK: &str = "▸";

/// Label before the Summary jump bar (Balances · Chart · Budgets · Month ·
/// Year, from [`SummarySection::label`]).
pub const JUMP_TO: &str = "Jump to";

/// Terminal Summary key hint for folding: `"f fold · u unfold all"`.
pub const FOLD_KEYS: &str = "f fold · u unfold all";

/// Terminal Summary page when every part (Balances, Month and Year) is
/// folded.
pub const ALL_PARTS_FOLDED: &str =
    "Every part of this page is folded. Press u to unfold them all (f folds the part in focus).";

/// Settings item listing the Summary sections to fold or unfold.
pub const FOLDED_SECTIONS_LABEL: &str = "Folded Summary sections";

/// Hint under the Settings item (terminal).
pub const FOLDED_SECTIONS_HINT: &str = "Space folds or unfolds the selected section";

/// Summary of the folded sections, in page order: `"None"`, `"Chart"`,
/// `"Chart and Year"`, `"Balances, Chart and Year"`.
#[must_use]
pub fn folded_sections(folded: &[SummarySection]) -> String {
    let labels: Vec<&str> = SummarySection::ALL
        .into_iter()
        .filter(|s| folded.contains(s))
        .map(SummarySection::label)
        .collect();
    match labels.split_last() {
        None => "None".to_owned(),
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(c: i64) -> Money {
        Money::from_cents(c)
    }

    fn month(y: i32, n: u32) -> Month {
        Month::new(y, n).unwrap()
    }

    #[test]
    fn change_up_has_an_up_arrow() {
        assert_eq!(change_text(m(20_000), m(8_000)), "▲ $120.00");
    }

    #[test]
    fn change_down_has_a_down_arrow_and_no_sign() {
        assert_eq!(change_text(m(5_500), m(10_000)), "▼ $45.00");
    }

    #[test]
    fn change_groups_thousands() {
        assert_eq!(change_text(m(150_000), m(0)), "▲ $1,500.00");
    }

    #[test]
    fn change_is_zero_when_equal_and_not_zero() {
        assert_eq!(change_text(m(500), m(500)), "$0.00");
    }

    #[test]
    fn change_is_a_dash_when_both_are_zero() {
        assert_eq!(change_text(m(0), m(0)), "—");
    }

    #[test]
    fn change_to_zero_is_down() {
        assert_eq!(change_text(m(0), m(4_500)), "▼ $45.00");
    }

    #[test]
    fn percent_of_a_rise() {
        assert_eq!(percent_change(m(1_200), m(10_000)), "+12%");
    }

    #[test]
    fn percent_of_a_fall_uses_a_minus_sign() {
        assert_eq!(percent_change(m(-250_000), m(252_699)), "−99%");
    }

    #[test]
    fn percent_rounds_half_up() {
        assert_eq!(percent_change(m(125), m(1_000)), "+13%");
    }

    #[test]
    fn percent_rounds_down_below_half() {
        assert_eq!(percent_change(m(-124), m(1_000)), "−12%");
    }

    #[test]
    fn percent_of_no_change_is_zero() {
        assert_eq!(percent_change(m(0), m(1_000)), "0%");
    }

    #[test]
    fn percent_of_a_tiny_change_keeps_its_sign() {
        assert_eq!(percent_change(m(1), m(1_000_000)), "+0%");
    }

    #[test]
    fn percent_can_pass_a_hundred() {
        assert_eq!(percent_change(m(30_000), m(10_000)), "+300%");
    }

    #[test]
    fn percent_without_a_base_is_empty() {
        assert_eq!(percent_change(m(100), m(0)), "");
    }

    #[test]
    fn explain_both_months() {
        assert_eq!(
            compare_explain(month(2026, 11), m(252_699), month(2026, 12), m(2_699)),
            "Nov 2026 $2,526.99 → Dec 2026 $26.99 (−99%)"
        );
    }

    #[test]
    fn explain_a_rise() {
        assert_eq!(
            compare_explain(month(2025, 12), m(10_000), month(2026, 12), m(11_200)),
            "Dec 2025 $100.00 → Dec 2026 $112.00 (+12%)"
        );
    }

    #[test]
    fn explain_when_the_compared_month_is_zero() {
        assert_eq!(
            compare_explain(month(2026, 11), m(0), month(2026, 12), m(2_699)),
            "Nov 2026 nothing → Dec 2026 $26.99"
        );
    }

    #[test]
    fn explain_when_the_month_is_zero() {
        assert_eq!(
            compare_explain(month(2026, 11), m(5_000), month(2026, 12), m(0)),
            "Nov 2026 $50.00 → Dec 2026 nothing (−100%)"
        );
    }

    #[test]
    fn explain_when_both_are_zero() {
        assert_eq!(
            compare_explain(month(2026, 11), m(0), month(2026, 12), m(0)),
            "Nothing in Nov 2026 or Dec 2026"
        );
    }

    #[test]
    fn explain_january_against_december() {
        assert_eq!(
            compare_explain(month(2025, 12), m(1_000), month(2026, 1), m(1_000)),
            "Dec 2025 $10.00 → Jan 2026 $10.00 (0%)"
        );
    }

    #[test]
    fn section_budget_exactly_spent_is_zero_left() {
        assert_eq!(
            section_budget(Money::from_cents(5_000), Money::from_cents(5_000)),
            "$0.00 left of $50.00"
        );
    }

    #[test]
    fn section_change_falls() {
        assert_eq!(
            section_change("vs Nov", Money::from_cents(100), Money::from_cents(600)),
            Some("▼ $5.00 vs Nov".to_owned())
        );
    }

    #[test]
    fn fold_toggle_names_what_a_click_does() {
        assert_eq!(
            (fold_toggle(false), fold_toggle(true)),
            ("Fold this section", "Unfold this section")
        );
    }

    #[test]
    fn folded_sections_lists_in_page_order() {
        assert_eq!(
            folded_sections(&[
                SummarySection::Year,
                SummarySection::Balances,
                SummarySection::Chart
            ]),
            "Balances, Chart and Year"
        );
    }

    #[test]
    fn folded_sections_two_and_none() {
        assert_eq!(
            (
                folded_sections(&[SummarySection::Month, SummarySection::Chart]),
                folded_sections(&[])
            ),
            ("Chart and Month".to_owned(), "None".to_owned())
        );
    }

    #[test]
    fn all_parts_folded_names_the_keys() {
        assert!(ALL_PARTS_FOLDED.contains("Press u") && ALL_PARTS_FOLDED.contains("f folds"));
    }
}
