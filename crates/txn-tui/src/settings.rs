//! User preferences kept between runs, stored as a tiny `key = "value"` file
//! (`settings.toml`) in the OS config directory, e.g.
//! `%APPDATA%\txn-tui\settings.toml` on Windows or
//! `~/.config/txn-tui/settings.toml` on Linux.
//!
//! When "Remember me" is ticked on the sign-in screen the server address
//! and username are kept here too (`remember_host`, `remember_username`);
//! the password never is.
//!
//! Parsing is lenient: unknown keys, comments and unreadable values fall back
//! to the defaults, so a hand-edited or outdated file never stops the app.

use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};

use txn_core::{Remembered, sync};

use crate::app::Page;

/// Directory (inside the OS config dir) holding the settings file.
pub const APP_DIR: &str = "txn-tui";
/// Name of the settings file.
const FILE_NAME: &str = "settings.toml";
/// Key of the startup tab setting.
const START_PAGE_KEY: &str = "start_page";
/// Key of the minutes between automatic syncs.
const SYNC_MINUTES_KEY: &str = "sync_minutes";
/// Key of the remembered server address.
const REMEMBER_HOST_KEY: &str = "remember_host";
/// Key of the remembered username.
const REMEMBER_USERNAME_KEY: &str = "remember_username";

/// Everything stored in the settings file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The page shown on launch.
    pub start_page: Page,
    /// Minutes between automatic syncs with the database
    /// ([`sync::MIN_MINUTES`]..=[`sync::MAX_MINUTES`]).
    pub sync_minutes: u32,
    /// Server address and username to fill in on the sign-in screen.
    pub remembered: Option<Remembered>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            start_page: Page::default(),
            sync_minutes: sync::DEFAULT_MINUTES,
            remembered: None,
        }
    }
}

