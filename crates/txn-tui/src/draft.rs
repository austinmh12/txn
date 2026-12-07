//! The unfinished import, kept as JSON (`import-draft.json`) in the app's
//! config directory so the Import page can resume after a restart, e.g.
//! `%APPDATA%\txn-tui\import-draft.json` on Windows or
//! `~/.config/txn-tui/import-draft.json` on Linux.
//!
//! A draft that can't be read is moved aside to `import-draft.json.bad`, so
//! it neither fails every launch nor gets lost.

use std::io;
use std::path::{Path, PathBuf};

use txn_core::import::{DraftError, ImportDraft};

use txn_core::messages::capitalise;

use crate::settings::APP_DIR;

/// Name of the draft file.
pub const FILE_NAME: &str = "import-draft.json";
/// Name a draft that can't be read is moved to.
pub const BAD_FILE_NAME: &str = "import-draft.json.bad";
/// Name of the file written before replacing the draft, so a crash
/// mid-write never leaves a half-written draft.
const TEMP_FILE_NAME: &str = "import-draft.json.tmp";

/// Why a saved draft could not be restored.
#[derive(Debug, thiserror::Error)]
pub enum RestoreError {
    /// The file exists but could not be read.
    #[error("{0}")]
    Read(#[from] io::Error),
    /// The file is not a draft this build understands.
    #[error("{0}")]
    Draft(#[from] DraftError),
}

/// Where the unfinished import is kept: a directory holding
/// [`FILE_NAME`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftStore {
    dir: PathBuf,
}

impl DraftStore {
    /// A store keeping its file in `dir` (created when first saving).
    pub const fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// The draft file.
    pub fn path(&self) -> PathBuf {
        self.dir.join(FILE_NAME)
    }

    /// Where a draft that can't be read is moved.
    pub fn bad_path(&self) -> PathBuf {
        self.dir.join(BAD_FILE_NAME)
    }

    /// Writes `draft`, replacing any earlier one.
    ///
    /// # Errors
    ///
    /// Any I/O error creating the directory or writing the file.
    pub fn save(&self, draft: &ImportDraft) -> io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let temp = self.dir.join(TEMP_FILE_NAME);
        std::fs::write(&temp, draft.to_json())?;
        std::fs::rename(&temp, self.path())
    }

    /// Deletes the draft; a missing one is fine.
    ///
    /// # Errors
    ///
    /// Any I/O error other than the file not existing.
    pub fn delete(&self) -> io::Result<()> {
        match std::fs::remove_file(self.path()) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// Reads the draft; `Ok(None)` when there is none.
    ///
    /// # Errors
    ///
    /// A [`RestoreError`] when the file can't be read or isn't a draft. The
    /// file is then moved to [`DraftStore::bad_path`] (as far as possible).
    pub fn load(&self) -> Result<Option<ImportDraft>, RestoreError> {
        let path = self.path();
        let result = match std::fs::read_to_string(&path) {
            Ok(json) => ImportDraft::from_json(&json).map_err(RestoreError::from),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => Err(RestoreError::from(error)),
        };
        match result {
            Ok(draft) => Ok(Some(draft)),
            Err(error) => {
                // Best effort: if even the move fails the error below is
                // still shown, and the next launch tries again.
                let _ = set_aside(&path, &self.bad_path());
                Err(error)
            }
        }
    }

    /// The status line message for a failed [`DraftStore::load`].
    pub fn restore_failed(&self, error: &RestoreError) -> String {
        let kept = if !self.path().exists() && self.bad_path().exists() {
            format!("; it was kept as {}", self.bad_path().display())
        } else {
            String::new()
        };
        let error = match error {
            RestoreError::Read(error) => format!("Could not read the unfinished import: {error}"),
            RestoreError::Draft(error) => capitalise(&error.to_string()),
        };
        format!("{error}{kept}")
    }
}

/// Moves `path` to `bad`, replacing an older bad file.
fn set_aside(path: &Path, bad: &Path) -> io::Result<()> {
    std::fs::rename(path, bad)
}

/// The draft directory: `<OS config dir>/txn-tui`, or `None` if the OS has
/// no config directory.
pub fn default_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join(APP_DIR))
}

#[cfg(test)]
mod tests {
    use txn_core::import::{ColumnMap, CsvOptions};

