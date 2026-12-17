//! What this computer keeps between runs, stored as a tiny `key = "value"`
//! file (`settings.toml`) in the OS config directory, e.g.
//! `%APPDATA%\txn-desktop\settings.toml` on Windows or
//! `~/.config/txn-desktop/settings.toml` on Linux.
//!
//! The user's real settings (start page, theme, colours) live
//! on the server ([`txn_core::UserSettings`]) and are loaded after signing
//! in. This file only holds what is needed *before* signing in:
//!
//! - the remembered sign-in (`remember_server`, `remember_username`; never
//!   the password). Files from before user accounts used `remember_host`,
//!   which is still read.
//! - the remembered two-factor devices (`devices`, one JSON object of
//!   device tokens per server and username; see
//!   [`txn_core::two_factor::RememberedDevices`]). A token only skips the
//!   code step on this computer for 30 days; the password and the
//!   authenticator key are never stored.
//! - a copy of the last user's theme and colours, so the sign-in page looks
//!   like the app did. The server stays the source of truth.
//!
//! Parsing is lenient: unknown keys (such as the old `start_page` and
//! `sync_minutes`), comments and unreadable values fall back to the
//! defaults, so a hand-edited or outdated file never stops the app.

use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};

use gpui_kit::component::ThemeMode;
use txn_core::colors::{ColorRole, Palette, Rgb};
use txn_core::two_factor::RememberedDevices;
use txn_core::{Remembered, Theme, UserSettings};

/// Directory (inside the OS config dir) holding the settings file and the
/// import drafts.
pub const APP_DIR: &str = "txn-desktop";
/// Name of the settings file.
const FILE_NAME: &str = "settings.toml";
/// Key of the cached theme.
const THEME_KEY: &str = "theme";
/// Key of the remembered server address.
const REMEMBER_SERVER_KEY: &str = "remember_server";
/// The key older versions used for the remembered server.
const LEGACY_HOST_KEY: &str = "remember_host";
/// Key of the remembered username.
const REMEMBER_USERNAME_KEY: &str = "remember_username";
/// Key of the remembered two-factor device tokens.
const DEVICES_KEY: &str = "devices";
/// Prefix of the colour keys, e.g. `color.good`.
const COLOR_PREFIX: &str = "color.";

/// Every theme, in the order the Settings page shows them.
pub const THEMES: [Theme; 3] = [Theme::Light, Theme::Dark, Theme::System];

/// Button label of `theme`.
pub const fn theme_label(theme: Theme) -> &'static str {
    match theme {
        Theme::Light => "Light",
        Theme::Dark => "Dark",
        Theme::System => "System",
    }
}

/// Value written to the settings file.
const fn theme_key(theme: Theme) -> &'static str {
    match theme {
        Theme::Light => "light",
        Theme::Dark => "dark",
        Theme::System => "system",
    }
}

/// Parses a settings-file theme (case-insensitive); `None` if unknown.
fn theme_from_key(value: &str) -> Option<Theme> {
    THEMES
        .into_iter()
        .find(|theme| theme_key(*theme).eq_ignore_ascii_case(value))
}

/// The theme mode to show for `theme` when the OS appearance is `system`.
pub const fn theme_mode(theme: Theme, system: ThemeMode) -> ThemeMode {
    match theme {
        Theme::Light => ThemeMode::Light,
        Theme::Dark => ThemeMode::Dark,
        Theme::System => system,
    }
}

/// Everything stored in the settings file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    /// The last signed-in user's theme, for the sign-in page.
    pub theme: Theme,
    /// The last signed-in user's colours, for the sign-in page.
    pub colors: Palette,
    /// Server address and username filled in on the sign-in page ("Remember
    /// me"); `None` when nothing is remembered.
    pub remembered: Option<Remembered>,
    /// "Remember this device" tokens from two-factor sign-ins, per server
    /// and username. Signing out keeps them.
    pub devices: RememberedDevices,
}

