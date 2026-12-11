//! The Import page's Export transactions dialog (Ctrl+E): optional From and
//! Until dates and the file to write, which follows the suggested name
//! ([`txn_core::export::DateRange::file_name`]) until it is typed into.
//! A relative path resolves against the current directory.

use std::path::Path;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use txn_core::export::{ExportField, ExportForm};
use txn_core::messages::transactions_exported;
use txn_core::model::Transaction;

use crate::text::edit_text;

/// Error when the file box is blank.
pub const NO_PATH: &str = "Type a file path for the export";

/// A box of the export dialog.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ExportFocus {
    /// First day to include.
    #[default]
    From,
    /// Last day to include.
    Until,
    /// The file to write.
    Path,
}

impl From<ExportField> for ExportFocus {
    fn from(field: ExportField) -> Self {
        match field {
            ExportField::From => Self::From,
            ExportField::Until => Self::Until,
        }
    }
}

/// What a key did to the dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportKey {
    /// Used; the dialog stays open.
    Handled,
    /// Esc: close without writing.
    Cancel,
    /// Nothing was written; the dialog stays open with the box highlighted.
    Error(String),
    /// The file was written: the status message. Close the dialog.
    Exported(String),
}

/// State of the Export transactions dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportDialog {
    /// The date boxes as typed.
    pub form: ExportForm,
    /// The file to write.
    pub path: String,
    /// Focused box.
    pub focus: ExportFocus,
    /// The box the last error was about.
    pub invalid: Option<ExportFocus>,
    /// Whether the path was typed into (it then stops following the dates).
    path_edited: bool,
}

impl Default for ExportDialog {
    fn default() -> Self {
        Self {
            form: ExportForm::default(),
            path: ExportForm::default()
                .range()
                .map(|range| range.file_name())
                .unwrap_or_default(),
            focus: ExportFocus::default(),
            invalid: None,
            path_edited: false,
        }
    }
}

impl ExportDialog {
    /// The text of a box.
    pub fn text(&self, focus: ExportFocus) -> &str {
        match focus {
            ExportFocus::From => &self.form.from,
            ExportFocus::Until => &self.form.until,
            ExportFocus::Path => &self.path,
        }
    }

