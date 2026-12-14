//! Back up, Restore and Delete all data on the Settings page.
//!
//! Back up downloads the server's backup as a JSON file. Restore reads a
//! file the user chose (checked here, before anything is sent) and, like
//! Delete all data, asks for the account password in a dialog
//! ([`PasswordDialog`]). A wrong password keeps the dialog open and the user
//! signed in, unlike a lost session.

use std::fmt;
use std::rc::Rc;

use chrono::NaiveDate;
use txn_core::api::RestoreSummary;
use txn_core::backup::suggested_file_name;
use txn_core::messages::{
    self, BACK_UP_FIRST, BAD_LOGIN, RESTORE, WRONG_PASSWORD, confirm_delete_all_data,
    confirm_restore,
};
use txn_core::{Backup, BackupCounts, Snapshot};

use super::api::{ApiError, ApiRequest};
use super::status::Status;

/// Label of the confirm button of the Delete all data dialog.
pub const DELETE_ALL_LABEL: &str = "Delete all data";

/// MIME type of a backup download.
pub const BACKUP_MIME: &str = "application/json";

/// A backup ready to be offered as a download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupFile {
    /// The suggested name, e.g. `txn-backup-2026-12-14.json`.
    pub file_name: String,
    /// The file's text.
    pub json: String,
    /// The status line message once it was offered.
    pub message: String,
}

/// The file for `backup`, named after `today` (the browser's date).
pub fn backup_file(backup: &Backup, today: NaiveDate) -> BackupFile {
    let file_name = suggested_file_name(today);
    let message = messages::backed_up(&backup.counts(), &file_name);
    BackupFile {
        file_name,
        json: backup.to_json_pretty(),
        message,
    }
}

/// Parses the text of a file the user chose to restore; the error is the
/// message to show.
///
/// # Errors
///
/// The core's text for a file that isn't a usable backup.
pub fn read_backup(text: &str) -> Result<Backup, String> {
    Backup::from_json(text).map_err(|error| error.to_string())
}

/// The status line after `backup` was restored.
pub fn restored_status(backup: &Backup, summary: &RestoreSummary) -> Status {
    Status::success(messages::restored(backup.created_on(), &summary.restored))
}

/// What a [`PasswordDialog`] is confirming.
#[derive(Debug, Clone, PartialEq)]
pub enum DialogKind {
    /// Replace everything with this backup.
    Restore(Rc<Backup>),
    /// Delete every transaction, account and category.
    DeleteAll,
}

/// The confirmation dialog of Restore and Delete all data: the question, a
/// Password field and the confirm button.
#[derive(Clone, PartialEq)]
pub struct PasswordDialog {
    /// What is being confirmed.
    pub kind: DialogKind,
    /// The confirmation text.
    pub prompt: String,
    /// The password as typed.
    pub password: String,
    /// Why the last attempt failed, if it did.
    pub error: Option<String>,
    /// Whether the request is in flight (the dialog is disabled).
    pub busy: bool,
}

impl fmt::Debug for PasswordDialog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasswordDialog")
            .field("prompt", &self.prompt)
            .field("password", &"***")
            .field("error", &self.error)
            .field("busy", &self.busy)
            .finish_non_exhaustive()
    }
}

impl PasswordDialog {
    fn new(kind: DialogKind, prompt: String) -> Self {
        Self {
            kind,
            prompt,
            password: String::new(),
            error: None,
            busy: false,
        }
    }

    /// The dialog for restoring `backup` over the user's current `data`.
    pub fn restore(backup: Backup, data: &Snapshot) -> Self {
        let prompt = confirm_restore(
            backup.created_on(),
            &backup.counts(),
            &BackupCounts::of_snapshot(data),
        );
        Self::new(DialogKind::Restore(Rc::new(backup)), prompt)
    }

    /// The dialog for deleting all of the user's `data`.
    pub fn delete_all(data: &Snapshot) -> Self {
        Self::new(DialogKind::DeleteAll, confirm_delete_all_data(data))
    }

    /// The dialog's heading and confirm button.
    pub fn confirm_label(&self) -> &'static str {
        match self.kind {
            DialogKind::Restore(_) => RESTORE,
            DialogKind::DeleteAll => DELETE_ALL_LABEL,
        }
    }

    /// Whether the dialog has a "Back up first" button (Delete all data).
    pub fn offers_backup(&self) -> bool {
        matches!(self.kind, DialogKind::DeleteAll)
    }

    /// The label of that button.
    pub const fn backup_label() -> &'static str {
        BACK_UP_FIRST
    }

    /// Records the typed password and clears the last error.
    pub fn edit(&mut self, password: String) {
        self.password = password;
        self.error = None;
    }

    /// Whether the confirm button is enabled: a password is typed and
    /// nothing is in flight.
    pub fn can_confirm(&self) -> bool {
        !self.busy && !self.password.is_empty()
    }

    /// The request to send, marking the dialog busy. `None` when it can't
    /// be confirmed yet, or the request couldn't be built (then `error`
    /// says why).
    pub fn begin(&mut self) -> Option<ApiRequest> {
        if !self.can_confirm() {
            return None;
        }
        let request = match &self.kind {
            DialogKind::Restore(backup) => ApiRequest::restore(&self.password, backup),
            DialogKind::DeleteAll => ApiRequest::delete_all_data(&self.password),
        };
        match request {
            Ok(request) => {
                self.busy = true;
                self.error = None;
                Some(request)
            }
            Err(error) => {
                self.error = Some(error.to_string());
                None
            }
        }
    }

    /// Records a failed request. A wrong password (401 [`BAD_LOGIN`]) or any
    /// other error stays in the dialog; returns `true` when the session
    /// ended (any other 401), so the app returns to sign-in.
    pub fn failed(&mut self, error: &ApiError) -> bool {
        self.busy = false;
        match error {
            ApiError::Server {
                status: 401,
                message,
            } if message == BAD_LOGIN => {
                self.password.clear();
                self.error = Some(WRONG_PASSWORD.to_owned());
                false
            }
            _ if error.is_unauthorized() => true,
            _ => {
                self.error = Some(error.to_string());
                false
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/backup.rs"]
mod tests;
