//! Window-free pieces of Back up…, Restore… and the password dialogs: reading
//! and writing the backup file, the texts, and how a failed server call
//! reaches the dialog.

use std::path::{Path, PathBuf};

use chrono::{Local, NaiveDate};
use txn_client::ClientError;
use txn_core::messages::{self, WRONG_PASSWORD};
use txn_core::{Backup, BackupCounts, Snapshot};

/// What the password dialog is for, and what happens once the password is
/// accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtectedAction {
    /// Replace everything with this backup.
    Restore(Box<Backup>),
    /// Delete all data.
    DeleteAll,
}

/// Why a password-protected call did not go through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rejection {
    /// The session is gone: back to the sign-in page.
    SessionEnded,
    /// Shown in the dialog, which stays open.
    Dialog(String),
}

/// Sorts a finished password-protected call into what the app does next.
/// A wrong password is [`WRONG_PASSWORD`] (the session stays); any other
/// failure (such as a 429 with the server's own text) shows its message.
pub fn classify<T>(
    result: Result<Result<T, ClientError>, tokio::task::JoinError>,
) -> Result<T, Rejection> {
    match result {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) if error.is_unauthorized() => Err(Rejection::SessionEnded),
        Ok(Err(ClientError::BadLogin)) => Err(Rejection::Dialog(WRONG_PASSWORD.to_owned())),
        Ok(Err(error)) => Err(Rejection::Dialog(error.to_string())),
        Err(error) => Err(Rejection::Dialog(format!(
            "background task failed: {error}"
        ))),
    }
}

/// Whether the dialog's button may be pressed: a password is typed.
pub fn can_submit(password: &str) -> bool {
    !password.is_empty()
}

/// The folder the save and open dialogs start in.
pub fn start_directory() -> PathBuf {
    dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// A path's last component, or the whole path.
fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Writes `backup` to `path` and returns the "Backed up …" status.
///
/// # Errors
///
/// The status bar message when the file cannot be written.
pub fn write_backup(path: &Path, backup: &Backup) -> Result<String, String> {
    let name = name_of(path);
    std::fs::write(path, backup.to_json_pretty())
        .map(|()| messages::backed_up(&backup.counts(), &name))
        .map_err(|error| format!("Could not save \"{name}\": {error}"))
}

/// Reads and checks a backup file.
///
/// # Errors
///
/// The status bar message when the file cannot be read or is not a usable
/// backup; nothing is sent to the server then.
pub fn read_backup(path: &Path) -> Result<Backup, String> {
    let name = name_of(path);
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("Could not read \"{name}\": {error}"))?;
    Backup::from_json(&text).map_err(|error| error.to_string())
}

/// The day the backup was made in the user's time zone.
pub fn created_on(backup: &Backup) -> NaiveDate {
    backup.created_at.with_timezone(&Local).date_naive()
}

/// The restore confirmation: the backup against what the user has now.
pub fn restore_prompt(backup: &Backup, data: &Snapshot) -> String {
    messages::confirm_restore(
        created_on(backup),
        &backup.counts(),
        &BackupCounts::of_snapshot(data),
    )
}

/// The status after a restore.
pub fn restored_message(backup: &Backup) -> String {
    messages::restored(created_on(backup), &backup.counts())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::sample_backup as sample;

    mod files {
        use super::*;

        #[test]
        fn written_backup_reads_back() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("b.json");
            write_backup(&path, &sample()).unwrap();
            assert_eq!(read_backup(&path).unwrap(), sample());
        }

        #[test]
        fn writing_reports_counts_and_file_name() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("b.json");
            let message = write_backup(&path, &sample()).unwrap();
            assert_eq!(message, messages::backed_up(&sample().counts(), "b.json"));
        }

        #[test]
        fn unwritable_path_is_reported() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("missing").join("b.json");
            let error = write_backup(&path, &sample()).unwrap_err();
            assert!(error.starts_with("Could not save \"b.json\": "));
        }

        #[test]
        fn missing_file_is_reported() {
            let dir = tempfile::tempdir().unwrap();
            let error = read_backup(&dir.path().join("nope.json")).unwrap_err();
            assert!(error.starts_with("Could not read \"nope.json\": "));
        }

        #[test]
        fn other_json_is_not_a_backup() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("x.json");
            std::fs::write(&path, "{\"hello\": 1}").unwrap();
            assert!(read_backup(&path).is_err());
        }

        #[test]
        fn garbage_is_rejected() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("x.json");
            std::fs::write(&path, "not json").unwrap();
            assert!(read_backup(&path).is_err());
        }
    }

    mod classify {
        use super::*;

        fn failed(error: ClientError) -> Result<(), Rejection> {
            classify::<()>(Ok(Err(error)))
        }

        #[test]
        fn success_passes_through() {
            assert_eq!(classify(Ok(Ok(3))), Ok(3));
        }

        #[test]
        fn wrong_password_stays_in_the_dialog() {
            assert_eq!(
                failed(ClientError::BadLogin),
                Err(Rejection::Dialog(WRONG_PASSWORD.to_owned()))
            );
        }

        #[test]
        fn too_many_attempts_shows_the_server_text() {
            let error = ClientError::Server {
                status: 429,
                message: "Too many attempts".into(),
            };
            assert_eq!(
                failed(error),
                Err(Rejection::Dialog("Too many attempts".into()))
            );
        }

        #[test]
        fn lost_session_ends_the_session() {
            assert_eq!(
                failed(ClientError::Unauthorized),
                Err(Rejection::SessionEnded)
            );
        }
    }

    mod texts {
        use super::*;

        #[test]
        fn submit_needs_a_password() {
            assert_eq!((can_submit(""), can_submit("x")), (false, true));
        }

        #[test]
        fn restore_prompt_compares_with_current_data() {
            let prompt = restore_prompt(&sample(), &Snapshot::default());
            assert!(prompt.starts_with("Replace all your data with the backup from "));
        }

        #[test]
        fn restored_message_names_the_counts() {
            assert!(restored_message(&sample()).starts_with("Restored the backup from "));
        }
    }
}