impl Settings {
    /// Reads settings from file `text`, keeping defaults for anything missing
    /// or unrecognised.
    pub fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        let mut legacy_host = None;
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let (key, raw) = (key.trim(), value.trim());
            if key == LEGACY_HOST_KEY {
                legacy_host = Some(unquote(raw));
            } else {
                settings.read(key, raw);
            }
        }
        // `remember_host` only counts when there is no `remember_server`.
        if let Some(host) = legacy_host
            && settings
                .remembered
                .as_ref()
                .is_none_or(|remembered| remembered.server.is_empty())
        {
            settings.read_remembered(true, host);
        }
        settings
    }

    /// Applies one `key = value` line (`raw` still quoted), ignoring unknown
    /// keys and values.
    fn read(&mut self, key: &str, raw: &str) {
        if key == REMEMBER_SERVER_KEY || key == REMEMBER_USERNAME_KEY {
            self.read_remembered(key == REMEMBER_SERVER_KEY, unquote(raw));
            return;
        }
        if key == DEVICES_KEY {
            // An unreadable value just means no remembered devices.
            self.devices = serde_json::from_str(&unquote(raw)).unwrap_or_default();
            return;
        }
        let value = raw.trim_matches('"');
        if key == THEME_KEY {
            if let Some(theme) = theme_from_key(value) {
                self.theme = theme;
            }
        } else if let Some(role) = color_role(key)
            && let Ok(color) = value.parse::<Rgb>()
        {
            self.colors.set(role, Some(color));
        }
    }

    /// The file contents for these settings: theme, one line per colour
    /// override, then the remembered sign-in.
    pub fn render(&self) -> String {
        let mut text = format!("{THEME_KEY} = \"{}\"\n", theme_key(self.theme));
        for role in ColorRole::ALL {
            if let Some(color) = self.colors.get(role) {
                // Writing to a String cannot fail.
                let _ = writeln!(text, "{COLOR_PREFIX}{} = \"{color}\"", role.key());
            }
        }
        if let Some(remembered) = &self.remembered {
            let _ = writeln!(
                text,
                "{REMEMBER_SERVER_KEY} = {}\n{REMEMBER_USERNAME_KEY} = {}",
                quote(&remembered.server),
                quote(&remembered.username)
            );
        }
        if !self.devices.is_empty()
            && let Ok(json) = serde_json::to_string(&self.devices)
        {
            let _ = writeln!(text, "{DEVICES_KEY} = {}", quote(&json));
        }
        text
    }

    /// Sets the remembered server (`is_server`) or username; blank values
    /// are ignored so `remember_server = ""` remembers nothing.
    fn read_remembered(&mut self, is_server: bool, value: String) {
        if value.is_empty() {
            return;
        }
        let remembered = self.remembered.get_or_insert_with(Remembered::default);
        if is_server {
            remembered.server = value;
        } else {
            remembered.username = value;
        }
    }

    /// Copies the signed-in user's theme and colours, for the next sign-in
    /// page. Returns whether anything changed (and so needs saving).
    pub fn cache_appearance(&mut self, user: &UserSettings) -> bool {
        let changed = self.theme != user.theme || self.colors != user.colors;
        self.theme = user.theme;
        self.colors = user.colors;
        changed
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

/// This app's folder in the OS config directory (`<config dir>/txn-desktop`),
/// or `None` if the OS has none.
pub fn app_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join(APP_DIR))
}

