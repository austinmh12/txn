//! What the terminal app keeps on this device between runs, stored as a tiny
//! `key = "value"` file (`settings.toml`) in the OS config directory, e.g.
//! `%APPDATA%\txn-tui\settings.toml` on Windows or
//! `~/.config/txn-tui/settings.toml` on Linux.
//!
//! Only "Remember me" lives here (`remember_server`, `remember_username`;
//! never a password), because it is needed before signing in. Everything
//! else (startup tab, sync interval) is the user's
//! [`txn_core::UserSettings`], kept on the server.
//!
//! Parsing is lenient: unknown keys (such as the old `start_page` and
//! `sync_minutes`), comments and blank values are ignored, so a hand-edited
//! or outdated file never stops the app. The old `remember_host` key is read
//! when `remember_server` is missing.

use std::io;
use std::path::{Path, PathBuf};

use txn_core::Remembered;

/// Directory (inside the OS config dir) holding the settings file.
pub const APP_DIR: &str = "txn-tui";
/// Name of the settings file.
const FILE_NAME: &str = "settings.toml";
/// Key of the remembered server address.
const REMEMBER_SERVER_KEY: &str = "remember_server";
/// Key the server address had before the app talked to `txn-server`.
const OLD_REMEMBER_HOST_KEY: &str = "remember_host";
/// Key of the remembered username.
const REMEMBER_USERNAME_KEY: &str = "remember_username";

/// Everything stored in the settings file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    /// Server address and username to fill in on the sign-in screen.
    pub remembered: Option<Remembered>,
}

impl Settings {
    /// Reads settings from file `text`, ignoring anything unrecognised.
    pub fn parse(text: &str) -> Self {
        let mut server = None;
        let mut old_host = None;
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
                REMEMBER_SERVER_KEY => server = Some(value),
                OLD_REMEMBER_HOST_KEY => old_host = Some(value),
                REMEMBER_USERNAME_KEY => username = Some(value),
                _ => {}
            }
        }
        let remembered = match (server.or(old_host), username) {
            (Some(server), Some(username)) if !server.is_empty() && !username.is_empty() => {
                Some(Remembered {
                    server: server.to_owned(),
                    username: username.to_owned(),
                })
            }
            _ => None,
        };
        Self { remembered }
    }

    /// The file contents for these settings.
    pub fn render(&self) -> String {
        match &self.remembered {
            Some(Remembered { server, username }) => format!(
                "{REMEMBER_SERVER_KEY} = \"{server}\"\n{REMEMBER_USERNAME_KEY} = \"{username}\"\n"
            ),
            None => String::new(),
        }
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

    fn remembered(server: &str, username: &str) -> Remembered {
        Remembered {
            server: server.into(),
            username: username.into(),
        }
    }

    mod parse {
        use super::*;

        #[test]
        fn empty_file_gives_defaults() {
            assert_eq!(Settings::parse(""), Settings::default());
        }

        #[test]
        fn nothing_is_remembered_by_default() {
            assert_eq!(Settings::default().remembered, None);
        }

        #[test]
        fn reads_remembered_server_and_username() {
            let text =
                "remember_server = \"https://budget.example.com\"\nremember_username = \"me\"\n";
            assert_eq!(
                Settings::parse(text).remembered,
                Some(remembered("https://budget.example.com", "me"))
            );
        }

        #[test]
        fn reads_the_old_host_key() {
            let text = "remember_host = \"db.local\"\nremember_username = \"me\"\n";
            assert_eq!(
                Settings::parse(text).remembered,
                Some(remembered("db.local", "me"))
            );
        }

        #[test]
        fn server_key_wins_over_the_old_host_key() {
            let text =
                "remember_host = \"old\"\nremember_server = \"new\"\nremember_username = \"me\"\n";
            assert_eq!(
                Settings::parse(text).remembered,
                Some(remembered("new", "me"))
            );
        }

        #[test]
        fn server_without_username_is_not_remembered() {
            assert_eq!(
                Settings::parse("remember_server = \"db.local\"").remembered,
                None
            );
        }

        #[test]
        fn blank_values_are_not_remembered() {
            let text = "remember_server = \"\"\nremember_username = \"me\"\n";
            assert_eq!(Settings::parse(text).remembered, None);
        }

        #[test]
        fn ignores_comments_and_old_keys() {
            let text =
                "# remember_server = \"x\"\nstart_page = \"repeats\"\nsync_minutes = \"5\"\n";
            assert_eq!(Settings::parse(text), Settings::default());
        }
    }

    mod render {
        use super::*;

        #[test]
        fn round_trips() {
            let settings = Settings {
                remembered: Some(remembered("http://localhost:3000", "alice")),
            };
            assert_eq!(Settings::parse(&settings.render()), settings);
        }

        #[test]
        fn writes_the_server_key() {
            let settings = Settings {
                remembered: Some(remembered("http://localhost:3000", "alice")),
            };
            assert!(
                settings
                    .render()
                    .contains("remember_server = \"http://localhost:3000\"\n")
            );
        }

        #[test]
        fn forgotten_values_are_not_written() {
            assert!(!Settings::default().render().contains("remember_"));
        }

        #[test]
        fn never_writes_a_password() {
            let settings = Settings {
                remembered: Some(remembered("db", "me")),
            };
            assert!(!settings.render().contains("password"));
        }

        #[test]
        fn never_writes_server_side_settings() {
            let settings = Settings {
                remembered: Some(remembered("db", "me")),
            };
            assert!(!settings.render().contains("start_page"));
        }
    }

    mod remember {
        use super::*;

        #[test]
        fn saves_the_values_to_the_file() {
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
        fn none_removes_the_values() {
            let (_dir, path) = temp_settings_path();
            let mut settings = Settings::default();
            settings
                .remember(Some(remembered("db", "me")), &path)
                .unwrap();
            settings.remember(None, &path).unwrap();
            assert_eq!(Settings::load(&path).unwrap().remembered, None);
        }

        #[test]
        fn updates_the_settings_in_memory() {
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
                remembered: Some(remembered("db", "me")),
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
