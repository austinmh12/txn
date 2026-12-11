//! The local copy of an unfinished import: an [`ImportDraft`] as JSON in
//! `<OS config dir>/txn-desktop/`, saved whenever the import changes and
//! restored after signing in.
//!
//! Each server + username has its own draft file ([`path_for`]), so two
//! people sharing a computer never see each other's import.
//!
//! A draft that cannot be read is renamed with a `.bad` suffix, so it is
//! neither lost nor reported again at every sign-in.

use std::io;
use std::path::{Path, PathBuf};

use txn_core::ServerUrl;
use txn_core::import::ImportDraft;

/// Start of every draft file name.
const FILE_PREFIX: &str = "import-draft-";
/// Longest readable part (server and username) kept in a file name.
const MAX_READABLE: usize = 60;
/// Suffix added to a draft that could not be read.
const BAD_SUFFIX: &str = ".bad";

/// The draft file for `username` on `server`, inside `dir`, e.g.
/// `import-draft-budget.example.com-alice-1f2e3d4c5b6a7980.json`.
///
/// The name has a readable part (letters, digits, `.` and `-` only) and a
/// hash of the exact server and the lower-case username, so names that
/// read the same still get different files. Usernames ignore case, like
/// on the server.
pub fn path_for(dir: &Path, server: &ServerUrl, username: &str) -> PathBuf {
    let username = username.trim().to_lowercase();
    let host = server
        .as_str()
        .split_once("://")
        .map_or(server.as_str(), |(_, host)| host);
    let mut readable: String = format!("{host}-{username}")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    readable.truncate(MAX_READABLE);
    let hash = fnv1a(format!("{server}\n{username}").as_bytes());
    dir.join(format!("{FILE_PREFIX}{readable}-{hash:016x}.json"))
}

/// 64-bit FNV-1a: a hash that never changes between Rust versions, unlike
/// `std`'s `DefaultHasher`, so file names stay stable.
fn fnv1a(bytes: &[u8]) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;
    bytes.iter().fold(OFFSET, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(PRIME)
    })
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
        let path = dir.path().join("txn-desktop").join("import-draft.json");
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

    mod path_for {
        use super::*;

        fn server(text: &str) -> ServerUrl {
            ServerUrl::parse(text).unwrap()
        }

        fn name(server_text: &str, username: &str) -> String {
            path_for(Path::new("dir"), &server(server_text), username)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        }

        #[test]
        fn is_inside_the_given_directory() {
            let path = path_for(Path::new("dir"), &server("localhost:3000"), "alice");
            assert_eq!(path.parent(), Some(Path::new("dir")));
        }

        #[test]
        fn reads_as_server_and_username() {
            assert!(
                name("https://budget.example.com", "alice")
                    .starts_with("import-draft-budget.example.com-alice-")
            );
        }

        #[test]
        fn is_json() {
            let path = path_for(Path::new("dir"), &server("localhost:3000"), "alice");
            assert_eq!(path.extension(), Some("json".as_ref()));
        }

        #[test]
        fn differs_between_users() {
            assert_ne!(
                name("localhost:3000", "alice"),
                name("localhost:3000", "bob")
            );
        }

        #[test]
        fn differs_between_servers() {
            assert_ne!(
                name("localhost:3000", "alice"),
                name("localhost:3001", "alice")
            );
        }

        #[test]
        fn differs_between_http_and_https() {
            assert_ne!(
                name("http://budget.example.com", "alice"),
                name("https://budget.example.com", "alice")
            );
        }

        #[test]
        fn ignores_username_case() {
            assert_eq!(
                name("localhost:3000", "Alice"),
                name("localhost:3000", "alice")
            );
        }

        #[test]
        fn names_that_read_the_same_still_differ() {
            assert_ne!(name("localhost:3000", "a/b"), name("localhost:3000", "a?b"));
        }

        #[test]
        fn keeps_only_safe_characters() {
            let file = name("http://[::1]:3000", "Al ice/..\\:*");
            assert!(
                file.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')),
                "{file}"
            );
        }

        #[test]
        fn long_usernames_give_a_short_name() {
            let long = "x".repeat(500);
            assert!(name("localhost:3000", &long).len() < 120);
        }

        #[test]
        fn is_stable() {
            assert_eq!(
                name("localhost:3000", "alice"),
                "import-draft-localhost_3000-alice-23c2c1f68fad3ca3.json"
            );
        }
    }
}
