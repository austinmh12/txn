//! Messages and labels for budgets.

use crate::api::BudgetChange;
use crate::model::Budget;
use crate::money::Money;
use crate::summary::Month;

// ---- budgets --------------------------------------------------------------

/// Heading of the Budget column (Categories page; Details Debit tables).
pub const BUDGET_COLUMN: &str = "Budget";

/// Heading of the Left column (Details Debit tables): budget − spent,
/// negative (red) when over.
pub const LEFT_COLUMN: &str = "Left";

/// Heading of the year-to-date Budget column (Summary page's Debit month
/// table): the budgets of the months so far that have one.
pub const YTD_BUDGET_COLUMN: &str = "YTD Budget";

/// Heading of the year-to-date Left column (Summary page's Debit month
/// table): YTD Budget − spending in those same months.
pub const YTD_LEFT_COLUMN: &str = "YTD Left";

/// Title of the Summary page's Budgets panel.
pub const BUDGETS_TITLE: &str = "Budgets";

/// Categories page action that opens the Budget dialog (not for "Start").
pub const BUDGET_BUTTON: &str = "Budget…";

/// Label of the Budget dialog's amount field.
pub const BUDGET_AMOUNT_LABEL: &str = "Amount";

/// Label of the Budget dialog's month picker.
pub const BUDGET_FROM_LABEL: &str = "From month";

/// Hint beside the Budget dialog's amount field.
pub const BUDGET_AMOUNT_HINT: &str = "blank = no budget from this month";

/// Heading of the Budget dialog's list of entries.
pub const BUDGET_HISTORY_LABEL: &str = "History";

/// Button beside each entry of the Budget dialog's history.
pub const BUDGET_REMOVE: &str = "Remove";

/// The Budget dialog's history when the category has no entries.
pub const NO_BUDGET_HISTORY: &str = "No budget yet";

/// Error for a budget of the built-in "Start" category.
pub const START_NO_BUDGET: &str = "The \"Start\" category can't have a budget";

/// Error for a budget below zero.
pub const BUDGET_NEGATIVE: &str = "A budget can't be negative";

/// Error for a budget amount that isn't a number.
pub const BUDGET_BAD_AMOUNT: &str = "Enter the budget as an amount, e.g. 600 or 600.00";

/// `"Jun 2026"`: a month as the Budget dialog's history shows it.
pub(super) fn short_month(month: Month) -> String {
    format!(
        "{} {}",
        month.name().get(..3).unwrap_or_default(),
        month.year()
    )
}

/// Title of the Budget dialog: `Budget for "Groceries"`.
#[must_use]
pub fn budget_title(category: &str) -> String {
    format!("Budget for \"{category}\"")
}

/// One line of the Budget dialog's history: `$600.00 from Jun 2026`, or
/// `No budget from Oct 2026` for a zero entry.
#[must_use]
pub fn budget_entry(entry: &Budget) -> String {
    budget_entry_text(entry.start_month, entry.amount)
}

/// [`budget_entry`] from an entry's start month and amount (categories and
/// groups alike).
#[must_use]
pub fn budget_entry_text(start_month: chrono::NaiveDate, amount: Money) -> String {
    let month = short_month(Month::containing(start_month));
    if amount.is_positive() {
        format!("{amount} from {month}")
    } else {
        format!("No budget from {month}")
    }
}

/// Status after a budget change of `category` was saved: `Budget for
/// "Groceries" set to $600.00 from June 2026`, `No budget for "Groceries"
/// from June 2026` (amount 0), or `Budget for "Groceries" removed from June
/// 2026` (the entry deleted).
#[must_use]
pub fn budget_saved(category: &str, change: &BudgetChange) -> String {
    budget_saved_for(&format!("\"{category}\""), change)
}

/// [`budget_saved`] for `subject` as written (`"Groceries"` with its
/// quotes, or `group "Food"`).
pub(super) fn budget_saved_for(subject: &str, change: &BudgetChange) -> String {
    let month = Month::containing(change.from_month);
    match change.amount {
        Some(amount) if amount.is_positive() => {
            format!("Budget for {subject} set to {amount} from {month}")
        }
        Some(_) => format!("No budget for {subject} from {month}"),
        None => format!("Budget for {subject} removed from {month}"),
    }
}

