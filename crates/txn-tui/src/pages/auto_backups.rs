//! The Settings page's Automatic backups… dialog: the server's daily
//! backups, newest first. `s` or Enter downloads the highlighted one (a
//! file prompt opens on top), `r` restores it (the Restore password dialog
//! opens with it, as if it had been read from a file), Esc closes.

use chrono::{DateTime, Local, NaiveDate, Utc};
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::auto_backup::{self, AutoBackup};
use txn_core::messages::NO_AUTO_BACKUPS;

/// What a key did to the [`AutoBackupsDialog`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoBackupsKey {
    /// Used (or ignored); the dialog stays open.
    Handled,
    /// Esc: close the dialog.
    Close,
    /// `s` or Enter: save this backup to a file.
    Download(AutoBackup),
    /// `r`: restore this backup (asks for the password).
    Restore(AutoBackup),
}

/// The open Automatic backups… dialog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AutoBackupsDialog {
    /// The backups, newest first; `None` while loading.
    pub backups: Option<Vec<AutoBackup>>,
    /// The highlighted backup.
    pub selected: usize,
}

/// The day of `time` in the user's time zone.
pub fn local_date(time: DateTime<Utc>) -> NaiveDate {
    time.with_timezone(&Local).date_naive()
}

impl AutoBackupsDialog {
    /// Shows the loaded `backups` (newest first).
    pub fn loaded(&mut self, backups: Vec<AutoBackup>) {
        self.selected = self.selected.min(backups.len().saturating_sub(1));
        self.backups = Some(backups);
    }

    /// One line per backup, dates in the user's time zone.
    pub fn lines(&self) -> Vec<String> {
        self.backups
            .iter()
            .flatten()
            .map(|backup| auto_backup::line(backup, local_date))
            .collect()
    }

    /// The note for an empty list, once loaded.
    pub fn empty_note(&self) -> Option<&'static str> {
        self.backups
            .as_ref()
            .is_some_and(Vec::is_empty)
            .then_some(NO_AUTO_BACKUPS)
    }

    /// The highlighted backup; `None` while loading or when there are none.
    pub fn current(&self) -> Option<AutoBackup> {
        self.backups.as_ref()?.get(self.selected).copied()
    }

    /// Handles a key: ↑↓/Home/End choose, `s`/Enter download, `r` restore,
    /// Esc closes. Every other key is swallowed.
    pub fn handle_key(&mut self, key: &KeyEvent) -> AutoBackupsKey {
        let last = self
            .backups
            .as_ref()
            .map_or(0, |b| b.len().saturating_sub(1));
        match key.code {
            KeyCode::Esc => return AutoBackupsKey::Close,
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down => self.selected = (self.selected + 1).min(last),
            KeyCode::Home => self.selected = 0,
            KeyCode::End => self.selected = last,
            KeyCode::Enter | KeyCode::Char('s') => {
                if let Some(backup) = self.current() {
                    return AutoBackupsKey::Download(backup);
                }
            }
            KeyCode::Char('r') => {
                if let Some(backup) = self.current() {
                    return AutoBackupsKey::Restore(backup);
                }
            }
            _ => {}
        }
        AutoBackupsKey::Handled
    }
}

#[cfg(test)]
mod tests {
    use txn_core::BackupCounts;
    use txn_core::auto_backup::AutoBackupId;

    use super::*;
    use crate::test_support::{ch, key};

    fn backup(id: i64) -> AutoBackup {
        AutoBackup {
            id: AutoBackupId(id),
            created_at: DateTime::parse_from_rfc3339("2026-12-18T12:00:00Z")
                .unwrap()
                .with_timezone(&Utc),
            counts: BackupCounts::default(),
        }
    }

    fn dialog() -> AutoBackupsDialog {
        let mut dialog = AutoBackupsDialog::default();
        dialog.loaded(vec![backup(2), backup(1)]);
        dialog
    }

    #[test]
    fn enter_downloads_the_newest() {
        assert_eq!(
            dialog().handle_key(&key(KeyCode::Enter)),
            AutoBackupsKey::Download(backup(2))
        );
    }

    #[test]
    fn down_then_r_restores_the_older() {
        let mut dialog = dialog();
        dialog.handle_key(&key(KeyCode::Down));
        assert_eq!(
            dialog.handle_key(&ch('r')),
            AutoBackupsKey::Restore(backup(1))
        );
    }

    #[test]
    fn down_stops_at_the_last() {
        let mut dialog = dialog();
        for _ in 0..5 {
            dialog.handle_key(&key(KeyCode::Down));
        }
        assert_eq!(dialog.selected, 1);
    }

    #[test]
    fn keys_do_nothing_while_loading() {
        let mut dialog = AutoBackupsDialog::default();
        assert_eq!(dialog.handle_key(&ch('r')), AutoBackupsKey::Handled);
        assert_eq!(
            dialog.handle_key(&key(KeyCode::Enter)),
            AutoBackupsKey::Handled
        );
    }

    #[test]
    fn esc_closes() {
        assert_eq!(
            dialog().handle_key(&key(KeyCode::Esc)),
            AutoBackupsKey::Close
        );
    }

    #[test]
    fn empty_note_once_loaded_empty() {
        let mut dialog = AutoBackupsDialog::default();
        assert_eq!(dialog.empty_note(), None);
        dialog.loaded(vec![]);
        assert_eq!(dialog.empty_note(), Some(NO_AUTO_BACKUPS));
    }

    #[test]
    fn lines_use_the_core_line() {
        assert_eq!(
            dialog().lines()[0],
            auto_backup::line(&backup(2), local_date)
        );
    }
}
