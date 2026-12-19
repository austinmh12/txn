//! Settings → Your data → Automatic backups…: the server's daily backups
//! (`GET /api/backups/automatic`), each with Download and Restore.
//!
//! Both fetch the backup (`GET /api/backups/automatic/{id}`). Download
//! saves it like Back up; Restore hands it to the Restore password dialog
//! ([`PasswordDialog::restore`](super::backup::PasswordDialog::restore)),
//! exactly as if the user had chosen that file. Dates use the browser's
//! offset, passed in.

use chrono::FixedOffset;
use txn_core::Backup;
use txn_core::auto_backup::{self, AutoBackup, AutoBackupId};
use txn_core::messages::{self, NO_AUTO_BACKUPS};

use super::api::{ApiError, ApiRequest};
use super::backup::BackupFile;

/// One row of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoBackupRow {
    /// The backup to download or restore.
    pub id: AutoBackupId,
    /// Its date and what it holds.
    pub line: String,
}

/// What a row's button asked for, while its backup is being fetched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoBackupAction {
    /// Save it as a file.
    Download,
    /// Open the Restore password dialog with it.
    Restore,
}

/// The dialog: loading, then the list.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AutoBackupDialog {
    /// The loaded backups, newest first; `None` while loading.
    pub backups: Option<Vec<AutoBackup>>,
    /// The backup being fetched and why, while a request is in flight.
    pub busy: Option<(AutoBackupId, AutoBackupAction)>,
    /// Why the last request failed.
    pub error: Option<String>,
}

/// The request listing the automatic backups (sent when the dialog opens).
pub fn list_request() -> ApiRequest {
    ApiRequest::automatic_backups()
}

/// The download of `backup` (taken as `listed`), named after its date at
/// `offset`.
pub fn download_file(backup: &Backup, listed: &AutoBackup, offset: FixedOffset) -> BackupFile {
    let date = |at: chrono::DateTime<chrono::Utc>| at.with_timezone(&offset).date_naive();
    let file_name = auto_backup::file_name(listed, date);
    let message = messages::auto_backup_saved(date(listed.created_at), &file_name);
    BackupFile {
        file_name,
        json: backup.to_json_pretty(),
        message,
    }
}

impl AutoBackupDialog {
    /// The dialog as just opened, waiting for the list.
    pub fn loading() -> Self {
        Self::default()
    }

    /// Whether the list is still being fetched.
    pub fn is_loading(&self) -> bool {
        self.backups.is_none() && self.error.is_none()
    }

    /// Records the fetched list.
    pub fn loaded(&mut self, backups: Vec<AutoBackup>) {
        self.backups = Some(backups);
        self.error = None;
    }

    /// The rows, newest first, dates at `offset`.
    pub fn rows(&self, offset: FixedOffset) -> Vec<AutoBackupRow> {
        self.backups
            .iter()
            .flatten()
            .map(|backup| AutoBackupRow {
                id: backup.id,
                line: auto_backup::line(backup, |at| at.with_timezone(&offset).date_naive()),
            })
            .collect()
    }

    /// The note for an empty list, once loaded.
    pub fn empty_note(&self) -> Option<&'static str> {
        self.backups
            .as_ref()
            .is_some_and(Vec::is_empty)
            .then_some(NO_AUTO_BACKUPS)
    }

    /// The listed backup `id`.
    pub fn backup(&self, id: AutoBackupId) -> Option<&AutoBackup> {
        self.backups.iter().flatten().find(|backup| backup.id == id)
    }

    /// The request fetching backup `id` for `action`, marking the dialog
    /// busy. `None` while another request runs or for an unlisted id.
    pub fn begin(&mut self, id: AutoBackupId, action: AutoBackupAction) -> Option<ApiRequest> {
        if self.busy.is_some() || self.backup(id).is_none() {
            return None;
        }
        self.busy = Some((id, action));
        self.error = None;
        Some(ApiRequest::automatic_backup(id))
    }

    /// The fetch finished: clears the busy mark.
    pub fn finished(&mut self) {
        self.busy = None;
    }

    /// Records a failed fetch; returns `true` when the session ended (401).
    /// A 404 means the backup is gone (replaced by a newer one): it leaves
    /// the list.
    pub fn failed(&mut self, error: &ApiError) -> bool {
        let busy = self.busy.take();
        if error.is_unauthorized() {
            return true;
        }
        if matches!(error, ApiError::Server { status: 404, .. })
            && let Some((gone, _)) = busy
            && let Some(backups) = &mut self.backups
        {
            backups.retain(|backup| backup.id != gone);
        }
        self.error = Some(error.to_string());
        false
    }
}

#[cfg(test)]
#[path = "tests/auto_backups.rs"]
mod tests;