/// A Summary bar's label: `$123.45 / $600.00` (spent / budget).
#[must_use]
pub fn budget_amounts(spent: Money, budget: Money) -> String {
    format!("{spent} / {budget}")
}

/// The Summary Budgets panel's total line: `Spent $1,234.56 of $2,000.00 ·
/// $765.44 left`, or `… · $120.00 over`.
#[must_use]
pub fn budget_total(spent: Money, budget: Money) -> String {
    format!(
        "Spent {spent} of {budget} · {}",
        left_or_over(budget - spent)
    )
}

/// `"$304.83 left"`, or `"$45.00 over"` when `left` is negative.
fn left_or_over(left: Money) -> String {
    if left.is_negative() {
        format!("{} over", -left)
    } else {
        format!("{left} left")
    }
}

/// A Left or YTD Left cell of the Summary month table: `"✓ $304.83"` within
/// the budget (exactly 0 left included), `"✗ -$45.00"` over it.
#[must_use]
pub fn budget_left(left: Money) -> String {
    let mark = if left.is_negative() { '✗' } else { '✓' };
    format!("{mark} {left}")
}

/// Explanation of a month's Budget and Left cells: `"Budget $331.82 for Dec
/// 2026 · spent $26.99 · $304.83 left"` (or `"… · $45.00 over"`).
#[must_use]
pub fn budget_month_explain(month: Month, budget: Money, spent: Money) -> String {
    format!(
        "Budget {budget} for {} · spent {spent} · {}",
        short_month(month),
        left_or_over(budget - spent)
    )
}

/// The months marked in `months` (January first) as a short list with runs
/// collapsed and the year at the end: `"Jan–Mar, May and Jul–Dec 2026"`,
/// `"Jan and Mar 2026"`, `"Nov–Dec 2026"`. Empty when none is marked.
#[must_use]
pub fn month_list(year: i32, months: &[bool; 12]) -> String {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (i, _) in months.iter().enumerate().filter(|(_, marked)| **marked) {
        match runs.last_mut() {
            Some((_, end)) if *end + 1 == i => *end = i,
            _ => runs.push((i, i)),
        }
    }
    let items: Vec<String> = runs
        .into_iter()
        .map(|(start, end)| {
            if start == end {
                short_month_name(start).to_owned()
            } else {
                format!("{}–{}", short_month_name(start), short_month_name(end))
            }
        })
        .collect();
    match items.split_last() {
        None => String::new(),
        Some((last, [])) => format!("{last} {year}"),
        Some((last, rest)) => format!("{} and {last} {year}", rest.join(", ")),
    }
}

/// `"Jan"` for index 0.
fn short_month_name(index: usize) -> &'static str {
    crate::summary::MONTH_NAMES
        .get(index)
        .and_then(|name| name.get(..3))
        .unwrap_or_default()
}