impl Settings {
    /// Reads settings from file `text`, keeping defaults for anything missing
    /// or unrecognised.
    pub fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        let mut sync_minutes = None;
        let mut host = None;
        let mut username = None;
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim().trim_matches('"');
            match key.trim() {
                START_PAGE_KEY => {
                    if let Some(page) = Page::from_key(value) {
                        settings.start_page = page;
                    }
                }
                SYNC_MINUTES_KEY => sync_minutes = Some(value),
                REMEMBER_HOST_KEY => host = Some(value),
                REMEMBER_USERNAME_KEY => username = Some(value),
                _ => {}
            }
        }
        settings.sync_minutes = sync::minutes_or_default(sync_minutes);
        settings.remembered = match (host, username) {
            (Some(host), Some(username)) if !host.is_empty() && !username.is_empty() => {
                Some(Remembered {
                    host: host.to_owned(),
                    username: username.to_owned(),
                })
            }
            _ => None,
        };
        settings
    }

    /// The file contents for these settings.
    pub fn render(&self) -> String {
        let mut text = format!(
            "{START_PAGE_KEY} = \"{}\"\n{SYNC_MINUTES_KEY} = \"{}\"\n",
            self.start_page.key(),
            self.sync_minutes
        );
        if let Some(Remembered { host, username }) = &self.remembered {
            let _ = write!(
                text,
                "{REMEMBER_HOST_KEY} = \"{host}\"\n{REMEMBER_USERNAME_KEY} = \"{username}\"\n"
            );
        }
        text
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
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, self.render())
    }

    /// Keeps `remembered` (from [`txn_core::SignInForm::to_remember`]; `None`
    /// forgets the stored values) and saves the settings to `path`.
    ///
    /// # Errors
    ///
    /// Any I/O error from [`Settings::save`].
    pub fn remember(&mut self, remembered: Option<Remembered>, path: &Path) -> io::Result<()> {
        self.remembered = remembered;
        self.save(path)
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
        fn default_sync_is_every_sixty_minutes() {
            assert_eq!(Settings::default().sync_minutes, 60);
        }

        #[test]
        fn reads_sync_minutes() {
            assert_eq!(
                Settings::parse(
                    "sync_minutes = \"15\"
"
                )
                .sync_minutes,
                15
            );
        }

        #[test]
        fn reads_bare_sync_minutes() {
            assert_eq!(Settings::parse("sync_minutes=5").sync_minutes, 5);
        }

        #[test]
        fn old_file_without_sync_minutes_syncs_every_sixty() {
            assert_eq!(
                Settings::parse(
                    "start_page = \"entry\"
"
                )
                .sync_minutes,
                60
            );
        }

        #[test]
        fn old_file_keeps_its_start_page() {
            assert_eq!(
                Settings::parse(
                    "start_page = \"entry\"
"
                )
                .start_page,
                Page::Entry
            );
        }

        #[test]
        fn invalid_sync_minutes_uses_sixty() {
            assert_eq!(Settings::parse("sync_minutes = \"soon\"").sync_minutes, 60);
        }

        #[test]
        fn out_of_range_sync_minutes_uses_sixty() {
            assert_eq!(Settings::parse("sync_minutes = \"0\"").sync_minutes, 60);
        }

        #[test]
        fn bad_sync_minutes_keeps_the_start_page() {
            let text = "start_page = \"bills\"
sync_minutes = \"99\"
";
            assert_eq!(Settings::parse(text).start_page, Page::Bills);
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
                let settings = Settings {
                    start_page,
                    ..Settings::default()
                };
                assert_eq!(Settings::parse(&settings.render()), settings);
            }
        }

        #[test]
        fn writes_lookahead_key() {
            let settings = Settings {
                start_page: Page::Lookahead,
                ..Settings::default()
            };
            assert!(settings.render().contains(
                "start_page = \"lookahead\"
"
            ));
        }

        #[test]
        fn writes_quoted_lowercase_key() {
            let settings = Settings {
                start_page: Page::Entry,
                ..Settings::default()
            };
            assert!(settings.render().contains(
                "start_page = \"entry\"
"
            ));
        }

        #[test]
        fn writes_sync_minutes() {
            let settings = Settings {
                sync_minutes: 15,
                ..Settings::default()
            };
            assert!(settings.render().contains(
                "sync_minutes = \"15\"
"
            ));
        }

        #[test]
        fn round_trips_sync_minutes() {
            let settings = Settings {
                start_page: Page::Bills,
                sync_minutes: 7,
                remembered: None,
            };
            assert_eq!(Settings::parse(&settings.render()), settings);
        }
    }

    mod remembered {
        use super::*;

        fn remembered(host: &str, username: &str) -> Remembered {
            Remembered {
                host: host.into(),
                username: username.into(),
            }
        }

        #[test]
        fn nothing_is_remembered_by_default() {
            assert_eq!(Settings::default().remembered, None);
        }

        #[test]
        fn reads_remembered_host_and_username() {
            let text = "remember_host = \"db.local\"\nremember_username = \"me\"\n";
            assert_eq!(
                Settings::parse(text).remembered,
                Some(remembered("db.local", "me"))
            );
        }

        #[test]
        fn host_without_username_is_not_remembered() {
            assert_eq!(
                Settings::parse("remember_host = \"db.local\"").remembered,
                None
            );
        }

        #[test]
        fn blank_values_are_not_remembered() {
            let text = "remember_host = \"\"\nremember_username = \"me\"\n";
            assert_eq!(Settings::parse(text).remembered, None);
        }

        #[test]
        fn round_trips() {
            let settings = Settings {
                remembered: Some(remembered("192.168.1.20", "postgres")),
                ..Settings::default()
            };
            assert_eq!(Settings::parse(&settings.render()), settings);
        }

        #[test]
        fn forgotten_values_are_not_written() {
            assert!(!Settings::default().render().contains("remember_"));
        }

        #[test]
        fn never_writes_a_password() {
            let settings = Settings {
                remembered: Some(remembered("db", "me")),
                ..Settings::default()
            };
            assert!(!settings.render().contains("password"));
        }

        #[test]
        fn remember_saves_the_values_to_the_file() {
            let (_dir, path) = temp_settings_path();
            let mut settings = Settings::default();
            settings
                .remember(Some(remembered("db", "me")), &path)
                .unwrap();
            assert_eq!(
                Settings::load(&path).unwrap().remembered,
                Some(remembered("db", "me"))
            );
        }

        #[test]
        fn remember_keeps_the_other_settings() {
            let (_dir, path) = temp_settings_path();
            let mut settings = Settings {
                start_page: Page::Bills,
                sync_minutes: 5,
                remembered: None,
            };
            settings.save(&path).unwrap();
            settings
                .remember(Some(remembered("db", "me")), &path)
                .unwrap();
            let loaded = Settings::load(&path).unwrap();
            assert_eq!((loaded.start_page, loaded.sync_minutes), (Page::Bills, 5));
        }

        #[test]
        fn remember_none_removes_the_values() {
            let (_dir, path) = temp_settings_path();
            let mut settings = Settings::default();
            settings
                .remember(Some(remembered("db", "me")), &path)
                .unwrap();
            settings.remember(None, &path).unwrap();
            assert_eq!(Settings::load(&path).unwrap().remembered, None);
        }

        #[test]
        fn remember_updates_the_settings_in_memory() {
            let (_dir, path) = temp_settings_path();
            let mut settings = Settings::default();
            settings
                .remember(Some(remembered("db", "me")), &path)
                .unwrap();
            assert_eq!(settings.remembered, Some(remembered("db", "me")));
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
                sync_minutes: 20,
                remembered: None,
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
