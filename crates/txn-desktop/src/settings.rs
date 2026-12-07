//! User preferences kept between runs, stored as a tiny `key = "value"` file
//! (`settings.toml`) in the OS config directory, e.g.
//! `%APPDATA%\txn-desktop\settings.toml` on Windows or
//! `~/.config/txn-desktop/settings.toml` on Linux.
//!
//! Parsing is lenient: unknown keys, comments and unreadable values fall back
//! to the defaults, so a hand-edited or outdated file never stops the app.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use gpui_kit::component::ThemeMode;

/// Directory (inside the OS config dir) holding the settings file.
const APP_DIR: &str = "txn-desktop";
/// Name of the settings file.
const FILE_NAME: &str = "settings.toml";
/// Key of the theme setting.
const THEME_KEY: &str = "theme";

/// The colour scheme the user picked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ThemeChoice {
    /// Always light (the original "Google Sheet" look).
    Light,
    /// Always dark.
    Dark,
    /// Follow the operating system's light/dark appearance; used until the
    /// user picks a theme.
    #[default]
    System,
}

impl ThemeChoice {
    /// Every choice, in the order the Settings page shows them.
    pub const ALL: [Self; 3] = [Self::Light, Self::Dark, Self::System];

    /// Button label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::System => "System",
        }
    }

    /// Value written to the settings file.
    const fn key(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }

    /// Parses a settings-file value (case-insensitive); `None` if unknown.
    fn from_key(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|choice| choice.key().eq_ignore_ascii_case(value))
    }

    /// The theme mode to show when the OS appearance is `system`.
    pub fn mode(self, system: ThemeMode) -> ThemeMode {
        match self {
            Self::Light => ThemeMode::Light,
            Self::Dark => ThemeMode::Dark,
            Self::System => system,
        }
    }
}

impl fmt::Display for ThemeChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Everything stored in the settings file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Settings {
    /// Light, dark or follow the OS.
    pub theme: ThemeChoice,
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
            if key.trim() == THEME_KEY
                && let Some(theme) = ThemeChoice::from_key(value)
            {
                settings.theme = theme;
            }
        }
        settings
    }

    /// The file contents for these settings.
    pub fn render(self) -> String {
        format!("{THEME_KEY} = \"{}\"\n", self.theme.key())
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

/// Where the settings file lives: `<OS config dir>/txn-desktop/settings.toml`,
/// or `None` if the OS has no config directory.
pub fn default_path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join(APP_DIR).join(FILE_NAME))
}

#[cfg(test)]
pub(crate) mod tests {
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
        fn default_theme_follows_system() {
            assert_eq!(Settings::default().theme, ThemeChoice::System);
        }

        #[test]
        fn reads_quoted_theme() {
            assert_eq!(
                Settings::parse("theme = \"dark\"\n").theme,
                ThemeChoice::Dark
            );
        }

        #[test]
        fn reads_bare_value_case_insensitively() {
            assert_eq!(Settings::parse("theme=System").theme, ThemeChoice::System);
        }

        #[test]
        fn unknown_value_keeps_default() {
            assert_eq!(
                Settings::parse("theme = \"neon\"").theme,
                ThemeChoice::System
            );
        }

        #[test]
        fn ignores_comments_and_unknown_keys() {
            let text = "# theme = \"dark\"\nfont = \"big\"\ntheme = \"system\"\n";
            assert_eq!(Settings::parse(text).theme, ThemeChoice::System);
        }
    }

    mod render {
        use super::*;

        #[test]
        fn round_trips_every_theme() {
            for theme in ThemeChoice::ALL {
                let settings = Settings { theme };
                assert_eq!(Settings::parse(&settings.render()), settings);
            }
        }

        #[test]
        fn writes_quoted_lowercase_value() {
            let settings = Settings {
                theme: ThemeChoice::Dark,
            };
            assert_eq!(settings.render(), "theme = \"dark\"\n");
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
                theme: ThemeChoice::System,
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
        fn default_path_is_in_app_config_dir() {
            if let Some(path) = default_path() {
                assert!(path.ends_with(Path::new(APP_DIR).join(FILE_NAME)));
            }
        }
    }

    mod mode {
        use super::*;

        #[test]
        fn light_ignores_dark_system() {
            assert_eq!(ThemeChoice::Light.mode(ThemeMode::Dark), ThemeMode::Light);
        }

        #[test]
        fn dark_ignores_light_system() {
            assert_eq!(ThemeChoice::Dark.mode(ThemeMode::Light), ThemeMode::Dark);
        }

        #[test]
        fn system_follows_the_os() {
            assert_eq!(ThemeChoice::System.mode(ThemeMode::Dark), ThemeMode::Dark);
        }
    }
}
