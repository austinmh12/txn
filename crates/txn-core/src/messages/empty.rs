//! Messages shown in place of empty tables and charts.

// ---- empty states (crate::empty) ------------------------------------------

/// No transactions at all (Transactions, Balances by Day, Summary tables).
pub const NO_TRANSACTIONS_YET: &str =
    "No transactions yet. Type them on the Entry page or import a CSV file.";

/// The Transactions page's filter hides every transaction.
pub const NO_TRANSACTIONS_MATCH: &str = "No transactions match the filter";

/// No accounts at all.
pub const NO_ACCOUNTS_YET: &str =
    "No accounts yet. An account is made the first time a transaction names it.";

/// The Accounts page's filter hides every account.
pub const NO_ACCOUNTS_MATCH: &str = "No accounts match the filter";

/// Accounts exist but none is tracked (balance tables, chart).
pub const NO_TRACKED_ACCOUNTS: &str = "No tracked accounts. Mark the accounts whose balance \
     you follow as tracked on the Accounts page.";

/// Only the built-in categories exist (note under the Categories list).
pub const NO_CATEGORIES_YET: &str = "No categories of your own yet. Add one here, or type a \
     new name in Category when entering a transaction on the Entry page.";

/// The Categories page's filter hides every category.
pub const NO_CATEGORIES_MATCH: &str = "No categories match the filter";

/// The Repeats page with no repeats.
pub const NO_REPEATS_YET: &str =
    "No repeats yet. On the Entry page, set Repeat when saving a transaction.";

/// The Summary page's Budgets panel when the user has no budgets at all.
pub const NO_BUDGETS_YET: &str =
    "No budgets yet. Set a monthly limit on the Categories page with Budget\u{2026}";

/// The Summary page's per-category (or per-account) tables with
/// transactions but nothing to list.
pub const NOTHING_TO_DETAIL: &str = "No income or spending to show";

/// The Entry page's list for the form's date when empty.
pub const NOTHING_ON_DATE: &str = "No transactions on this date";

/// The Entry page's Upcoming list when empty.
pub const NOTHING_UPCOMING: &str = "No upcoming transactions";

/// Summary chart with nothing plotted, terminal.
pub const NOT_CHARTED_KEYS: &str = "No accounts charted. Highlight one and press Space.";

/// Summary chart with nothing plotted, desktop.
pub const NOT_CHARTED_TICK: &str = "No accounts charted. Tick accounts in the table to plot them.";

/// Summary chart with nothing plotted, web.
pub const NOT_CHARTED_SWATCHES: &str =
    "No accounts charted. Use the swatches in the table to add some.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_yet_texts_name_where_to_go() {
        assert!(
            NO_TRANSACTIONS_YET.contains("Entry page")
                && NO_TRANSACTIONS_YET.contains("import")
                && NO_REPEATS_YET.contains("Entry page")
                && NO_TRACKED_ACCOUNTS.contains("Accounts page")
                && NO_BUDGETS_YET.contains("Categories page"),
        );
    }

    #[test]
    fn filtered_texts_mention_the_filter() {
        assert!(
            [
                NO_TRANSACTIONS_MATCH,
                NO_ACCOUNTS_MATCH,
                NO_CATEGORIES_MATCH
            ]
            .iter()
            .all(|text| text.ends_with("match the filter"))
        );
    }
}
