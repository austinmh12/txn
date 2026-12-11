//! Export transactions on the Import page, without a window: a date
//! picker's value as text for [`txn_core::export::ExportForm`], and writing
//! the finished [`Export`] to the chosen file.

use std::path::Path;

use chrono::NaiveDate;
use txn_core::export::Export;
use txn_core::format_date;
use txn_core::messages::transactions_exported;

/// A date picker's value as an [`txn_core::export::ExportForm`] box: the
/// date as `M/D/YYYY`, or blank (no limit) when the picker is cleared.
pub fn date_text(date: Option<NaiveDate>) -> String {
    date.map(format_date).unwrap_or_default()
}

/// Writes `export` to `path` and returns the status bar message saying so.
///
/// # Errors
///
/// The status bar message when the file cannot be written.
pub fn write_export(path: &Path, export: &Export) -> Result<String, String> {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    std::fs::write(path, &export.csv)
        .map(|()| transactions_exported(export.count, &name))
        .map_err(|error| format!("Could not save \"{name}\": {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::date;

    mod date_text {
        use txn_core::export::{DateRange, ExportForm};

        use super::*;

        fn form(from: Option<NaiveDate>, until: Option<NaiveDate>) -> ExportForm {
            ExportForm {
                from: date_text(from),
                until: date_text(until),
            }
        }

        #[test]
        fn cleared_pickers_mean_no_limit() {
            assert_eq!(form(None, None).range(), Ok(DateRange::default()));
        }

        #[test]
        fn picked_dates_are_read_back_by_core() {
            let range = form(Some(date(2026, 1, 5)), Some(date(2026, 12, 31))).range();
            assert_eq!(
                range,
                Ok(DateRange {
                    from: Some(date(2026, 1, 5)),
                    until: Some(date(2026, 12, 31)),
                })
            );
        }
    }

    mod write_export {
        use super::*;

        fn export() -> Export {
            Export {
                csv: "Date,Description\n".to_owned(),
                count: 2,
                file_name: "transactions.csv".to_owned(),
            }
        }

        #[test]
        fn writes_the_csv() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("out.csv");
            write_export(&path, &export()).unwrap();
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                "Date,Description\n"
            );
        }

        #[test]
        fn reports_the_count_and_chosen_name() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("out.csv");
            assert_eq!(
                write_export(&path, &export()),
                Ok("Exported 2 transactions to \"out.csv\"".to_owned())
            );
        }

        #[test]
        fn failure_names_the_file() {
            let dir = tempfile::tempdir().unwrap();
            // A directory cannot be written as a file.
            let result = write_export(dir.path(), &export());
            assert!(result.is_err_and(|message| message.starts_with("Could not save")));
        }
    }
}
