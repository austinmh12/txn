//! Messages and labels for Settings → Automatic backups.

use chrono::NaiveDate;

use super::backup::backup_contents;
use crate::backup::BackupCounts;
use crate::dates::format_date;

/// Settings button that opens the list of automatic backups.
pub const AUTO_BACKUPS_BUTTON: &str = "Automatic backups…";

/// Title of the automatic backups list.
pub const AUTO_BACKUPS_TITLE: &str = "Automatic backups";

/// Hint above the list.
pub const AUTO_BACKUPS_HINT: &str = "The server backs up your data once a day and keeps the \
     last 14. Download one to keep a copy, or restore one to undo a mistake.";

/// The list when the server hasn't taken one yet.
pub const NO_AUTO_BACKUPS: &str =
    "No automatic backups yet. The server takes the first one within a day.";

/// Button on each row that saves that backup to a file.
pub const DOWNLOAD_BUTTON: &str = "Download";

/// One row of the list: `"12/18/2026 · 1,234 transactions, 3 repeats, 12
/// accounts and 20 categories"`.
#[must_use]
pub fn auto_backup_line(taken_on: NaiveDate, counts: &BackupCounts) -> String {
    format!("{} · {}", format_date(taken_on), backup_contents(counts))
}

/// Status after downloading one: `Saved the automatic backup from
/// 12/18/2026 to "txn-backup-2026-12-18.json"`.
#[must_use]
pub fn auto_backup_saved(taken_on: NaiveDate, file_name: &str) -> String {
    format!(
        "Saved the automatic backup from {} to \"{file_name}\"",
        format_date(taken_on)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 18).unwrap()
    }

    #[test]
    fn line_has_the_date_and_what_it_holds_with_budgets() {
        let counts = BackupCounts {
            transactions: 2,
            repeats: 0,
            accounts: 1,
            categories: 2,
            reconciliations: 0,
            budgets: 1,
            groups: 0,
        };
        assert_eq!(
            auto_backup_line(day(), &counts),
            "12/18/2026 · 2 transactions, 0 repeats, 1 account, 2 categories and 1 budget"
        );
    }

    #[test]
    fn saved_names_the_date_and_file() {
        assert_eq!(
            auto_backup_saved(day(), "a.json"),
            "Saved the automatic backup from 12/18/2026 to \"a.json\""
        );
    }
}