/// Where the settings file lives: `<OS config dir>/txn-desktop/settings.toml`,
/// or `None` if the OS has no config directory.
pub fn default_path() -> Option<PathBuf> {
    app_dir().map(|dir| dir.join(FILE_NAME))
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
            assert_eq!(Settings::default().theme, Theme::System);
        }

        #[test]
        fn reads_quoted_theme() {
            assert_eq!(Settings::parse("theme = \"dark\"\n").theme, Theme::Dark);
        }

        #[test]
        fn reads_bare_value_case_insensitively() {
            assert_eq!(Settings::parse("theme=Light").theme, Theme::Light);
        }

        #[test]
        fn unknown_value_keeps_default() {
            assert_eq!(Settings::parse("theme = \"sepia\"").theme, Theme::System);
        }

        #[test]
        fn ignores_comments_and_unknown_keys() {
            let text = "# hi\ncolour = red\ntheme = \"dark\"\n";
            assert_eq!(Settings::parse(text).theme, Theme::Dark);
        }

        #[test]
        fn old_files_with_start_page_and_sync_minutes_still_load() {
            let text = "theme = \"dark\"\nstart_page = \"repeats\"\nsync_minutes = 5\n";
            assert_eq!(
                Settings::parse(text),
                Settings {
                    theme: Theme::Dark,
                    ..Settings::default()
                }
            );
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
                "theme = \"system\"\ncolor.neutral = \"#b7e1cd\"\n"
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

        fn remembering(server: &str, username: &str) -> Settings {
            Settings {
                remembered: Some(Remembered {
                    server: server.into(),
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
        fn reads_server_and_username() {
            let text =
                "remember_server = \"https://budget.example.com\"\nremember_username = \"me\"\n";
            assert_eq!(
                Settings::parse(text).remembered,
                remembering("https://budget.example.com", "me").remembered
            );
        }

        #[test]
        fn reads_the_old_host_key() {
            let text = "remember_host = \"db.local\"\nremember_username = \"me\"\n";
            assert_eq!(
                Settings::parse(text).remembered,
                remembering("db.local", "me").remembered
            );
        }

        #[test]
        fn server_wins_over_the_old_host_key() {
            let text = "remember_host = \"old\"\nremember_server = \"new\"\n";
            assert_eq!(
                Settings::parse(text).remembered,
                remembering("new", "").remembered
            );
        }

        #[test]
        fn server_alone_is_remembered_with_blank_username() {
            assert_eq!(
                Settings::parse("remember_server = \"db\"").remembered,
                remembering("db", "").remembered
            );
        }

        #[test]
        fn blank_values_remember_nothing() {
            let text = "remember_server = \"\"\nremember_username = \"\"\n";
            assert_eq!(Settings::parse(text).remembered, None);
        }

        #[test]
        fn writes_both_keys() {
            assert!(
                remembering("db", "me")
                    .render()
                    .ends_with("remember_server = \"db\"\nremember_username = \"me\"\n")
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
            let settings = remembering("https://db.example.com", "me@home");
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
                Settings::parse("remember_server = db\nremember_username = me").remembered,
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

    mod devices {
        use txn_core::ServerUrl;
        use txn_core::two_factor::DeviceToken;

        use super::*;

        fn server() -> ServerUrl {
            ServerUrl::parse("https://budget.example.com").unwrap()
        }

        fn with_device() -> Settings {
            let mut settings = Settings::default();
            settings
                .devices
                .set(&server(), "Me", DeviceToken::new("tok\"en"));
            settings
        }

        #[test]
        fn none_are_remembered_by_default() {
            assert!(Settings::default().devices.is_empty());
        }

        #[test]
        fn nothing_is_written_without_devices() {
            assert!(!Settings::default().render().contains("devices"));
        }

        #[test]
        fn round_trips() {
            assert_eq!(Settings::parse(&with_device().render()), with_device());
        }

        #[test]
        fn is_found_again_for_the_same_user() {
            let parsed = Settings::parse(&with_device().render());
            assert_eq!(
                parsed.devices.get(&server(), "me").map(DeviceToken::as_str),
                Some("tok\"en")
            );
        }

        #[test]
        fn garbage_means_no_devices() {
            assert!(Settings::parse("devices = \"not json\"").devices.is_empty());
        }

        #[test]
        fn forgetting_removes_the_line() {
            let mut settings = with_device();
            settings.devices.forget(&server(), "me");
            assert!(!settings.render().contains("devices"));
        }

        #[test]
        fn save_keeps_them() {
            let (_dir, path) = temp_settings_path();
            with_device().save(&path).unwrap();
            assert_eq!(Settings::load(&path).unwrap(), with_device());
        }
    }

    mod render {
        use super::*;

        #[test]
        fn round_trips_every_theme() {
            for theme in THEMES {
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
                theme: Theme::Dark,
                ..Settings::default()
            };
            assert_eq!(settings.render(), "theme = \"dark\"\n");
        }
    }

    mod cache_appearance {
        use super::*;

        fn user() -> UserSettings {
            UserSettings {
                theme: Theme::Dark,
                colors: Palette {
                    good: Some(Rgb::from_u32(0x0012_3456)),
                    ..Palette::default()
                },
                ..UserSettings::default()
            }
        }

        #[test]
        fn copies_theme_and_colours() {
            let mut settings = Settings::default();
            settings.cache_appearance(&user());
            assert_eq!(
                (settings.theme, settings.colors),
                (user().theme, user().colors)
            );
        }

        #[test]
        fn keeps_the_remembered_sign_in() {
            let remembered = Some(Remembered {
                server: "db".into(),
                username: "me".into(),
            });
            let mut settings = Settings {
                remembered: remembered.clone(),
                ..Settings::default()
            };
            settings.cache_appearance(&user());
            assert_eq!(settings.remembered, remembered);
        }

        #[test]
        fn reports_a_change() {
            assert!(Settings::default().cache_appearance(&user()));
        }

        #[test]
        fn reports_no_change_when_already_cached() {
            let mut settings = Settings::default();
            settings.cache_appearance(&user());
            assert!(!settings.cache_appearance(&user()));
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
                theme: Theme::Dark,
                colors: Palette {
                    bad: Some(Rgb::from_u32(0x0012_3456)),
                    ..Palette::default()
                },
                remembered: None,
                devices: RememberedDevices::default(),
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
            assert_eq!(theme_mode(Theme::Light, ThemeMode::Dark), ThemeMode::Light);
        }

        #[test]
        fn dark_ignores_light_system() {
            assert_eq!(theme_mode(Theme::Dark, ThemeMode::Light), ThemeMode::Dark);
        }

        #[test]
        fn system_follows_the_os() {
            assert_eq!(theme_mode(Theme::System, ThemeMode::Dark), ThemeMode::Dark);
        }
    }

    mod labels {
        use super::*;

        #[test]
        fn are_capitalised() {
            let labels: Vec<&str> = THEMES.into_iter().map(theme_label).collect();
            assert_eq!(labels, ["Light", "Dark", "System"]);
        }
    }
}