    use super::*;

    /// A store in a fresh temp directory (deleted when the guard drops) whose
    /// own directory doesn't exist yet.
    fn temp_store() -> (tempfile::TempDir, DraftStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = DraftStore::new(dir.path().join(APP_DIR));
        (dir, store)
    }

    fn sample() -> ImportDraft {
        ImportDraft::new(
            "bank.csv",
            "Date,Description,Amount\n11/3/2026,A,-1\n",
            CsvOptions::default(),
            ColumnMap::default(),
            None,
        )
    }

    #[test]
    fn missing_draft_loads_as_none() {
        let (_dir, store) = temp_store();
        assert!(store.load().unwrap().is_none());
    }

    #[test]
    fn saved_draft_loads_back() {
        let (_dir, store) = temp_store();
        store.save(&sample()).unwrap();
        assert_eq!(store.load().unwrap(), Some(sample()));
    }

    #[test]
    fn save_creates_the_directory() {
        let (_dir, store) = temp_store();
        store.save(&sample()).unwrap();
        assert!(store.path().is_file());
    }

    #[test]
    fn save_leaves_no_temp_file() {
        let (_dir, store) = temp_store();
        store.save(&sample()).unwrap();
        assert!(!store.dir.join(TEMP_FILE_NAME).exists());
    }

    #[test]
    fn delete_removes_the_draft() {
        let (_dir, store) = temp_store();
        store.save(&sample()).unwrap();
        store.delete().unwrap();
        assert!(!store.path().exists());
    }

    #[test]
    fn deleting_a_missing_draft_is_fine() {
        let (_dir, store) = temp_store();
        assert!(store.delete().is_ok());
    }

    #[test]
    fn damaged_draft_is_an_error() {
        let (_dir, store) = temp_store();
        std::fs::create_dir_all(&store.dir).unwrap();
        std::fs::write(store.path(), "{not json").unwrap();
        assert!(matches!(
            store.load(),
            Err(RestoreError::Draft(DraftError::Corrupt(_)))
        ));
    }

    #[test]
    fn damaged_draft_is_moved_aside() {
        let (_dir, store) = temp_store();
        std::fs::create_dir_all(&store.dir).unwrap();
        std::fs::write(store.path(), "{not json").unwrap();
        let _ = store.load();
        assert_eq!(
            (
                store.path().exists(),
                std::fs::read_to_string(store.bad_path()).unwrap()
            ),
            (false, "{not json".to_owned())
        );
    }

    #[test]
    fn moving_aside_replaces_an_older_bad_file() {
        let (_dir, store) = temp_store();
        std::fs::create_dir_all(&store.dir).unwrap();
        std::fs::write(store.bad_path(), "old").unwrap();
        std::fs::write(store.path(), "new").unwrap();
        let _ = store.load();
        assert_eq!(std::fs::read_to_string(store.bad_path()).unwrap(), "new");
    }

    #[test]
    fn newer_format_is_an_error() {
        let (_dir, store) = temp_store();
        std::fs::create_dir_all(&store.dir).unwrap();
        std::fs::write(store.path(), r#"{"version": 99}"#).unwrap();
        assert!(matches!(
            store.load(),
            Err(RestoreError::Draft(DraftError::NewerVersion(99)))
        ));
    }

    #[test]
    fn unreadable_draft_is_a_read_error() {
        let (_dir, store) = temp_store();
        // A directory where the file should be can't be read as text.
        std::fs::create_dir_all(store.path()).unwrap();
        assert!(matches!(store.load(), Err(RestoreError::Read(_))));
    }

    #[test]
    fn failure_message_names_the_kept_file() {
        let (_dir, store) = temp_store();
        std::fs::create_dir_all(&store.dir).unwrap();
        std::fs::write(store.path(), "{not json").unwrap();
        let error = store.load().unwrap_err();
        let message = store.restore_failed(&error);
        assert!(
            message.starts_with("The unfinished import is damaged")
                && message.ends_with(&format!("kept as {}", store.bad_path().display())),
            "{message}"
        );
    }

    #[test]
    fn default_dir_is_the_app_config_dir() {
        if let Some(dir) = default_dir() {
            assert!(dir.ends_with(APP_DIR));
        }
    }
}
