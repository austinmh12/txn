//! User preferences kept between runs, stored as a tiny `key = "value"` file
//! (`settings.toml`) in the OS config directory, e.g.
//! `%APPDATA%\txn-tui\settings.toml` on Windows or
//! `~/.config/txn-tui/settings.toml` on Linux.
//!
//! Parsing is lenient: unknown keys, comments and unreadable values fall back
//! to the defaults, so a hand-edited or outdated file never stops the app.

use std::io;
use std::path::{Path, PathBuf};

use crate::app::Page;

/// Directory (inside the OS config dir) holding the settings file.
pub const APP_DIR: &str = "txn-tui";
/// Name of the settings file.
const FILE_NAME: &str = "settings.toml";
/// Key of the startup tab setting.
const START_PAGE_KEY: &str = "start_page";

/// Everything stored in the settings file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Settings {
    /// The page shown on launch.
    pub start_page: Page,
}

impl Settings {
    /// Reads settings from file `text`, keeping defaults for anything missing
    /// or unrecognised.
    pub fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim().trim_matches('"');
            if key.trim() == START_PAGE_KEY
                && let Some(page) = Page::from_key(value)
            {
                settings.start_page = page;
            }
        }
        settings
    }

    /// The file contents for these settings.
    pub fn render(self) -> String {
        format!("{START_PAGE_KEY} = \"{}\"\n", self.start_page.key())
    }

    /// Loads settings from `path`; a missing file gives the defaults.
    ///
    /// # Errors
    ///
    /// Any I/O error other than the file not existing.
    pub fn load(path: &Path) -> io::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => Ok(Self::parse(&text)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    /// Writes settings to `path`, creating its directory if needed.
    ///
    /// # Errors
    ///
    /// Any I/O error creating the directory or writing the file.
    pub fn save(self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, self.render())
    }
}

/// Where the settings file lives: `<OS config dir>/txn-tui/settings.toml`,
/// or `None` if the OS has no config directory.
pub fn default_path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join(APP_DIR).join(FILE_NAME))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A fresh, not-yet-existing settings path inside a temp directory that
    /// is deleted when the returned guard drops; keep it alive for the test.
    pub fn temp_settings_path() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(APP_DIR).join(FILE_NAME);
        (dir, path)
    }

    mod parse {
        use super::*;

        #[test]
        fn empty_file_gives_defaults() {
            assert_eq!(Settings::parse(""), Settings::default());
        }

        #[test]
        fn default_start_page_is_summary() {
            assert_eq!(Settings::default().start_page, Page::Summary);
        }

        #[test]
        fn reads_quoted_start_page() {
            assert_eq!(
                Settings::parse("start_page = \"entry\"\n").start_page,
                Page::Entry
            );
        }

        #[test]
        fn reads_lookahead_start_page() {
            assert_eq!(
                Settings::parse(
                    "start_page = \"lookahead\"
"
                )
                .start_page,
                Page::Lookahead
            );
        }

        #[test]
        fn reads_bare_value_case_insensitively() {
            assert_eq!(
                Settings::parse("start_page=Transactions").start_page,
                Page::Transactions
            );
        }

        #[test]
        fn unknown_value_keeps_default() {
            assert_eq!(
                Settings::parse("start_page = \"nowhere\"").start_page,
                Page::Summary
            );
        }

        #[test]
        fn debug_name_is_not_a_key() {
            assert_eq!(
                Settings::parse("start_page = \"Page::Bills\"").start_page,
                Page::Summary
            );
        }

        #[test]
        fn ignores_comments_and_unknown_keys() {
            let text = "# start_page = \"bills\"\ntheme = \"dark\"\nstart_page = \"import\"\n";
            assert_eq!(Settings::parse(text).start_page, Page::Import);
        }

        #[test]
        fn later_bad_value_keeps_earlier_good_one() {
            let text = "start_page = \"bills\"\nstart_page = \"?\"\n";
            assert_eq!(Settings::parse(text).start_page, Page::Bills);
        }
    }

    mod render {
        use super::*;

        #[test]
        fn round_trips_every_page() {
            for start_page in Page::ALL {
                let settings = Settings { start_page };
                assert_eq!(Settings::parse(&settings.render()), settings);
            }
        }

        #[test]
        fn writes_lookahead_key() {
            let settings = Settings {
                start_page: Page::Lookahead,
            };
            assert_eq!(
                settings.render(),
                "start_page = \"lookahead\"
"
            );
        }

        #[test]
        fn writes_quoted_lowercase_key() {
            let settings = Settings {
                start_page: Page::Entry,
            };
            assert_eq!(settings.render(), "start_page = \"entry\"\n");
        }
    }

    mod files {
        use super::*;

        #[test]
        fn missing_file_loads_defaults() {
            let (_dir, path) = temp_settings_path();
            assert_eq!(Settings::load(&path).unwrap(), Settings::default());
        }

        #[test]
        fn save_creates_directory_and_load_reads_it_back() {
            let (_dir, path) = temp_settings_path();
            let settings = Settings {
                start_page: Page::Accounts,
            };
            settings.save(&path).unwrap();
            assert_eq!(Settings::load(&path).unwrap(), settings);
        }

        #[test]
        fn save_fails_when_parent_is_a_file() {
            let (_dir, blocker) = temp_settings_path();
            Settings::default().save(&blocker).unwrap();
            let path = blocker.join(FILE_NAME);
            assert!(Settings::default().save(&path).is_err());
        }

        #[test]
        fn load_fails_when_path_is_a_directory() {
            let (dir, _path) = temp_settings_path();
            assert!(Settings::load(dir.path()).is_err());
        }

        #[test]
        fn default_path_is_in_app_config_dir() {
            if let Some(path) = default_path() {
                assert!(path.ends_with(Path::new(APP_DIR).join(FILE_NAME)));
            }
        }
    }
}
