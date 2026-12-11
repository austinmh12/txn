//! Import page's Export transactions: the From and Until boxes and the
//! last error, kept by the app shell so they survive snapshot reloads and
//! page switches. The export itself is core's [`ExportForm::export`].

use txn_core::Transaction;
use txn_core::export::{Export, ExportError, ExportField, ExportForm};
use txn_core::messages::transactions_exported;

/// The Export transactions section's state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportState {
    /// The From and Until boxes as typed (`YYYY-MM-DD` from a date input,
    /// or blank for no limit).
    pub form: ExportForm,
    /// Why the last export failed, until it succeeds or the highlighted
    /// box is edited.
    pub error: Option<ExportError>,
}

impl ExportState {
    /// Sets the From box, clearing an error about it.
    pub fn set_from(&mut self, text: String) {
        self.form.from = text;
        self.clear_error_for(ExportField::From);
    }

    /// Sets the Until box, clearing an error about it.
    pub fn set_until(&mut self, text: String) {
        self.form.until = text;
        self.clear_error_for(ExportField::Until);
    }

    fn clear_error_for(&mut self, field: ExportField) {
        if self.is_invalid(field) {
            self.error = None;
        }
    }

    /// The CSV of `transactions` in the typed range, remembering the error
    /// (to highlight its box) when there is nothing to export.
    ///
    /// # Errors
    ///
    /// As [`ExportForm::export`]: a bad date, From after Until, or no
    /// transaction in the range.
    pub fn export(&mut self, transactions: &[Transaction]) -> Result<Export, ExportError> {
        let result = self.form.export(transactions);
        self.error = result.as_ref().err().cloned();
        result
    }

    /// Whether `field`'s box is the one the last error is about.
    pub fn is_invalid(&self, field: ExportField) -> bool {
        self.error.as_ref().and_then(ExportError::field) == Some(field)
    }

    /// The last error's message, shown under the boxes.
    pub fn error_message(&self) -> Option<String> {
        self.error.as_ref().map(ToString::to_string)
    }
}

/// The status line message after `export` was offered as a download.
pub fn exported_message(export: &Export) -> String {
    transactions_exported(export.count, &export.file_name)
}

#[cfg(test)]
#[path = "tests/export.rs"]
mod tests;
