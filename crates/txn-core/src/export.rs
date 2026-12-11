//! Exporting transactions to CSV (the Import page's Export transactions).
//!
//! The file uses the import's columns, `Date,Description,Amount,Category,From,To`,
//! with positive amounts and both accounts named, so it can be imported
//! again (its rows then count as duplicates and are skipped). An
//! [`ExportForm`] picks the transactions by an optional date range: a blank
//! From or Until means no limit, so both blank exports everything,
//! future-dated transactions included.

use chrono::NaiveDate;

use crate::dates::{format_date, parse_date};
use crate::import::{Field, write_csv};
use crate::model::Transaction;

/// Which date box an [`ExportError`] is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportField {
    /// The first day to include.
    From,
    /// The last day to include.
    Until,
}

/// Why nothing could be exported.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExportError {
    /// A date box holds something that isn't a date.
    #[error("\"{text}\" is not a date")]
    BadDate {
        /// The box to highlight.
        field: ExportField,
        /// What was typed (trimmed).
        text: String,
    },
    /// From is later than Until.
    #[error("From is after Until")]
    Reversed,
    /// No transaction falls in the range.
    #[error("No transactions to export in that date range")]
    Empty,
}

impl ExportError {
    /// The date box to highlight, if any.
    #[must_use]
    pub fn field(&self) -> Option<ExportField> {
        match self {
            Self::BadDate { field, .. } => Some(*field),
            Self::Reversed => Some(ExportField::From),
            Self::Empty => None,
        }
    }
}

/// Inclusive date range; `None` on either end means no limit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DateRange {
    /// First day included.
    pub from: Option<NaiveDate>,
    /// Last day included.
    pub until: Option<NaiveDate>,
}

impl DateRange {
    /// Whether `date` falls in the range.
    #[must_use]
    pub fn contains(&self, date: NaiveDate) -> bool {
        self.from.is_none_or(|from| date >= from) && self.until.is_none_or(|until| date <= until)
    }

    /// Suggested file name: `transactions.csv`,
    /// `transactions-from-2026-01-01.csv`, `transactions-until-2026-12-31.csv`
    /// or `transactions-2026-01-01-to-2026-12-31.csv`.
    #[must_use]
    pub fn file_name(&self) -> String {
        let iso = |date: NaiveDate| date.format("%Y-%m-%d").to_string();
        match (self.from, self.until) {
            (None, None) => "transactions.csv".to_owned(),
            (Some(from), None) => format!("transactions-from-{}.csv", iso(from)),
            (None, Some(until)) => format!("transactions-until-{}.csv", iso(until)),
            (Some(from), Some(until)) => {
                format!("transactions-{}-to-{}.csv", iso(from), iso(until))
            }
        }
    }
}

/// The Export transactions boxes as typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportForm {
    /// First day to include (`M/D/YYYY` or `YYYY-MM-DD`); blank for no limit.
    pub from: String,
    /// Last day to include; blank for no limit.
    pub until: String,
}

impl ExportForm {
    /// The typed range.
    ///
    /// # Errors
    ///
    /// [`ExportError::BadDate`] for a box that isn't blank or a date,
    /// [`ExportError::Reversed`] when From is after Until.
    pub fn range(&self) -> Result<DateRange, ExportError> {
        let read = |text: &str, field| {
            let text = text.trim();
            if text.is_empty() {
                Ok(None)
            } else {
                parse_date(text)
                    .map(Some)
                    .ok_or_else(|| ExportError::BadDate {
                        field,
                        text: text.to_owned(),
                    })
            }
        };
        let range = DateRange {
            from: read(&self.from, ExportField::From)?,
            until: read(&self.until, ExportField::Until)?,
        };
        match (range.from, range.until) {
            (Some(from), Some(until)) if from > until => Err(ExportError::Reversed),
            _ => Ok(range),
        }
    }

    /// The CSV of every transaction in the range, oldest first.
    ///
    /// # Errors
    ///
    /// As [`ExportForm::range`], or [`ExportError::Empty`] when no
    /// transaction falls in the range.
    pub fn export(&self, transactions: &[Transaction]) -> Result<Export, ExportError> {
        let range = self.range()?;
        let mut chosen: Vec<&Transaction> = transactions
            .iter()
            .filter(|txn| range.contains(txn.date))
            .collect();
        if chosen.is_empty() {
            return Err(ExportError::Empty);
        }
        chosen.sort_by_key(|txn| (txn.date, txn.id));
        let records: Vec<[String; 6]> = chosen.iter().map(|txn| record(txn)).collect();
        Ok(Export {
            csv: write_csv(Field::ALL.map(Field::label), records.iter()),
            count: records.len(),
            file_name: range.file_name(),
        })
    }
}

/// A finished export, ready to write to a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Export {
    /// The file's contents, with a header row and `\n` line endings.
    pub csv: String,
    /// Transactions written.
    pub count: usize,
    /// Suggested file name ([`DateRange::file_name`]).
    pub file_name: String,
}

