//! Messages for importing transactions from a file.

use super::plural;

/// Label beside an import account or category that was filled in from the
/// user's earlier transactions rather than the file.
pub const FROM_HISTORY: &str = "from history";

/// Status after loading an import: `Filled 12 accounts from earlier
/// transactions`. `None` when `count` is zero, so there is nothing to say.
#[must_use]
pub fn filled_from_history(count: usize) -> Option<String> {
    (count > 0).then(|| {
        format!(
            "Filled {} from earlier transactions",
            plural(count, "account")
        )
    })
}

/// Status after an import: `"Imported 42 transactions"`, plus
/// `", skipped 3 duplicates"` when rows matched existing transactions.
#[must_use]
pub fn import_finished(imported: usize, duplicates: usize) -> String {
    let imported = format!("Imported {}", plural(imported, "transaction"));
    if duplicates == 0 {
        imported
    } else {
        format!("{imported}, skipped {}", plural(duplicates, "duplicate"))
    }
}

/// The Import page's preview before a file's rows are loaded.
pub const IMPORT_NOT_LOADED: &str =
    "Choose a CSV file, check its columns, then load its rows to preview them here.";

/// The Import page's preview when nothing follows the header and skipped
/// rows.
pub const IMPORT_NO_ROWS: &str = "No rows after the header and skipped rows.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_finished_counts_transactions() {
        assert_eq!(import_finished(1, 0), "Imported 1 transaction");
    }

    #[test]
    fn import_finished_mentions_skipped_duplicates() {
        assert_eq!(
            import_finished(42, 3),
            "Imported 42 transactions, skipped 3 duplicates"
        );
    }

    #[test]
    fn filled_from_history_counts_accounts() {
        assert_eq!(
            filled_from_history(12).as_deref(),
            Some("Filled 12 accounts from earlier transactions")
        );
    }

    #[test]
    fn filled_from_history_singular() {
        assert_eq!(
            filled_from_history(1).as_deref(),
            Some("Filled 1 account from earlier transactions")
        );
    }

    #[test]
    fn filled_from_history_is_silent_for_none() {
        assert_eq!(filled_from_history(0), None);
    }
}
