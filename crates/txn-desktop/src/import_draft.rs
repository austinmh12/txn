//! The local copy of an unfinished import: an [`ImportDraft`] as JSON in
//! `<OS config dir>/txn-desktop/import-draft.json`, saved whenever the import
//! changes and restored at launch.
//!
//! A draft that cannot be read is renamed to `import-draft.json.bad`, so it
//! is neither lost nor reported again at every launch.

use std::io;
use std::path::{Path, PathBuf};

use txn_core::import::ImportDraft;

use crate::settings::APP_DIR;

/// Name of the draft file.
const FILE_NAME: &str = "import-draft.json";
/// Suffix added to a draft that could not be read.
const BAD_SUFFIX: &str = ".bad";

/// Where the draft lives: `<OS config dir>/txn-desktop/import-draft.json`,
/// or `None` if the OS has no config directory.
pub fn default_path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join(APP_DIR).join(FILE_NAME))
}

/// What was found at launch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Restore {
    /// No unfinished import.
    Nothing,
    /// The unfinished import to resume.
    Restored(Box<ImportDraft>),
    /// The draft could not be read; the message says why and where it went.
    Failed(String),
}

/// Reads and writes the draft file; with no path, nothing is kept.
#[derive(Debug, Clone, Default)]
pub struct DraftStore {
    path: Option<PathBuf>,
}

impl DraftStore {
    /// A store for the draft at `path` (`None` keeps nothing).
    pub const fn new(path: Option<PathBuf>) -> Self {
        Self { path }
    }

    /// Writes `draft`, creating the directory if needed. The JSON goes to a
    /// temporary file first, so a crash never leaves half a draft.
    ///
    /// # Errors
    ///
    /// Any I/O error creating the directory or writing the file.
    pub fn save(&self, draft: &ImportDraft) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let temp = with_suffix(path, ".tmp");
        std::fs::write(&temp, draft.to_json())?;
        std::fs::rename(&temp, path)
    }

    /// Deletes the draft; a missing one is fine.
    ///
    /// # Errors
    ///
    /// Any I/O error other than the file not existing.
    pub fn delete(&self) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        match std::fs::remove_file(path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// Reads the draft. One that cannot be read is renamed with a `.bad`
    /// suffix and reported.
    pub fn restore(&self) -> Restore {
        let Some(path) = &self.path else {
            return Restore::Nothing;
        };
        let problem = match std::fs::read_to_string(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Restore::Nothing,
            Err(error) => error.to_string(),
            Ok(json) => match ImportDraft::from_json(&json) {
                Ok(draft) => return Restore::Restored(Box::new(draft)),
                Err(error) => error.to_string(),
            },
        };
        let bad = with_suffix(path, BAD_SUFFIX);
        let kept = match std::fs::rename(path, &bad) {
            Ok(()) => format!("it was kept as \"{}\"", bad.display()),
            Err(error) => format!("it could not be set aside: {error}"),
        };
        Restore::Failed(format!(
            "Could not restore the unfinished import: {problem}; {kept}"
        ))
    }
}

/// `path` with `suffix` added to its file name, e.g. `draft.json.bad`.
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

#[cfg(test)]
mod tests {
    use txn_core::import::{ColumnMap, CsvOptions};

    use super::*;

    fn store() -> (tempfile::TempDir, PathBuf, DraftStore) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(APP_DIR).join(FILE_NAME);
        let store = DraftStore::new(Some(path.clone()));
        (dir, path, store)
    }

    fn draft() -> ImportDraft {
        ImportDraft::new(
            "bank.csv",
            "Date,Description,Amount\n11/3/2026,Tea,-2\n",
            CsvOptions::default(),
            ColumnMap::default(),
            None,
        )
    }

    fn bad_path(path: &Path) -> PathBuf {
        with_suffix(path, BAD_SUFFIX)
    }

    #[test]
    fn missing_file_restores_nothing() {
        let (_dir, _, store) = store();
        assert_eq!(store.restore(), Restore::Nothing);
    }

    #[test]
    fn saved_draft_is_restored() {
        let (_dir, _, store) = store();
        store.save(&draft()).unwrap();
        assert_eq!(store.restore(), Restore::Restored(Box::new(draft())));
    }

    #[test]
    fn save_replaces_the_previous_draft() {
        let (_dir, _, store) = store();
        store
            .save(&ImportDraft::new(
                "old.csv",
                "",
                CsvOptions::default(),
                ColumnMap::default(),
                None,
            ))
            .unwrap();
        store.save(&draft()).unwrap();
        assert_eq!(store.restore(), Restore::Restored(Box::new(draft())));
    }

    #[test]
    fn delete_removes_the_draft() {
        let (_dir, path, store) = store();
        store.save(&draft()).unwrap();
        store.delete().unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn deleting_a_missing_draft_is_fine() {
        let (_dir, _, store) = store();
        assert!(store.delete().is_ok());
    }

    #[test]
    fn damaged_draft_is_reported() {
        let (_dir, path, store) = store();
        store.save(&draft()).unwrap();
        std::fs::write(&path, "{ not json").unwrap();
        assert!(matches!(store.restore(), Restore::Failed(message)
            if message.starts_with("Could not restore the unfinished import: the unfinished import is damaged")));
    }

    #[test]
    fn damaged_draft_is_renamed_bad() {
        let (_dir, path, store) = store();
        store.save(&draft()).unwrap();
        std::fs::write(&path, "{ not json").unwrap();
        store.restore();
        assert_eq!(
            (path.exists(), std::fs::read_to_string(bad_path(&path)).ok()),
            (false, Some("{ not json".to_owned()))
        );
    }

    #[test]
    fn damaged_draft_is_reported_once() {
        let (_dir, path, store) = store();
        store.save(&draft()).unwrap();
        std::fs::write(&path, "{ not json").unwrap();
        store.restore();
        assert_eq!(store.restore(), Restore::Nothing);
    }

    #[test]
    fn newer_draft_is_reported() {
        let (_dir, path, store) = store();
        store.save(&draft()).unwrap();
        std::fs::write(&path, "{\"version\": 99}").unwrap();
        assert!(
            matches!(store.restore(), Restore::Failed(message) if message.contains("newer version"))
        );
    }

    #[test]
    fn unreadable_draft_is_reported() {
        let (_dir, path, store) = store();
        // A directory where the file should be cannot be read as text.
        std::fs::create_dir_all(&path).unwrap();
        assert!(matches!(store.restore(), Restore::Failed(_)));
    }

    #[test]
    fn without_a_path_nothing_is_kept() {
        let store = DraftStore::new(None);
        store.save(&draft()).unwrap();
        assert_eq!(store.restore(), Restore::Nothing);
    }

    #[test]
    fn default_path_is_in_app_config_dir() {
        if let Some(path) = default_path() {
            assert!(path.ends_with(Path::new(APP_DIR).join(FILE_NAME)));
        }
    }
}
