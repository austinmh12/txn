//! The Settings page: the user's settings (kept on the server) and Change
//! password. Back up, Restore and Delete all data are in [`super::backup`].
//!
//! Theme, start page, sync interval and colours are one [`UserSettings`] on
//! the server, shared with the terminal and desktop apps. Each change is
//! made with [`edited`] and saved whole with `PUT /api/settings`. The
//! browser keeps only a copy of the theme and colours ([`appearance_cache`])
//! so `index.html` can apply them before the first paint.

use std::fmt;

use txn_core::api::PasswordChange;
use txn_core::bulk::{AmountWordsError, format_amount_words, parse_amount_words};
use txn_core::colors::{ColorRole, Rgb};
use txn_core::details::{PieSlicesError, parse_pie_slices};
use txn_core::messages::{
    BAD_LOGIN, PASSWORD_CHANGED, SETTINGS_SAVED, amount_words_set, pie_slices_set,
    track_new_accounts_set, upcoming_days_set,
};
use txn_core::settings::{
    SummarySection, UpcomingDaysError, UserSettings, format_upcoming_days, parse_upcoming_days,
};
use txn_core::{PasswordError, validate_new_password};

use super::api::ApiError;
use super::colors::{COLORS_STORAGE_KEY, palette_json};
use super::pages::Page;
use super::status::Status;
use super::theme::{THEME_STORAGE_KEY, Theme};

/// Browser storage keys used by earlier versions, which kept the start page
/// and sync interval on the device and one import draft for everyone. They
/// are removed when the app starts.
pub const LEGACY_STORAGE_KEYS: [&str; 3] = [
    "txn-web.start-page",
    "txn-web.sync-minutes",
    "txn-web.import-draft",
];

/// A change made on the Settings page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsEdit {
    /// Colour theme.
    Theme(Theme),
    /// The page the app opens on.
    StartPage(Page),
    /// How many categories or accounts the Details pies show (already checked).
    PieSlices(u32),
    /// The words whose descriptions must also match the amount (already parsed).
    AmountWords(Vec<String>),
    /// How many days ahead the Entry page's Upcoming Transactions looks
    /// (`None`: no limit; already parsed).
    UpcomingDays(Option<u32>),
    /// A role's custom colour, or `None` for the theme default.
    Color(ColorRole, Option<Rgb>),
    /// Fold (`true`) or unfold a Summary section.
    Fold(SummarySection, bool),
    /// Hide (`true`) or show the Getting started checklist.
    ChecklistHidden(bool),
    /// Whether accounts made from new names start tracked.
    TrackNewAccounts(bool),
}

/// Whether saving `edit` says nothing in the status line (only an error
/// would show): folding and hiding the checklist happen at once, on a click.
pub const fn saves_quietly(edit: &SettingsEdit) -> bool {
    matches!(
        edit,
        SettingsEdit::Fold(..) | SettingsEdit::ChecklistHidden(_)
    )
}

/// The status line after `edit` was saved.
pub fn save_message(edit: &SettingsEdit) -> String {
    match edit {
        SettingsEdit::PieSlices(n) => pie_slices_set(*n),
        SettingsEdit::AmountWords(words) => amount_words_set(words),
        SettingsEdit::UpcomingDays(days) => upcoming_days_set(*days),
        SettingsEdit::TrackNewAccounts(on) => track_new_accounts_set(*on),
        _ => SETTINGS_SAVED.to_owned(),
    }
}

/// The "Pie charts show the top [N] categories or accounts" input: what is
/// typed and why it was refused, if it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PieSlicesSetting {
    /// What is in the input, exactly as typed.
    pub text: String,
    /// Why the current input was refused, if it was.
    pub error: Option<PieSlicesError>,
}

impl PieSlicesSetting {
    /// The input showing the user's saved count.
    pub fn new(slices: u32) -> Self {
        Self {
            text: slices.to_string(),
            error: None,
        }
    }

    /// Records new input text and whether it is acceptable.
    pub fn set_text(&mut self, text: String) {
        self.error = parse_pie_slices(&text).err();
        self.text = text;
    }

    /// The message for refused input, shown beside it.
    pub fn error_text(&self) -> Option<String> {
        self.error.map(|error| error.to_string())
    }

    /// Follows a count that changed elsewhere (another device) unless the
    /// input is being edited here, so typing is never overwritten. Returns
    /// whether the input changed.
    pub fn follow(&mut self, slices: u32, editing: bool) -> bool {
        if editing || parse_pie_slices(&self.text).ok() == Some(slices) {
            return false;
        }
        *self = Self::new(slices);
        true
    }
}