fn record(txn: &Transaction) -> [String; 6] {
    [
        format_date(txn.date),
        txn.memo.clone(),
        txn.amount.to_input_string(),
        txn.category.name.clone(),
        txn.from.name.clone(),
        txn.to.name.clone(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::{CsvOptions, read_csv};
    use crate::model::fixtures::{account, date, transaction};

    fn form(from: &str, until: &str) -> ExportForm {
        ExportForm {
            from: from.into(),
            until: until.into(),
        }
    }

    fn sample() -> Vec<Transaction> {
        let checking = account(1, "Checking");
        let grid = account(2, "Nat, Grid");
        vec![
            transaction(
                2,
                date(2026, 11, 20),
                "Power \"bill\"",
                20_082,
                &checking,
                &grid,
            ),
            transaction(1, date(2026, 11, 3), "Rent", 150_000, &checking, &grid),
            transaction(3, date(2026, 12, 1), "Future", 500, &grid, &checking),
        ]
    }

    mod range {
        use super::*;

        #[test]
        fn blank_boxes_have_no_limits() {
            assert_eq!(form(" ", "").range(), Ok(DateRange::default()));
        }

        #[test]
        fn reads_both_date_formats() {
            assert_eq!(
                form("11/3/2026", "2026-11-30").range(),
                Ok(DateRange {
                    from: Some(date(2026, 11, 3)),
                    until: Some(date(2026, 11, 30)),
                })
            );
        }

        #[test]
        fn bad_until_names_its_box() {
            let error = form("", "soon").range().unwrap_err();
            assert_eq!(
                (error.field(), error.to_string()),
                (
                    Some(ExportField::Until),
                    "\"soon\" is not a date".to_owned()
                )
            );
        }

        #[test]
        fn from_after_until_is_reversed() {
            assert_eq!(
                form("12/2/2026", "12/1/2026").range(),
                Err(ExportError::Reversed)
            );
        }

        #[test]
        fn same_day_is_allowed() {
            assert!(form("12/1/2026", "12/1/2026").range().is_ok());
        }

        #[test]
        fn contains_is_inclusive() {
            let range = form("11/3/2026", "11/20/2026").range().unwrap();
            assert_eq!(
                [2, 3, 20, 21].map(|d| range.contains(date(2026, 11, d))),
                [false, true, true, false]
            );
        }
    }

    mod file_name {
        use super::*;

        #[test]
        fn names_the_range() {
            let names = [
                form("", ""),
                form("1/1/2026", ""),
                form("", "12/31/2026"),
                form("1/1/2026", "12/31/2026"),
            ]
            .map(|f| f.range().unwrap().file_name());
            assert_eq!(
                names,
                [
                    "transactions.csv",
                    "transactions-from-2026-01-01.csv",
                    "transactions-until-2026-12-31.csv",
                    "transactions-2026-01-01-to-2026-12-31.csv",
                ]
            );
        }
    }

    mod export {
        use super::*;

        #[test]
        fn writes_everything_oldest_first_with_import_columns() {
            let export = form("", "").export(&sample()).unwrap();
            assert_eq!(
                export.csv,
                "Date,Description,Amount,Category,From,To\n\
                 11/3/2026,Rent,1500.00,Other,Checking,\"Nat, Grid\"\n\
                 11/20/2026,\"Power \"\"bill\"\"\",200.82,Other,Checking,\"Nat, Grid\"\n\
                 12/1/2026,Future,5.00,Other,\"Nat, Grid\",Checking\n"
            );
        }

        #[test]
        fn counts_and_names_the_file() {
            let export = form("11/4/2026", "").export(&sample()).unwrap();
            assert_eq!(
                (export.count, export.file_name.as_str()),
                (2, "transactions-from-2026-11-04.csv")
            );
        }

        #[test]
        fn same_date_keeps_id_order() {
            let a = account(1, "A");
            let b = account(2, "B");
            let txns = [
                transaction(9, date(2026, 1, 1), "second", 100, &a, &b),
                transaction(4, date(2026, 1, 1), "first", 100, &a, &b),
            ];
            let csv = form("", "").export(&txns).unwrap().csv;
            assert!(csv.find("first") < csv.find("second"), "{csv}");
        }

        #[test]
        fn nothing_in_range_is_empty() {
            assert_eq!(
                form("1/1/2030", "").export(&sample()),
                Err(ExportError::Empty)
            );
        }

        #[test]
        fn no_transactions_at_all_is_empty() {
            assert_eq!(form("", "").export(&[]), Err(ExportError::Empty));
        }

        #[test]
        fn imports_back_as_duplicates_of_the_originals() {
            let csv = form("", "").export(&sample()).unwrap().csv;
            let table = read_csv(&csv, &CsvOptions::default()).unwrap();
            let session = table.session(&table.detect_columns()).unwrap();
            let plan = session.plan(&sample()).unwrap();
            assert_eq!((plan.batch.transactions.len(), plan.duplicates), (0, 3));
        }
    }
}