    /// Tab/↓ and Shift-Tab/↑ move between boxes; Enter moves on, exporting
    /// from the file box; Ctrl+S exports from any box; Esc cancels; other
    /// keys edit the focused box.
    pub fn handle_key(&mut self, key: &KeyEvent, transactions: &[Transaction]) -> ExportKey {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => return ExportKey::Cancel,
            KeyCode::Char('s') if ctrl => return self.export(transactions),
            KeyCode::Enter if self.focus == ExportFocus::Path => return self.export(transactions),
            KeyCode::Tab | KeyCode::Down | KeyCode::Enter => self.move_focus(true),
            KeyCode::BackTab | KeyCode::Up => self.move_focus(false),
            _ => self.edit(key),
        }
        ExportKey::Handled
    }

    fn move_focus(&mut self, forward: bool) {
        self.focus = match (self.focus, forward) {
            (ExportFocus::From, true) | (ExportFocus::Path, false) => ExportFocus::Until,
            (ExportFocus::Until, true) | (ExportFocus::From, false) => ExportFocus::Path,
            (ExportFocus::Path, true) | (ExportFocus::Until, false) => ExportFocus::From,
        };
    }

    fn edit(&mut self, key: &KeyEvent) {
        let text = match self.focus {
            ExportFocus::From => &mut self.form.from,
            ExportFocus::Until => &mut self.form.until,
            ExportFocus::Path => &mut self.path,
        };
        if !edit_text(text, key) {
            return;
        }
        if self.invalid == Some(self.focus) {
            self.invalid = None;
        }
        if self.focus == ExportFocus::Path {
            self.path_edited = true;
        } else if !self.path_edited
            && let Ok(range) = self.form.range()
        {
            self.path = range.file_name();
        }
    }

    /// Writes the transactions in the range to the typed path.
    fn export(&mut self, transactions: &[Transaction]) -> ExportKey {
        let export = match self.form.export(transactions) {
            Ok(export) => export,
            Err(error) => {
                self.invalid = error.field().map(ExportFocus::from);
                return ExportKey::Error(error.to_string());
            }
        };
        let target = self.path.trim();
        if target.is_empty() {
            self.invalid = Some(ExportFocus::Path);
            return ExportKey::Error(NO_PATH.to_owned());
        }
        if let Err(error) = std::fs::write(target, &export.csv) {
            self.invalid = Some(ExportFocus::Path);
            return ExportKey::Error(format!("Could not save \"{target}\": {error}"));
        }
        let name = Path::new(target)
            .file_name()
            .map_or_else(|| target.to_owned(), |n| n.to_string_lossy().into_owned());
        ExportKey::Exported(transactions_exported(export.count, &name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{ch, ctrl, data, key};

    fn press(dialog: &mut ExportDialog, key_event: KeyEvent) -> ExportKey {
        dialog.handle_key(&key_event, &data().transactions)
    }

    fn typed(dialog: &mut ExportDialog, text: &str) {
        for c in text.chars() {
            press(dialog, ch(c));
        }
    }

    /// A dialog writing to `file` in a fresh temporary directory.
    fn writing_to(file: &str) -> (tempfile::TempDir, ExportDialog, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join(file);
        let dialog = ExportDialog {
            path: target.display().to_string(),
            path_edited: true,
            ..ExportDialog::default()
        };
        (dir, dialog, target)
    }

    #[test]
    fn suggests_a_file_for_everything() {
        assert_eq!(ExportDialog::default().path, "transactions.csv");
    }

    #[test]
    fn typing_goes_into_the_focused_box() {
        let mut dialog = ExportDialog::default();
        typed(&mut dialog, "1/1/2026");
        press(&mut dialog, key(KeyCode::Tab));
        typed(&mut dialog, "sd");
        assert_eq!(
            (dialog.form.from.as_str(), dialog.form.until.as_str()),
            ("1/1/2026", "sd")
        );
    }

    #[test]
    fn suggested_file_follows_the_dates() {
        let mut dialog = ExportDialog::default();
        typed(&mut dialog, "2026-01-01");
        press(&mut dialog, key(KeyCode::Tab));
        typed(&mut dialog, "12/31/2026");
        assert_eq!(dialog.path, "transactions-2026-01-01-to-2026-12-31.csv");
    }

    #[test]
    fn typed_file_stops_following_the_dates() {
        let mut dialog = ExportDialog {
            focus: ExportFocus::Path,
            ..ExportDialog::default()
        };
        press(&mut dialog, ctrl('u'));
        typed(&mut dialog, "mine.csv");
        press(&mut dialog, key(KeyCode::Tab));
        typed(&mut dialog, "1/1/2026");
        assert_eq!(dialog.path, "mine.csv");
    }

    #[test]
    fn enter_moves_from_the_dates_to_the_file() {
        let mut dialog = ExportDialog::default();
        press(&mut dialog, key(KeyCode::Enter));
        press(&mut dialog, key(KeyCode::Enter));
        assert_eq!(dialog.focus, ExportFocus::Path);
    }

    #[test]
    fn shift_tab_wraps_to_the_file() {
        let mut dialog = ExportDialog::default();
        press(&mut dialog, key(KeyCode::BackTab));
        assert_eq!(dialog.focus, ExportFocus::Path);
    }

    #[test]
    fn esc_cancels() {
        assert_eq!(
            press(&mut ExportDialog::default(), key(KeyCode::Esc)),
            ExportKey::Cancel
        );
    }

    #[test]
    fn enter_on_the_file_writes_every_transaction() {
        let (_dir, mut dialog, target) = writing_to("all.csv");
        dialog.focus = ExportFocus::Path;
        let reaction = press(&mut dialog, key(KeyCode::Enter));
        assert_eq!(
            (
                reaction,
                std::fs::read_to_string(&target).unwrap().lines().count()
            ),
            (
                ExportKey::Exported("Exported 3 transactions to \"all.csv\"".into()),
                4
            )
        );
    }

    #[test]
    fn ctrl_s_writes_only_the_range() {
        let (_dir, mut dialog, _target) = writing_to("dec.csv");
        dialog.form.from = "12/1/2026".into();
        assert_eq!(
            press(&mut dialog, ctrl('s')),
            ExportKey::Exported("Exported 1 transaction to \"dec.csv\"".into())
        );
    }

    #[test]
    fn bad_date_highlights_its_box_and_writes_nothing() {
        let (_dir, mut dialog, target) = writing_to("x.csv");
        dialog.form.until = "soon".into();
        let reaction = press(&mut dialog, ctrl('s'));
        assert_eq!(
            (reaction, dialog.invalid, target.exists()),
            (
                ExportKey::Error("\"soon\" is not a date".into()),
                Some(ExportFocus::Until),
                false
            )
        );
    }

    #[test]
    fn reversed_range_highlights_from() {
        let (_dir, mut dialog, _target) = writing_to("x.csv");
        dialog.form.from = "12/31/2026".into();
        dialog.form.until = "1/1/2026".into();
        press(&mut dialog, ctrl('s'));
        assert_eq!(dialog.invalid, Some(ExportFocus::From));
    }

    #[test]
    fn empty_range_writes_nothing() {
        let (_dir, mut dialog, target) = writing_to("x.csv");
        dialog.form.from = "1/1/2030".into();
        let reaction = press(&mut dialog, ctrl('s'));
        assert_eq!(
            (reaction, target.exists()),
            (
                ExportKey::Error("No transactions to export in that date range".into()),
                false
            )
        );
    }

    #[test]
    fn typing_into_the_bad_box_clears_the_highlight() {
        let mut dialog = ExportDialog {
            invalid: Some(ExportFocus::From),
            ..ExportDialog::default()
        };
        press(&mut dialog, key(KeyCode::Backspace));
        assert_eq!(dialog.invalid, None);
    }

    #[test]
    fn blank_path_is_an_error() {
        let mut dialog = ExportDialog {
            path: "  ".into(),
            ..ExportDialog::default()
        };
        assert_eq!(
            (press(&mut dialog, ctrl('s')), dialog.invalid),
            (ExportKey::Error(NO_PATH.into()), Some(ExportFocus::Path))
        );
    }

    #[test]
    fn write_error_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        // A directory can't be written as a file.
        let mut dialog = ExportDialog {
            path: dir.path().display().to_string(),
            ..ExportDialog::default()
        };
        let reaction = press(&mut dialog, ctrl('s'));
        assert!(
            matches!(reaction, ExportKey::Error(ref m) if m.starts_with("Could not save")),
            "{reaction:?}"
        );
    }
}