/// What committing the pie slices input (Enter, leaving it, the arrows) does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PieSlicesCommit {
    /// A new valid count: save it.
    Save(u32),
    /// Valid but already the saved count: nothing to do.
    Unchanged,
    /// Refused: show the error.
    Invalid(PieSlicesError),
}

/// Decides what committing `text` does when `current` is saved.
pub fn pie_slices_commit(text: &str, current: u32) -> PieSlicesCommit {
    match parse_pie_slices(text) {
        Ok(n) if n == current => PieSlicesCommit::Unchanged,
        Ok(n) => PieSlicesCommit::Save(n),
        Err(error) => PieSlicesCommit::Invalid(error),
    }
}

/// The "Match the amount too for descriptions containing" input: what is
/// typed and why it was refused, if it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmountWordsSetting {
    /// What is in the input, exactly as typed.
    pub text: String,
    /// Why the current input was refused, if it was.
    pub error: Option<AmountWordsError>,
}

impl AmountWordsSetting {
    /// The input showing the user's saved words.
    pub fn new(words: &[String]) -> Self {
        Self {
            text: format_amount_words(words),
            error: None,
        }
    }

    /// Records new input text and whether it is acceptable.
    pub fn set_text(&mut self, text: String) {
        self.error = parse_amount_words(&text).err();
        self.text = text;
    }

    /// The message for refused input, shown beside it.
    pub fn error_text(&self) -> Option<String> {
        self.error.as_ref().map(ToString::to_string)
    }

    /// Follows words that changed elsewhere (another device) unless the
    /// input is being edited here, so typing is never overwritten. Returns
    /// whether the input changed.
    pub fn follow(&mut self, words: &[String], editing: bool) -> bool {
        if editing || parse_amount_words(&self.text).as_deref() == Ok(words) {
            return false;
        }
        *self = Self::new(words);
        true
    }
}

/// What committing the amount words input (change or leaving it) does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AmountWordsCommit {
    /// New valid words: save them.
    Save(Vec<String>),
    /// Valid but already the saved words: nothing to do.
    Unchanged,
    /// Refused: show the error.
    Invalid(AmountWordsError),
}

/// Decides what committing `text` does when `current` is saved.
pub fn amount_words_commit(text: &str, current: &[String]) -> AmountWordsCommit {
    match parse_amount_words(text) {
        Ok(words) if words == current => AmountWordsCommit::Unchanged,
        Ok(words) => AmountWordsCommit::Save(words),
        Err(error) => AmountWordsCommit::Invalid(error),
    }
}

/// The "Upcoming Transactions shows the next [N] days" input (blank: no
/// limit): what is typed and why it was refused, if it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpcomingDaysSetting {
    /// What is in the input, exactly as typed.
    pub text: String,
    /// Why the current input was refused, if it was.
    pub error: Option<UpcomingDaysError>,
}

impl UpcomingDaysSetting {
    /// The input showing the user's saved days.
    pub fn new(days: Option<u32>) -> Self {
        Self {
            text: format_upcoming_days(days),
            error: None,
        }
    }

    /// Records new input text and whether it is acceptable.
    pub fn set_text(&mut self, text: String) {
        self.error = parse_upcoming_days(&text).err();
        self.text = text;
    }

    /// The message for refused input, shown beside it.
    pub fn error_text(&self) -> Option<String> {
        self.error.map(|error| error.to_string())
    }

    /// Follows days that changed elsewhere (another device) unless the
    /// input is being edited here. Returns whether the input changed.
    pub fn follow(&mut self, days: Option<u32>, editing: bool) -> bool {
        if editing || parse_upcoming_days(&self.text) == Ok(days) {
            return false;
        }
        *self = Self::new(days);
        true
    }
}

/// What committing the upcoming days input (change or leaving it) does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpcomingDaysCommit {
    /// New valid days (`None`: no limit): save them.
    Save(Option<u32>),
    /// Valid but already the saved days: nothing to do.
    Unchanged,
    /// Refused: show the error.
    Invalid(UpcomingDaysError),
}

/// Decides what committing `text` does when `current` is saved.
pub fn upcoming_days_commit(text: &str, current: Option<u32>) -> UpcomingDaysCommit {
    match parse_upcoming_days(text) {
        Ok(days) if days == current => UpcomingDaysCommit::Unchanged,
        Ok(days) => UpcomingDaysCommit::Save(days),
        Err(error) => UpcomingDaysCommit::Invalid(error),
    }
}

