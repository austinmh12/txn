//! Settings → Your data → Automatic backups… without a window: the list's
//! lines, the download's file name and writing it. Restoring one goes
//! through the normal Restore password dialog
//! ([`SettingsPage::request_restore`](crate::ui::settings_page::SettingsPage::request_restore)).

use std::path::Path;

use chrono::{DateTime, Local, NaiveDate, Utc};
use txn_core::Backup;
use txn_core::auto_backup::{self, AutoBackup, AutoBackupId};
use txn_core::messages;

/// One line of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoBackupRow {
    /// The backup it is.
    pub id: AutoBackupId,
    /// Its local date and what it holds.
    pub line: String,
}

/// The day of `time` in the user's time zone.
fn local_date(time: DateTime<Utc>) -> NaiveDate {
    time.with_timezone(&Local).date_naive()
}

/// The rows, in the server's order (newest first).
pub fn rows(backups: &[AutoBackup]) -> Vec<AutoBackupRow> {
    backups
        .iter()
        .map(|backup| AutoBackupRow {
            id: backup.id,
            line: auto_backup::line(backup, local_date),
        })
        .collect()
}

/// The suggested file name for downloading `listed`.
pub fn file_name(listed: &AutoBackup) -> String {
    auto_backup::file_name(listed, local_date)
}

/// Writes the downloaded `backup` (listed as `listed`) to `path` and
/// returns the status.
///
/// # Errors
///
/// "Could not save …" when the file can't be written.
pub fn write_download(path: &Path, listed: &AutoBackup, backup: &Backup) -> Result<String, String> {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    std::fs::write(path, backup.to_json_pretty())
        .map(|()| messages::auto_backup_saved(local_date(listed.created_at), &name))
        .map_err(|error| format!("Could not save \"{name}\": {error}"))
}

#[cfg(test)]
mod tests {
    use txn_core::BackupCounts;

    use super::*;
    use crate::fixtures::sample_backup;

    fn listed(id: i64) -> AutoBackup {
        AutoBackup {
            id: AutoBackupId(id),
            created_at: DateTime::UNIX_EPOCH,
            counts: BackupCounts::default(),
        }
    }

    #[test]
    fn rows_keep_the_servers_order() {
        let ids: Vec<_> = rows(&[listed(2), listed(1)])
            .iter()
            .map(|row| row.id)
            .collect();
        assert_eq!(ids, [AutoBackupId(2), AutoBackupId(1)]);
    }

    #[test]
    fn rows_use_the_core_line() {
        assert_eq!(
            rows(&[listed(1)])[0].line,
            auto_backup::line(&listed(1), local_date)
        );
    }

    #[test]
    fn file_name_is_the_backup_name_of_its_local_date() {
        assert_eq!(
            file_name(&listed(1)),
            txn_core::backup::suggested_file_name(local_date(DateTime::UNIX_EPOCH))
        );
    }

    #[test]
    fn written_download_reads_back_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("auto.json");
        let backup = sample_backup();
        let message = write_download(&path, &listed(1), &backup).unwrap();
        let read = Backup::from_json(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            (read, message),
            (
                backup,
                messages::auto_backup_saved(local_date(DateTime::UNIX_EPOCH), "auto.json")
            )
        );
    }

    #[test]
    fn an_unwritable_path_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing").join("auto.json");
        assert!(write_download(&path, &listed(1), &sample_backup()).is_err());
    }
}
