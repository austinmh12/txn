//! User preferences kept between runs, stored as a tiny `key = "value"` file
//! (`settings.toml`) in the OS config directory, e.g.
//! `%APPDATA%\txn-desktop\settings.toml` on Windows or
//! `~/.config/txn-desktop/settings.toml` on Linux. It holds the theme, start
//! page, minutes between automatic syncs (`sync_minutes`), colours and the
//! remembered sign-in (`remember_host`, `remember_username`; never the
//! password).
//!
//! Parsing is lenient: unknown keys, comments and unreadable values fall back
//! to the defaults, so a hand-edited or outdated file never stops the app.

use std::fmt::{self, Write as _};
use std::io;
use std::path::{Path, PathBuf};

use gpui_kit::component::ThemeMode;
use txn_core::colors::{ColorRole, Palette, Rgb};
use txn_core::sync::{DEFAULT_MINUTES, minutes_or_default};

use txn_core::Remembered;

use crate::ui::app::Page;

/// Directory (inside the OS config dir) holding the settings file.
pub const APP_DIR: &str = "txn-desktop";
/// Name of the settings file.
const FILE_NAME: &str = "settings.toml";
/// Key of the theme setting.
const THEME_KEY: &str = "theme";
/// Key of the page shown at launch.
const START_PAGE_KEY: &str = "start_page";
/// Key of the minutes between automatic syncs.
const SYNC_MINUTES_KEY: &str = "sync_minutes";
/// Key of the remembered server address.
const REMEMBER_HOST_KEY: &str = "remember_host";
/// Key of the remembered username.
const REMEMBER_USERNAME_KEY: &str = "remember_username";
/// Prefix of the colour keys, e.g. `color.good`.
const COLOR_PREFIX: &str = "color.";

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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Light, dark or follow the OS.
    pub theme: ThemeChoice,
    /// The page shown when the app opens.
    pub start_page: Page,
    /// Colour overrides; unset roles use the theme default.
    pub colors: Palette,
    /// Minutes between automatic syncs (1 to 60).
    pub sync_minutes: u32,
    /// Server address and username filled in on the sign-in page ("Remember
    /// me"); `None` when nothing is remembered.
    pub remembered: Option<Remembered>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::default(),
            start_page: Page::default(),
            colors: Palette::default(),
            sync_minutes: DEFAULT_MINUTES,
            remembered: None,
        }
    }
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
            settings.read(key.trim(), value.trim());
        }
        settings
    }

    /// Applies one `key = value` line (`raw` still quoted), ignoring unknown
    /// keys and values.
    fn read(&mut self, key: &str, raw: &str) {
        if key == REMEMBER_HOST_KEY || key == REMEMBER_USERNAME_KEY {
            self.read_remembered(key == REMEMBER_HOST_KEY, unquote(raw));
            return;
        }
        let value = raw.trim_matches('"');
        if key == THEME_KEY {
            if let Some(theme) = ThemeChoice::from_key(value) {
                self.theme = theme;
            }
        } else if key == START_PAGE_KEY {
            if let Some(page) = Page::from_key(value) {
                self.start_page = page;
            }
        } else if key == SYNC_MINUTES_KEY {
            self.sync_minutes = minutes_or_default(Some(value));
        } else if let Some(role) = color_role(key)
            && let Ok(color) = value.parse::<Rgb>()
        {
            self.colors.set(role, Some(color));
        }
    }

    /// The file contents for these settings: theme, start page, sync
    /// minutes, one line per colour override, then the remembered sign-in.
    pub fn render(&self) -> String {
        let mut text = format!(
            "{THEME_KEY} = \"{}\"\n{START_PAGE_KEY} = \"{}\"\n{SYNC_MINUTES_KEY} = {}\n",
            self.theme.key(),
            self.start_page.key(),
            self.sync_minutes
        );
        for role in ColorRole::ALL {
            if let Some(color) = self.colors.get(role) {
                // Writing to a String cannot fail.
                let _ = writeln!(text, "{COLOR_PREFIX}{} = \"{color}\"", role.key());
            }
        }
        if let Some(remembered) = &self.remembered {
            let _ = writeln!(
                text,
                "{REMEMBER_HOST_KEY} = {}\n{REMEMBER_USERNAME_KEY} = {}",
                quote(&remembered.host),
                quote(&remembered.username)
            );
        }
        text
    }

    /// Sets the remembered host (`is_host`) or username; blank values are
    /// ignored so `remember_host = ""` remembers nothing.
    fn read_remembered(&mut self, is_host: bool, value: String) {
        if value.is_empty() {
            return;
        }
        let remembered = self.remembered.get_or_insert_with(Remembered::default);
        if is_host {
            remembered.host = value;
        } else {
            remembered.username = value;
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
}

/// `text` in double quotes, with `\\`, `"` and line breaks escaped so any
/// username survives a round trip through [`unquote`].
fn quote(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for c in text.chars() {
        match c {
            '\\' => quoted.push_str("\\\\"),
            '"' => quoted.push_str("\\\""),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            _ => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

/// Reads a value written by [`quote`]; a bare (unquoted) value is taken as is.
fn unquote(raw: &str) -> String {
    let Some(inner) = raw.strip_prefix('"').and_then(|r| r.strip_suffix('"')) else {
        return raw.to_owned();
    };
    let mut text = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            text.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => text.push('\n'),
            Some('r') => text.push('\r'),
            Some(other) => text.push(other),
            None => text.push('\\'),
        }
    }
    text
}

/// The colour role of a `color.<role>` key (prefix case-insensitive).
fn color_role(key: &str) -> Option<ColorRole> {
    let prefix = key.get(..COLOR_PREFIX.len())?;
    if !prefix.eq_ignore_ascii_case(COLOR_PREFIX) {
        return None;
    }
    ColorRole::from_key(key.get(COLOR_PREFIX.len()..)?)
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

    mod start_page {
        use super::*;

        #[test]
        fn defaults_to_summary() {
            assert_eq!(Settings::default().start_page, Page::Summary);
        }

        #[test]
        fn reads_page_key() {
            assert_eq!(
                Settings::parse("start_page = \"entry\"").start_page,
                Page::Entry
            );
        }

        #[test]
        fn reads_lookahead_key() {
            assert_eq!(
                Settings::parse("start_page = \"lookahead\"").start_page,
                Page::Lookahead
            );
        }

        #[test]
        fn writes_lookahead_key() {
            let settings = Settings {
                start_page: Page::Lookahead,
                ..Settings::default()
            };
            assert!(settings.render().contains("start_page = \"lookahead\"\n"));
        }

        #[test]
        fn existing_files_still_load() {
            let text = "theme = \"dark\"\nstart_page = \"bills\"\n";
            assert_eq!(Settings::parse(text).start_page, Page::Bills);
        }

        #[test]
        fn unknown_page_falls_back_to_summary() {
            assert_eq!(
                Settings::parse("start_page = \"Nowhere\"").start_page,
                Page::Summary
            );
        }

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
    }

    mod sync_minutes {
        use super::*;

        #[test]
        fn defaults_to_sixty() {
            assert_eq!(Settings::default().sync_minutes, 60);
        }

        #[test]
        fn old_files_without_the_key_load_sixty() {
            let text = "theme = \"dark\"\nstart_page = \"bills\"\n";
            assert_eq!(Settings::parse(text).sync_minutes, 60);
        }

        #[test]
        fn reads_the_saved_minutes() {
            assert_eq!(Settings::parse("sync_minutes = 15").sync_minutes, 15);
        }

        #[test]
        fn reads_quoted_minutes() {
            assert_eq!(Settings::parse("sync_minutes = \"5\"").sync_minutes, 5);
        }

        #[test]
        fn out_of_range_falls_back_to_sixty() {
            assert_eq!(Settings::parse("sync_minutes = 0").sync_minutes, 60);
        }

        #[test]
        fn unreadable_falls_back_to_sixty() {
            assert_eq!(Settings::parse("sync_minutes = soon").sync_minutes, 60);
        }

        #[test]
        fn writes_the_minutes() {
            let settings = Settings {
                sync_minutes: 10,
                ..Settings::default()
            };
            assert!(settings.render().contains("sync_minutes = 10\n"));
        }

        #[test]
        fn round_trips() {
            let settings = Settings {
                sync_minutes: 1,
                ..Settings::default()
            };
            assert_eq!(Settings::parse(&settings.render()), settings);
        }
    }

    mod colors {
        use super::*;

        const MINT: Rgb = Rgb::from_u32(0x00b7_e1cd);

        #[test]
        fn default_palette_is_theme_default() {
            assert!(Settings::default().colors.is_default());
        }

        #[test]
        fn reads_role_colour() {
            assert_eq!(
                Settings::parse("color.good = \"#b7e1cd\"").colors.good,
                Some(MINT)
            );
        }

        #[test]
        fn reads_role_key_case_insensitively() {
            assert_eq!(
                Settings::parse("Color.Accent=B7E1CD").colors.accent,
                Some(MINT)
            );
        }

        #[test]
        fn ignores_bad_colour() {
            assert_eq!(Settings::parse("color.bad = \"#nope\"").colors.bad, None);
        }

        #[test]
        fn ignores_unknown_role() {
            assert!(
                Settings::parse("color.purple = \"#b7e1cd\"")
                    .colors
                    .is_default()
            );
        }

        #[test]
        fn renders_only_set_roles() {
            let mut colors = Palette::default();
            colors.set(ColorRole::Neutral, Some(MINT));
            let settings = Settings {
                colors,
                ..Settings::default()
            };
            assert_eq!(
                settings.render(),
                "theme = \"system\"\nstart_page = \"summary\"\nsync_minutes = 60\ncolor.neutral = \"#b7e1cd\"\n"
            );
        }

        #[test]
        fn round_trips_every_role() {
            let mut colors = Palette::default();
            for (index, role) in (0_u32..).zip(ColorRole::ALL) {
                colors.set(role, Some(Rgb::from_u32(0x0010_2030 + index)));
            }
            let settings = Settings {
                colors,
                ..Settings::default()
            };
            assert_eq!(Settings::parse(&settings.render()), settings);
        }
    }

    mod remembered {
        use super::*;

        fn remembering(host: &str, username: &str) -> Settings {
            Settings {
                remembered: Some(Remembered {
                    host: host.into(),
                    username: username.into(),
                }),
                ..Settings::default()
            }
        }

        #[test]
        fn nothing_is_remembered_by_default() {
            assert_eq!(Settings::default().remembered, None);
        }

        #[test]
        fn reads_host_and_username() {
            let text = "remember_host = \"db.local\"\nremember_username = \"me\"\n";
            assert_eq!(
                Settings::parse(text).remembered,
                remembering("db.local", "me").remembered
            );
        }

        #[test]
        fn host_alone_is_remembered_with_blank_username() {
            assert_eq!(
                Settings::parse("remember_host = \"db\"").remembered,
                remembering("db", "").remembered
            );
        }

        #[test]
        fn blank_values_remember_nothing() {
            let text = "remember_host = \"\"\nremember_username = \"\"\n";
            assert_eq!(Settings::parse(text).remembered, None);
        }

        #[test]
        fn writes_both_keys() {
            assert!(
                remembering("db", "me")
                    .render()
                    .ends_with("remember_host = \"db\"\nremember_username = \"me\"\n")
            );
        }

        #[test]
        fn writes_nothing_when_forgotten() {
            assert!(!Settings::default().render().contains("remember"));
        }

        #[test]
        fn never_writes_a_password() {
            assert!(!remembering("db", "me").render().contains("password"));
        }

        #[test]
        fn round_trips() {
            let settings = remembering("db.example.com", "me@home");
            assert_eq!(Settings::parse(&settings.render()), settings);
        }

        #[test]
        fn round_trips_quotes_backslashes_and_newlines() {
            let settings = remembering("db", "a \"b\" \\c\nd\"");
            assert_eq!(Settings::parse(&settings.render()), settings);
        }

        #[test]
        fn reads_a_bare_username() {
            assert_eq!(
                Settings::parse("remember_host = db\nremember_username = me").remembered,
                remembering("db", "me").remembered
            );
        }

        #[test]
        fn save_keeps_it() {
            let (_dir, path) = temp_settings_path();
            let settings = remembering("db", "me");
            settings.save(&path).unwrap();
            assert_eq!(Settings::load(&path).unwrap(), settings);
        }
    }

    mod render {
        use super::*;

        #[test]
        fn round_trips_every_theme() {
            for theme in ThemeChoice::ALL {
                let settings = Settings {
                    theme,
                    ..Settings::default()
                };
                assert_eq!(Settings::parse(&settings.render()), settings);
            }
        }

        #[test]
        fn writes_quoted_lowercase_value() {
            let settings = Settings {
                theme: ThemeChoice::Dark,
                ..Settings::default()
            };
            assert_eq!(
                settings.render(),
                "theme = \"dark\"\nstart_page = \"summary\"\nsync_minutes = 60\n"
            );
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
                theme: ThemeChoice::Dark,
                start_page: Page::Bills,
                colors: Palette {
                    bad: Some(Rgb::from_u32(0x0012_3456)),
                    ..Palette::default()
                },
                sync_minutes: 5,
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