/// `settings` with `edit` applied.
pub fn edited(mut settings: UserSettings, edit: SettingsEdit) -> UserSettings {
    match edit {
        SettingsEdit::PieSlices(n) => settings.pie_slices = n,
        SettingsEdit::AmountWords(words) => settings.amount_words = words,
        SettingsEdit::UpcomingDays(days) => settings.upcoming_days = days,
        SettingsEdit::Theme(theme) => settings.theme = theme.into(),
        SettingsEdit::StartPage(page) => settings.start_page = page.into(),
        SettingsEdit::Color(role, color) => settings.colors.set(role, color),
        SettingsEdit::Fold(section, folded) => settings.set_folded(section, folded),
        SettingsEdit::ChecklistHidden(hidden) => settings.checklist_hidden = hidden,
        SettingsEdit::TrackNewAccounts(on) => settings.track_new_accounts = on,
    }
    settings
}

/// The browser storage entries `(key, value)` that let `index.html`'s
/// pre-paint script apply `settings`' theme and colours. Only a cache: the
/// server's settings replace it after every sign-in.
pub fn appearance_cache(settings: &UserSettings) -> [(&'static str, String); 2] {
    [
        (
            THEME_STORAGE_KEY,
            Theme::from(settings.theme).value().to_owned(),
        ),
        (COLORS_STORAGE_KEY, palette_json(&settings.colors)),
    ]
}

/// A field of the Change password form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordField {
    /// The password in use now.
    Current,
    /// The new password.
    New,
    /// The new password again.
    Confirm,
}

/// A change typed in the Change password form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasswordEdit {
    /// Current password.
    Current(String),
    /// New password.
    New(String),
    /// New password again.
    Confirm(String),
}

/// What happened when changing the password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasswordOutcome {
    /// Changed: show this in the status line. This session stays signed in.
    Changed(Status),
    /// Refused (e.g. a wrong current password): show this in the status
    /// line and stay on the page.
    Failed(Status),
    /// The session ended: return to the sign-in page.
    SessionLost,
}

/// State of the Change password form. `Debug` hides the passwords.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct PasswordForm {
    /// Current password as typed.
    pub current: String,
    /// New password as typed.
    pub new: String,
    /// New password again, as typed.
    pub confirm: String,
    /// Whether the change is in flight (the form is disabled).
    pub busy: bool,
    /// Why the new password was refused, if it was.
    pub invalid: Option<PasswordError>,
}

impl fmt::Debug for PasswordForm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasswordForm")
            .field("current", &"***")
            .field("new", &"***")
            .field("confirm", &"***")
            .field("busy", &self.busy)
            .field("invalid", &self.invalid)
            .finish()
    }
}

impl PasswordForm {
    /// Applies a typed change and clears any validation error.
    pub fn edit(&mut self, edit: PasswordEdit) {
        match edit {
            PasswordEdit::Current(text) => self.current = text,
            PasswordEdit::New(text) => self.new = text,
            PasswordEdit::Confirm(text) => self.confirm = text,
        }
        self.invalid = None;
    }

    /// Checks the new password. Gives the change to send and marks the form
    /// busy, or records why it was refused. `None` while a change is
    /// already in flight.
    pub fn submit(&mut self) -> Option<PasswordChange> {
        if self.busy {
            return None;
        }
        match validate_new_password(&self.new, &self.confirm) {
            Ok(()) => {
                self.busy = true;
                self.invalid = None;
                Some(PasswordChange {
                    current: self.current.clone(),
                    new: self.new.clone(),
                })
            }
            Err(error) => {
                self.invalid = Some(error);
                None
            }
        }
    }

    /// Records the server's answer to `PUT /api/password`. Success clears
    /// the form. A wrong current password (401 [`BAD_LOGIN`]) is only an
    /// error; any other 401 means the session ended.
    pub fn finished(&mut self, result: Result<(), &ApiError>) -> PasswordOutcome {
        self.busy = false;
        match result {
            Ok(()) => {
                *self = Self::default();
                PasswordOutcome::Changed(Status::success(PASSWORD_CHANGED))
            }
            Err(error) if error.is_unauthorized() && !is_bad_login(error) => {
                PasswordOutcome::SessionLost
            }
            Err(error) => PasswordOutcome::Failed(Status::error(error)),
        }
    }

    /// Whether `field` should be highlighted.
    pub fn is_invalid(&self, field: PasswordField) -> bool {
        let wrong = match self.invalid {
            Some(PasswordError::TooShort) => PasswordField::New,
            Some(PasswordError::Mismatch) => PasswordField::Confirm,
            None => return false,
        };
        wrong == field
    }

    /// The validation message, if the new password was refused.
    pub fn error_text(&self) -> Option<String> {
        self.invalid.map(|error| error.to_string())
    }
}

/// Whether the server refused a password as wrong (rather than the
/// session having ended).
fn is_bad_login(error: &ApiError) -> bool {
    matches!(error, ApiError::Server { status: 401, message } if message == BAD_LOGIN)
}

#[cfg(test)]
#[path = "tests/settings.rs"]
mod tests;
