//! The unfinished import, kept as JSON in the app's config directory so the
//! Import page can resume after a restart, e.g.
//! `%APPDATA%\txn-tui\import-draft-localhost_3000-alice-<hash>.json` on
//! Windows or `~/.config/txn-tui/import-draft-….json` on Linux.
//!
//! Each server + username has its own file ([`DraftStore::for_user`]), so
//! signing in as someone else (or to another server) never shows or
//! overwrites another account's import. The name is a readable part plus a
//! stable hash of the server URL and the lower-cased username.
//!
//! A draft that can't be read is moved aside to `<name>.json.bad`, so it
//! neither fails every launch nor gets lost.

use std::io;
use std::path::{Path, PathBuf};

use txn_core::ServerUrl;
use txn_core::import::{DraftError, ImportDraft};

use txn_core::messages::capitalise;

use crate::settings::APP_DIR;

/// Start of every draft file name.
pub const FILE_STEM: &str = "import-draft";
/// Most characters of the server and of the username kept in a file name.
const READABLE_PART_LEN: usize = 32;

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

/// Where the unfinished import is kept: a file `<stem>.json` in a
/// directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftStore {
    dir: PathBuf,
    stem: String,
}

impl DraftStore {
    /// A store keeping `import-draft.json` in `dir` (tests only; the app
    /// uses [`DraftStore::for_user`]).
    #[cfg(test)]
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            stem: FILE_STEM.to_owned(),
        }
    }

    /// The store for `username` on `server`, keeping its file in `dir`
    /// (created when first saving).
    pub fn for_user(dir: PathBuf, server: &ServerUrl, username: &str) -> Self {
        Self {
            dir,
            stem: file_stem(server, username),
        }
    }

    /// The draft file.
    pub fn path(&self) -> PathBuf {
        self.dir.join(format!("{}.json", self.stem))
    }

    /// Where a draft that can't be read is moved.
    pub fn bad_path(&self) -> PathBuf {
        self.dir.join(format!("{}.json.bad", self.stem))
    }

    /// Written before replacing the draft, so a crash mid-write never leaves
    /// a half-written draft.
    fn temp_path(&self) -> PathBuf {
        self.dir.join(format!("{}.json.tmp", self.stem))
    }

    /// Writes `draft`, replacing any earlier one.
    ///
    /// # Errors
    ///
    /// Any I/O error creating the directory or writing the file.
    pub fn save(&self, draft: &ImportDraft) -> io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let temp = self.temp_path();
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

/// The draft file name (without `.json`) for `username` on `server`, e.g.
/// `import-draft-localhost_3000-alice-0123456789abcdef`. Usernames are
/// unique ignoring case, so the username is lower-cased first.
fn file_stem(server: &ServerUrl, username: &str) -> String {
    let username = username.trim().to_lowercase();
    let host = server
        .as_str()
        .split_once("://")
        .map_or(server.as_str(), |(_, host)| host);
    let hash = fnv1a(format!("{server}\n{username}").as_bytes());
    format!(
        "{FILE_STEM}-{}-{}-{hash:016x}",
        readable(host),
        readable(&username)
    )
}

/// `text` safe for a file name on every OS: ASCII letters and digits, `-`
/// and `.` kept, anything else `_`, at most [`READABLE_PART_LEN`] characters.
fn readable(text: &str) -> String {
    text.chars()
        .take(READABLE_PART_LEN)
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '.') {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

/// 64-bit FNV-1a: tiny and, unlike `std`'s hasher, the same in every Rust
/// version, so a draft's file name never changes between builds.
fn fnv1a(bytes: &[u8]) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;
    bytes.iter().fold(OFFSET, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(PRIME)
    })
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
        assert!(!store.temp_path().exists());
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

    mod per_user {
        use super::*;

        fn store_for(server: &str, username: &str) -> DraftStore {
            DraftStore::for_user(
                PathBuf::from("drafts"),
                &ServerUrl::parse(server).unwrap(),
                username,
            )
        }

        #[test]
        fn name_shows_the_server_and_username() {
            let path = store_for("localhost:3000", "alice").path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            assert!(
                name.starts_with("import-draft-localhost_3000-alice-")
                    && path.extension().is_some_and(|ext| ext == "json"),
                "{name}"
            );
        }

        #[test]
        fn is_in_the_given_directory() {
            assert!(
                store_for("localhost:3000", "alice")
                    .path()
                    .starts_with("drafts")
            );
        }

        #[test]
        fn same_user_and_server_share_a_file() {
            assert_eq!(
                store_for("localhost:3000", "alice").path(),
                store_for("http://localhost:3000/", "alice").path()
            );
        }

        #[test]
        fn username_case_does_not_matter() {
            assert_eq!(
                store_for("localhost:3000", "Alice").path(),
                store_for("localhost:3000", "alice").path()
            );
        }

        #[test]
        fn other_users_get_other_files() {
            assert_ne!(
                store_for("localhost:3000", "alice").path(),
                store_for("localhost:3000", "bob").path()
            );
        }

        #[test]
        fn other_servers_get_other_files() {
            assert_ne!(
                store_for("localhost:3000", "alice").path(),
                store_for("budget.example.com", "alice").path()
            );
        }

        #[test]
        fn scheme_alone_gives_another_file() {
            assert_ne!(
                store_for("http://budget.example.com", "alice").path(),
                store_for("https://budget.example.com", "alice").path()
            );
        }

        #[test]
        fn odd_characters_are_replaced() {
            let path = store_for("localhost", "a/b\\c:d é").path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            assert!(name.contains("-a_b_c_d__-"), "{name}");
        }

        #[test]
        fn hash_is_stable() {
            // Changing it would lose everyone's unfinished imports.
            assert_eq!(fnv1a(b"abc"), 0xe71f_a219_0541_574b);
        }

        #[test]
        fn bad_and_temp_files_follow_the_name() {
            let store = store_for("localhost:3000", "alice");
            let stem = store.stem.clone();
            assert_eq!(
                (store.bad_path(), store.temp_path()),
                (
                    PathBuf::from("drafts").join(format!("{stem}.json.bad")),
                    PathBuf::from("drafts").join(format!("{stem}.json.tmp"))
                )
            );
        }
    }

    #[test]
    fn default_dir_is_the_app_config_dir() {
        if let Some(dir) = default_dir() {
            assert!(dir.ends_with(APP_DIR));
        }
    }
}