/// Explanation of the YTD Budget and YTD Left cells for `month`: the
/// budgets of the months marked in `budgeted` from January to `month`
/// (later ones are ignored) against what was spent in those months.
///
/// `"Budgets of Jan and Mar–Dec 2026 (the months with one): $3,521.82 ·
/// spent in those months $27.00 · $3,494.82 left"`; when every month so far
/// has one, `"Budgets of Jan–Mar 2026: $300.00 · spent $400.00 · $100.00
/// over"`; a single month says `"Budget of Jan 2026: …"` (or `"Budget of
/// Mar 2026 (the only month with one): … · spent in that month …"`).
#[must_use]
pub fn budget_ytd_explain(
    month: Month,
    budgeted: &[bool; 12],
    budget: Money,
    spent: Money,
) -> String {
    let through = usize::try_from(month.number()).unwrap_or(12).min(12);
    let mut months = [false; 12];
    months[..through].copy_from_slice(&budgeted[..through]);
    let count = months.iter().filter(|m| **m).count();
    let every = count == through;
    let noun = if count == 1 { "Budget" } else { "Budgets" };
    let (note, spent_in) = match (every, count) {
        (true, _) => ("", "spent"),
        (false, 1) => (" (the only month with one)", "spent in that month"),
        (false, _) => (" (the months with one)", "spent in those months"),
    };
    format!(
        "{noun} of {}{note}: {budget} · {spent_in} {spent} · {}",
        month_list(month.year(), &months),
        left_or_over(budget - spent)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{category, date};

    use crate::messages::{backed_up, confirm_delete_all_data};
    use crate::snapshot::Snapshot;

    fn m(c: i64) -> Money {
        Money::from_cents(c)
    }

    fn month(y: i32, n: u32) -> Month {
        Month::new(y, n).unwrap()
    }

    /// Budgeted months from their numbers (1 = January).
    fn mask(numbers: &[usize]) -> [bool; 12] {
        std::array::from_fn(|i| numbers.contains(&(i + 1)))
    }

    #[test]
    fn left_within_budget_is_ticked() {
        assert_eq!(budget_left(m(30_483)), "✓ $304.83");
    }

    #[test]
    fn left_of_exactly_zero_is_ticked() {
        assert_eq!(budget_left(m(0)), "✓ $0.00");
    }

    #[test]
    fn left_over_budget_is_crossed() {
        assert_eq!(budget_left(m(-4_500)), "✗ -$45.00");
    }

    #[test]
    fn month_left() {
        assert_eq!(
            budget_month_explain(month(2026, 12), m(33_182), m(2_699)),
            "Budget $331.82 for Dec 2026 · spent $26.99 · $304.83 left"
        );
    }

    #[test]
    fn month_over() {
        assert_eq!(
            budget_month_explain(month(2026, 12), m(10_000), m(14_500)),
            "Budget $100.00 for Dec 2026 · spent $145.00 · $45.00 over"
        );
    }

    #[test]
    fn month_list_single() {
        assert_eq!(month_list(2026, &mask(&[5])), "May 2026");
    }

    #[test]
    fn month_list_two_singles() {
        assert_eq!(month_list(2026, &mask(&[1, 3])), "Jan and Mar 2026");
    }

    #[test]
    fn month_list_collapses_runs() {
        assert_eq!(
            month_list(2026, &mask(&[1, 2, 3, 5, 7, 8, 9, 10, 11, 12])),
            "Jan–Mar, May and Jul–Dec 2026"
        );
    }

    #[test]
    fn month_list_single_then_run() {
        assert_eq!(
            month_list(2026, &mask(&[1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12])),
            "Jan and Mar–Dec 2026"
        );
    }

    #[test]
    fn month_list_run_of_two() {
        assert_eq!(month_list(2026, &mask(&[11, 12])), "Nov–Dec 2026");
    }

    #[test]
    fn month_list_whole_year() {
        assert_eq!(month_list(2026, &[true; 12]), "Jan–Dec 2026");
    }

    #[test]
    fn month_list_empty() {
        assert_eq!(month_list(2026, &[false; 12]), "");
    }

    #[test]
    fn year_to_date_with_gaps() {
        let budgeted = mask(&[1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
        assert_eq!(
            budget_ytd_explain(month(2026, 12), &budgeted, m(352_182), m(2_700)),
            "Budgets of Jan and Mar–Dec 2026 (the months with one): $3,521.82 · \
             spent in those months $27.00 · $3,494.82 left"
        );
    }

    #[test]
    fn year_to_date_every_month() {
        assert_eq!(
            budget_ytd_explain(month(2026, 3), &[true; 12], m(30_000), m(40_000)),
            "Budgets of Jan–Mar 2026: $300.00 · spent $400.00 · $100.00 over"
        );
    }

    #[test]
    fn year_to_date_in_january() {
        assert_eq!(
            budget_ytd_explain(month(2026, 1), &[true; 12], m(10_000), m(2_500)),
            "Budget of Jan 2026: $100.00 · spent $25.00 · $75.00 left"
        );
    }

    #[test]
    fn year_to_date_with_one_budgeted_month_of_several() {
        assert_eq!(
            budget_ytd_explain(month(2026, 4), &mask(&[3]), m(10_000), m(2_500)),
            "Budget of Mar 2026 (the only month with one): $100.00 · \
             spent in that month $25.00 · $75.00 left"
        );
    }

    #[test]
    fn year_to_date_ignores_months_after_the_selected_one() {
        assert_eq!(
            budget_ytd_explain(month(2026, 2), &mask(&[1, 2, 5]), m(20_000), m(0)),
            "Budgets of Jan–Feb 2026: $200.00 · spent $0.00 · $200.00 left"
        );
    }

    #[test]
    fn year_to_date_with_zero_budget_is_within() {
        assert_eq!(
            budget_ytd_explain(month(2026, 1), &mask(&[1]), m(0), m(0)),
            "Budget of Jan 2026: $0.00 · spent $0.00 · $0.00 left"
        );
    }

    use crate::backup::BackupCounts;
    use crate::model::fixtures::budget;

    fn change(cents: Option<i64>) -> BudgetChange {
        BudgetChange {
            from_month: date(2026, 6, 1),
            amount: cents.map(Money::from_cents),
        }
    }

    #[test]
    fn saved_with_an_amount() {
        assert_eq!(
            budget_saved("Groceries", &change(Some(60_000))),
            "Budget for \"Groceries\" set to $600.00 from June 2026"
        );
    }

    #[test]
    fn saved_with_zero() {
        assert_eq!(
            budget_saved("Groceries", &change(Some(0))),
            "No budget for \"Groceries\" from June 2026"
        );
    }

    #[test]
    fn removed() {
        assert_eq!(
            budget_saved("Groceries", &change(None)),
            "Budget for \"Groceries\" removed from June 2026"
        );
    }

    #[test]
    fn entry_with_an_amount() {
        let entry = budget(1, &category(3, "Food"), date(2026, 1, 1), 50_000);
        assert_eq!(budget_entry(&entry), "$500.00 from Jan 2026");
    }

    #[test]
    fn entry_of_zero() {
        let entry = budget(1, &category(3, "Food"), date(2026, 6, 1), 0);
        assert_eq!(budget_entry(&entry), "No budget from Jun 2026");
    }

    #[test]
    fn title_quotes_the_category() {
        assert_eq!(budget_title("Food"), "Budget for \"Food\"");
    }

    #[test]
    fn total_left() {
        assert_eq!(
            budget_total(Money::from_cents(123_456), Money::from_cents(200_000)),
            "Spent $1,234.56 of $2,000.00 · $765.44 left"
        );
    }

    #[test]
    fn total_over() {
        assert_eq!(
            budget_total(Money::from_cents(212_000), Money::from_cents(200_000)),
            "Spent $2,120.00 of $2,000.00 · $120.00 over"
        );
    }

    #[test]
    fn backup_counts_list_budgets_when_there_are_some() {
        let counts = BackupCounts {
            transactions: 2,
            repeats: 1,
            accounts: 3,
            categories: 4,
            reconciliations: 0,
            budgets: 6,
            groups: 0,
        };
        assert_eq!(
            backed_up(&counts, "b.json"),
            "Backed up 2 transactions, 1 repeat, 3 accounts, 4 categories and 6 budgets \
             to \"b.json\""
        );
    }

    #[test]
    fn delete_all_data_lists_budgets_when_there_are_some() {
        let food = category(3, "Food");
        let data = Snapshot {
            categories: vec![food.clone()],
            budgets: vec![budget(1, &food, date(2026, 1, 1), 100)],
            ..Snapshot::default()
        };
        assert_eq!(
            confirm_delete_all_data(&data),
            "Permanently delete all data? This removes 0 transactions, 0 repeats, \
             0 accounts, 1 category and 1 budget, and cannot be undone. The built-in \
             \"Other\" and \"Start\" categories are kept. Enter your password to confirm."
        );
    }
}
