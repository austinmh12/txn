//! Settings page: the startup tab, how
//! many lines the Details pies show (all saved on the server as the user's [`UserSettings`]), changing the
//! password, two-factor sign-in (the [`TwoFactorDialog`]), backing up and
//! restoring all data, deleting all data behind the user's password and
//! signing out.

use std::cell::Cell;
use std::fmt;

use chrono::{DateTime, FixedOffset, Local, NaiveDate};
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::api::{
    PasswordChange, RecoveryCodes, SignedInDevice, TwoFactorSetup, TwoFactorStatus,
};
use txn_core::auto_backup::{self, AutoBackup};
use txn_core::backup::suggested_file_name;
use txn_core::bulk::{format_amount_words, parse_amount_words};
use txn_core::details::{self, parse_pie_slices};
use txn_core::settings::{format_upcoming_days, parse_upcoming_days};
use txn_core::signin::{PasswordError, validate_new_password};
use txn_core::undo::UndoPoint;
use txn_core::{Backup, BackupCounts, Snapshot, StartPage, SummarySection, UserSettings, messages};

use crate::app::Page;
use crate::command::{Command, SettingChange};
use crate::pages::auto_backups::{AutoBackupsDialog, AutoBackupsKey, local_date};
use crate::pages::backup::{
    DeleteDialog, DeleteKey, PathKey, PathPrompt, RestoreDialog, RestoreKey,
};
use crate::pages::devices::{DevicesDialog, DevicesKey};
use crate::pages::two_factor::{DialogKey, TwoFactorDialog};
use crate::pages::undo::{UndoDialog, UndoKey};
use crate::reaction::Reaction;
use crate::text::{edit_text, is_plain};

/// An item of the Settings page, in display order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SettingsItem {
    /// The page shown on launch.
    #[default]
    StartPage,
    /// How many categories or accounts the Details pies show.
    PieSlices,
    /// The words that make a description match only the same amount.
    AmountWords,
    /// The Summary sections shown as just their heading.
    FoldedSections,
    /// How many days the Entry page's Upcoming Transactions looks ahead.
    UpcomingDays,
    /// Whether accounts made from new names start tracked.
    TrackNewAccounts,
    /// Changing the password.
    ChangePassword,
    /// Two-factor sign-in: status, set up, turn off, devices.
    TwoFactor,
    /// The signed-in devices (sessions) and "Sign out other devices".
    Devices,
    /// Writing all data to a backup file.
    BackUp,
    /// Replacing all data with a backup file.
    Restore,
    /// Undoing a recent bulk change.
    Undo,
    /// The server's daily automatic backups.
    AutoBackups,
    /// Deleting all data.
    DeleteAll,
    /// Ending the session and going back to the sign-in screen.
    SignOut,
}

impl SettingsItem {
    /// Every item, in display order.
    pub const ALL: [Self; 15] = [
        Self::StartPage,
        Self::PieSlices,
        Self::AmountWords,
        Self::FoldedSections,
        Self::UpcomingDays,
        Self::TrackNewAccounts,
        Self::ChangePassword,
        Self::TwoFactor,
        Self::Devices,
        Self::BackUp,
        Self::Restore,
        Self::Undo,
        Self::AutoBackups,
        Self::DeleteAll,
        Self::SignOut,
    ];

    /// The item `step` places below (positive) or above, stopping at the
    /// first and last.
    fn moved(self, step: isize) -> Self {
        let index = Self::ALL.iter().position(|&item| item == self).unwrap_or(0);
        let last = Self::ALL.len() - 1;
        Self::ALL[index.saturating_add_signed(step).min(last)]
    }
}

/// The start page after (`forward`) or before `start` in [`StartPage::ALL`],
/// wrapping around, as the page to show.
fn cycled_start_page(start: StartPage, forward: bool) -> Page {
    let all = StartPage::ALL;
    let index = all.iter().position(|p| *p == start).unwrap_or(0);
    let step = if forward { 1 } else { all.len() - 1 };
    Page::from(all[(index + step) % all.len()])
}

/// A box of the Change password dialog, in tab order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PasswordField {
    /// The password used now.
    #[default]
    Current,
    /// The new password.
    New,
    /// The new password again.
    Confirm,
}

impl PasswordField {
    /// The next box, wrapping around.
    const fn next(self) -> Self {
        match self {
            Self::Current => Self::New,
            Self::New => Self::Confirm,
            Self::Confirm => Self::Current,
        }
    }

    /// The previous box, wrapping around.
    const fn previous(self) -> Self {
        match self {
            Self::Current => Self::Confirm,
            Self::New => Self::Current,
            Self::Confirm => Self::New,
        }
    }
}

/// The open Change password dialog. `Debug` hides what was typed.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct PasswordDialog {
    /// Current password as typed.
    pub current: String,
    /// New password as typed.
    pub new: String,
    /// Confirmation as typed.
    pub confirm: String,
    /// The box with the cursor.
    pub focus: PasswordField,
}

impl fmt::Debug for PasswordDialog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasswordDialog")
            .field("current", &"***")
            .field("new", &"***")
            .field("confirm", &"***")
            .field("focus", &self.focus)
            .finish()
    }
}

impl PasswordDialog {
    /// The text of `field`.
    pub fn text(&self, field: PasswordField) -> &str {
        match field {
            PasswordField::Current => &self.current,
            PasswordField::New => &self.new,
            PasswordField::Confirm => &self.confirm,
        }
    }

    /// Handles a key: Tab/↓ and Shift+Tab/↑ move between the boxes, typing
    /// edits the focused one (Backspace, Ctrl+U clears), Enter checks the
    /// new password ([`validate_new_password`]) and asks the server to
    /// change it, Esc closes the dialog.
    fn handle_key(&mut self, key: &KeyEvent) -> Option<Reaction> {
        match key.code {
            KeyCode::Esc => return None,
            KeyCode::Enter => return Some(self.submit()),
            KeyCode::Tab | KeyCode::Down => self.focus = self.focus.next(),
            KeyCode::BackTab | KeyCode::Up => self.focus = self.focus.previous(),
            _ => {
                let text = match self.focus {
                    PasswordField::Current => &mut self.current,
                    PasswordField::New => &mut self.new,
                    PasswordField::Confirm => &mut self.confirm,
                };
                edit_text(text, key);
            }
        }
        Some(Reaction::Handled)
    }

    /// The change to send, or why it can't be sent (moving the cursor to
    /// the box to fix).
    fn submit(&mut self) -> Reaction {
        if self.current.is_empty() {
            self.focus = PasswordField::Current;
            return Reaction::Error(txn_core::messages::MISSING_CURRENT_PASSWORD.to_owned());
        }
        match validate_new_password(&self.new, &self.confirm) {
            Ok(()) => Reaction::Run(Command::ChangePassword(PasswordChange {
                current: self.current.clone(),
                new: self.new.clone(),
            })),
            Err(error) => {
                self.focus = match error {
                    PasswordError::TooShort => PasswordField::New,
                    PasswordError::Mismatch => PasswordField::Confirm,
                };
                Reaction::Error(error.to_string())
            }
        }
    }
}

/// State of the Settings page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsPage {
    /// The highlighted item.
    pub selected: SettingsItem,
    /// Open Delete all data dialog (asks for the password).
    pub delete: Option<DeleteDialog>,
    /// Open Change password dialog.
    pub password: Option<PasswordDialog>,
    /// Open Back up… file prompt (over the delete dialog when it was
    /// opened from there).
    pub backup: Option<PathPrompt>,
    /// Open Restore… prompt for the file to read.
    pub restore_path: Option<PathPrompt>,
    /// Open restore confirmation for the file that was read.
    pub restore: Option<RestoreDialog>,
    /// Open Undo… list of restore points.
    pub undo: Option<UndoDialog>,
    /// Open Automatic backups… list.
    pub auto_backups: Option<AutoBackupsDialog>,
    /// The automatic backup the open Back up… prompt saves (`None`: a new
    /// backup of the current data).
    pub download: Option<AutoBackup>,
    /// The two-factor status last loaded from the server (`None` until it
    /// arrives); the item's status line and the dialog read it.
    pub two_factor: Option<TwoFactorStatus>,
    /// Open Two-factor sign-in dialog.
    pub two_factor_dialog: Option<TwoFactorDialog>,
    /// Open Signed-in devices dialog.
    pub devices: Option<DevicesDialog>,
    /// Text of the "Pie charts show the top … " input as typed.
    pub pie_input: String,
    /// Text of the "Match the amount too …" input as typed.
    pub amount_words_input: String,
    /// Text of the "Upcoming Transactions shows the next … days" input as
    /// typed (blank: no limit).
    pub upcoming_input: String,
    /// The section (index into [`SummarySection::ALL`]) the folded sections
    /// item points at.
    pub fold_cursor: usize,
    /// First visible content row when the page is taller than its area.
    /// Drawing keeps the selected item in view, so it updates the offset
    /// through a `Cell`.
    pub scroll: Cell<u16>,
}

impl Default for SettingsPage {
    fn default() -> Self {
        Self {
            selected: SettingsItem::default(),
            delete: None,
            password: None,
            backup: None,
            restore_path: None,
            restore: None,
            undo: None,
            auto_backups: None,
            download: None,
            two_factor: None,
            two_factor_dialog: None,
            devices: None,
            pie_input: details::DEFAULT_PIE_SLICES.to_string(),
            amount_words_input: format_amount_words(&UserSettings::default().amount_words),
            upcoming_input: String::new(),
            fold_cursor: 0,
            scroll: Cell::new(0),
        }
    }
}

impl SettingsPage {
    /// Whether any dialog or prompt is open.
    pub const fn dialog_open(&self) -> bool {
        self.delete.is_some()
            || self.password.is_some()
            || self.backup.is_some()
            || self.restore_path.is_some()
            || self.restore.is_some()
            || self.undo.is_some()
            || self.auto_backups.is_some()
            || self.two_factor_dialog.is_some()
            || self.devices.is_some()
    }

    /// Handles a key given the saved `preferences`, the loaded `data` (for
    /// the restore and delete texts) and today's date (the suggested backup
    /// name): ↑/↓ select an item; on the startup tab ←/→ (or Space) pick the
    /// previous/next page; on the pie item digits, Backspace and Ctrl+U
    /// edit the count, Enter applies it (an invalid value is reported
    /// and the saved one kept) and Esc puts back the saved value; `p`, or
    /// Enter on "Change password", opens the password dialog; `b`, or Enter
    /// on "Back up…", asks for the file to write; `r`, or Enter on
    /// "Restore…", asks for the file to read, then for the password;
    /// on the folded sections item ←/→ pick a Summary section and Space or
    /// Enter folds or unfolds it (saved at once); on the upcoming days item
    /// digits edit the box, Enter applies (blank = no limit) and Esc puts
    /// back the saved value;
    /// on "Track new accounts" Space or Enter turns it on or off (saved at once);
    /// `t`, or Enter on "Two-factor sign-in", opens its dialog (and fetches
    /// the status);
    /// `v`, or Enter on "Signed-in devices", opens their dialog (and
    /// fetches the list);
    /// `u`, or Enter on "Undo…", fetches the restore points (the list opens
    /// when they arrive);
    /// `a`, or Enter on "Automatic backups…", opens their list (and fetches
    /// it);
    /// `d`/Delete, or Enter on "Delete all data", opens the delete dialog
    /// (password, Enter deletes, Ctrl+B backs up first, Esc cancels); `s`,
    /// or Enter on "Sign out", signs out.
    pub fn handle_key(
        &mut self,
        key: &KeyEvent,
        preferences: &UserSettings,
        data: &Snapshot,
        today: NaiveDate,
    ) -> Reaction {
        if let Some(reaction) = self.handle_dialog_key(key, data, today) {
            return reaction;
        }
        let start_page = preferences.start_page;
        if self.selected == SettingsItem::PieSlices
            && let Some(reaction) = self.handle_pie_key(key, preferences.pie_slices)
        {
            return reaction;
        }
        if self.selected == SettingsItem::AmountWords
            && let Some(reaction) = self.handle_amount_words_key(key, &preferences.amount_words)
        {
            return reaction;
        }
        if self.selected == SettingsItem::UpcomingDays
            && let Some(reaction) = self.handle_upcoming_key(key, preferences.upcoming_days)
        {
            return reaction;
        }
        if !is_plain(key) {
            return Reaction::Ignored;
        }
        match (key.code, self.selected) {
            (KeyCode::Char('d') | KeyCode::Delete, _)
            | (KeyCode::Enter, SettingsItem::DeleteAll) => {
                self.delete = Some(DeleteDialog::default());
                Reaction::Handled
            }
            (KeyCode::Char('b'), _) | (KeyCode::Enter, SettingsItem::BackUp) => {
                self.backup = Some(backup_prompt(today));
                Reaction::Handled
            }
            (KeyCode::Char('r'), _) | (KeyCode::Enter, SettingsItem::Restore) => {
                self.restore_path = Some(PathPrompt::new(""));
                Reaction::Handled
            }
            (KeyCode::Char('u'), _) | (KeyCode::Enter, SettingsItem::Undo) => {
                Reaction::Run(Command::LoadUndo)
            }
            (KeyCode::Char('a'), _) | (KeyCode::Enter, SettingsItem::AutoBackups) => {
                self.auto_backups = Some(AutoBackupsDialog::default());
                Reaction::Run(Command::LoadAutoBackups)
            }
            (KeyCode::Char('p'), _) | (KeyCode::Enter, SettingsItem::ChangePassword) => {
                self.password = Some(PasswordDialog::default());
                Reaction::Handled
            }
            (KeyCode::Char('t'), _) | (KeyCode::Enter, SettingsItem::TwoFactor) => {
                self.two_factor_dialog = Some(TwoFactorDialog::default());
                Reaction::Run(Command::LoadTwoFactor)
            }
            (KeyCode::Char('v'), _) | (KeyCode::Enter, SettingsItem::Devices) => {
                self.devices = Some(DevicesDialog::default());
                Reaction::Run(Command::LoadDevices)
            }
            (KeyCode::Char('s'), _) | (KeyCode::Enter, SettingsItem::SignOut) => {
                Reaction::Run(Command::SignOut)
            }
            (KeyCode::Up, _) => {
                self.selected = self.selected.moved(-1);
                Reaction::Handled
            }
            (KeyCode::Down, _) => {
                self.selected = self.selected.moved(1);
                Reaction::Handled
            }
            (KeyCode::Right | KeyCode::Char(' '), SettingsItem::StartPage) => {
                Reaction::SetStartPage(cycled_start_page(start_page, true))
            }
            (KeyCode::Left, SettingsItem::StartPage) => {
                Reaction::SetStartPage(cycled_start_page(start_page, false))
            }
            (KeyCode::Left, SettingsItem::FoldedSections) => {
                self.fold_cursor = self.fold_cursor.saturating_sub(1);
                Reaction::Handled
            }
            (KeyCode::Right, SettingsItem::FoldedSections) => {
                self.fold_cursor = (self.fold_cursor + 1).min(SummarySection::ALL.len() - 1);
                Reaction::Handled
            }
            (KeyCode::Char(' ') | KeyCode::Enter, SettingsItem::FoldedSections) => {
                let mut settings = preferences.clone();
                settings.toggle_folded(SummarySection::ALL[self.fold_cursor]);
                Reaction::Run(Command::SaveSettings {
                    settings,
                    change: SettingChange::Folding,
                })
            }
            (KeyCode::Char(' ') | KeyCode::Enter, SettingsItem::TrackNewAccounts) => {
                let on = !preferences.track_new_accounts;
                Reaction::Run(Command::SaveSettings {
                    settings: UserSettings {
                        track_new_accounts: on,
                        ..preferences.clone()
                    },
                    change: SettingChange::TrackNewAccounts(on),
                })
            }
            _ => Reaction::Ignored,
        }
    }

    /// Keys for the open dialog or prompt, the topmost first; `None` when
    /// none is open.
    fn handle_dialog_key(
        &mut self,
        key: &KeyEvent,
        data: &Snapshot,
        today: NaiveDate,
    ) -> Option<Reaction> {
        if let Some(dialog) = &mut self.two_factor_dialog {
            return Some(match dialog.handle_key(key, self.two_factor.as_ref()) {
                DialogKey::Handled => Reaction::Handled,
                DialogKey::Close => {
                    self.two_factor_dialog = None;
                    Reaction::Handled
                }
                DialogKey::Run(command) => Reaction::Run(command),
                DialogKey::Error(message) => Reaction::Error(message),
            });
        }
        if let Some(dialog) = &mut self.devices {
            return Some(match dialog.handle_key(key) {
                DevicesKey::Handled => Reaction::Handled,
                DevicesKey::Close => {
                    self.devices = None;
                    Reaction::Handled
                }
                DevicesKey::SignOutOthers => Reaction::Run(Command::SignOutOtherDevices),
                DevicesKey::Notice(text) => Reaction::Notice(text),
            });
        }
        if let Some(dialog) = &mut self.undo {
            return Some(match dialog.handle_key(key) {
                UndoKey::Handled => Reaction::Handled,
                UndoKey::Close => {
                    self.undo = None;
                    Reaction::Handled
                }
                UndoKey::Submit(point) => Reaction::Run(Command::Undo(point)),
            });
        }
        if let Some(prompt) = &mut self.backup {
            return Some(match prompt.handle_key(key) {
                PathKey::Handled => Reaction::Handled,
                PathKey::Cancel => {
                    self.backup = None;
                    self.download = None;
                    Reaction::Handled
                }
                PathKey::Error(message) => Reaction::Error(message),
                PathKey::Submit(path) => Reaction::Run(match self.download {
                    Some(backup) => Command::DownloadAutoBackup { backup, path },
                    None => Command::BackUp { path },
                }),
            });
        }
        if let Some(prompt) = &mut self.restore_path {
            return Some(match prompt.handle_key(key) {
                PathKey::Handled => Reaction::Handled,
                PathKey::Cancel => {
                    self.restore_path = None;
                    Reaction::Handled
                }
                PathKey::Error(message) => Reaction::Error(message),
                PathKey::Submit(path) => self.read_backup(&path, data),
            });
        }
        if let Some(dialog) = &mut self.restore {
            return Some(match dialog.handle_key(key) {
                RestoreKey::Handled => Reaction::Handled,
                RestoreKey::Cancel => {
                    self.restore = None;
                    Reaction::Handled
                }
                RestoreKey::Error(message) => Reaction::Error(message),
                RestoreKey::Submit => Reaction::Run(dialog.command()),
            });
        }
        if let Some(reaction) = self.handle_auto_backups_key(key) {
            return Some(reaction);
        }
        if let Some(dialog) = &mut self.password {
            return Some(dialog.handle_key(key).unwrap_or_else(|| {
                self.password = None;
                Reaction::Handled
            }));
        }
        if let Some(dialog) = &mut self.delete {
            return Some(match dialog.handle_key(key) {
                DeleteKey::Handled => Reaction::Handled,
                DeleteKey::Cancel => {
                    self.delete = None;
                    Reaction::Handled
                }
                DeleteKey::BackUpFirst => {
                    self.backup = Some(backup_prompt(today));
                    Reaction::Handled
                }
                DeleteKey::Error(message) => Reaction::Error(message),
                DeleteKey::Submit => Reaction::Run(dialog.command()),
            });
        }
        None
    }

    /// Keys for the Automatic backups… list; `None` when it isn't open.
    /// Download opens the Back up… prompt on top, named after the backup.
    fn handle_auto_backups_key(&mut self, key: &KeyEvent) -> Option<Reaction> {
        let dialog = self.auto_backups.as_mut()?;
        Some(match dialog.handle_key(key) {
            AutoBackupsKey::Handled => Reaction::Handled,
            AutoBackupsKey::Close => {
                self.auto_backups = None;
                Reaction::Handled
            }
            AutoBackupsKey::Download(backup) => {
                self.download = Some(backup);
                self.backup = Some(PathPrompt::new(auto_backup::file_name(&backup, local_date)));
                Reaction::Handled
            }
            AutoBackupsKey::Restore(backup) => Reaction::Run(Command::FetchAutoBackup(backup)),
        })
    }

    /// Reads and checks the backup file at `path`; on success the restore
    /// confirmation opens in place of the path prompt, otherwise the error
    /// is shown and the prompt stays (nothing is sent either way).
    fn read_backup(&mut self, path: &str, data: &Snapshot) -> Reaction {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => return Reaction::Error(format!("Could not read \"{path}\": {error}")),
        };
        let backup = match Backup::from_json(&text) {
            Ok(backup) => backup,
            Err(error) => return Reaction::Error(error.to_string()),
        };
        self.restore_path = None;
        self.open_restore(backup, data);
        Reaction::Handled
    }

    /// Opens the restore confirmation (with the Password box) for
    /// `backup` over the user's current `data`.
    fn open_restore(&mut self, backup: Backup, data: &Snapshot) {
        let created_on = backup.created_at.with_timezone(&Local).date_naive();
        let message = messages::confirm_restore(
            created_on,
            &backup.counts(),
            &BackupCounts::of_snapshot(data),
        );
        self.restore = Some(RestoreDialog {
            backup: Box::new(backup),
            created_on,
            message,
            password: crate::pages::backup::Password::default(),
        });
    }

    /// The pie item's keys (`None` leaves the key to the rest of the page, so
    /// letters stay free for `d`, `s` and `q`); Enter on the
    /// saved value changes nothing.
    fn handle_pie_key(&mut self, key: &KeyEvent, saved: u32) -> Option<Reaction> {
        match key.code {
            KeyCode::Enter => Some(match parse_pie_slices(&self.pie_input) {
                Ok(slices) => {
                    self.show_pie_slices(slices);
                    if slices == saved {
                        Reaction::Handled
                    } else {
                        Reaction::SetPieSlices(slices)
                    }
                }
                Err(error) => Reaction::Error(error.to_string()),
            }),
            KeyCode::Esc => {
                self.show_pie_slices(saved);
                Some(Reaction::Handled)
            }
            KeyCode::Char(c) if is_plain(key) && !c.is_ascii_digit() => None,
            _ => edit_text(&mut self.pie_input, key).then_some(Reaction::Handled),
        }
    }

    /// The amount words item's keys. Every printable character is typed
    /// (letters included, so the page's letter shortcuts are off here); ↑/↓
    /// leave the item. Enter parses the text (an invalid one is reported and
    /// kept), and Enter on the saved words changes nothing; Esc puts back the
    /// saved words.
    fn handle_amount_words_key(&mut self, key: &KeyEvent, saved: &[String]) -> Option<Reaction> {
        match key.code {
            KeyCode::Enter => Some(match parse_amount_words(&self.amount_words_input) {
                Ok(words) => {
                    self.show_amount_words(&words);
                    if words == saved {
                        Reaction::Handled
                    } else {
                        Reaction::SetAmountWords(words)
                    }
                }
                Err(error) => Reaction::Error(error.to_string()),
            }),
            KeyCode::Esc => {
                self.show_amount_words(saved);
                Some(Reaction::Handled)
            }
            _ => edit_text(&mut self.amount_words_input, key).then_some(Reaction::Handled),
        }
    }

    /// Shows the saved amount `words` in the amount words input.
    pub fn show_amount_words(&mut self, words: &[String]) {
        self.amount_words_input = format_amount_words(words);
    }

    /// Whether the amount words input differs from the `saved` words.
    pub fn is_amount_words_pending(&self, saved: &[String]) -> bool {
        parse_amount_words(&self.amount_words_input).as_deref() != Ok(saved)
    }

    /// The upcoming days item's keys, like the pie item's: digits edit the
    /// box, Enter applies (blank = no limit; an invalid value is reported
    /// and kept; the saved value changes nothing), Esc puts back the saved
    /// value. Letters are left to the page.
    fn handle_upcoming_key(&mut self, key: &KeyEvent, saved: Option<u32>) -> Option<Reaction> {
        match key.code {
            KeyCode::Enter => Some(match parse_upcoming_days(&self.upcoming_input) {
                Ok(days) => {
                    self.show_upcoming_days(days);
                    if days == saved {
                        Reaction::Handled
                    } else {
                        Reaction::SetUpcomingDays(days)
                    }
                }
                Err(error) => Reaction::Error(error.to_string()),
            }),
            KeyCode::Esc => {
                self.show_upcoming_days(saved);
                Some(Reaction::Handled)
            }
            KeyCode::Char(c) if is_plain(key) && !c.is_ascii_digit() => None,
            _ => edit_text(&mut self.upcoming_input, key).then_some(Reaction::Handled),
        }
    }

    /// Shows the saved upcoming `days` in their input (blank: no limit).
    pub fn show_upcoming_days(&mut self, days: Option<u32>) {
        self.upcoming_input = format_upcoming_days(days);
    }

    /// Whether the upcoming days input differs from the `saved` days.
    pub fn is_upcoming_pending(&self, saved: Option<u32>) -> bool {
        parse_upcoming_days(&self.upcoming_input) != Ok(saved)
    }

    /// Shows the saved pie size `slices` in the pie input.
    pub fn show_pie_slices(&mut self, slices: u32) {
        self.pie_input = slices.to_string();
    }

    /// Whether the pie input differs from the saved `slices`.
    pub fn is_pie_pending(&self, slices: u32) -> bool {
        parse_pie_slices(&self.pie_input) != Ok(slices)
    }

    /// Closes the dialog after the data was deleted.
    pub fn reset_done(&mut self) {
        self.delete = None;
    }

    /// Closes the dialog after the password was changed.
    pub fn password_changed(&mut self) {
        self.password = None;
    }

    /// Closes the Back up… prompt after the file was written.
    pub fn backup_done(&mut self) {
        self.backup = None;
        self.download = None;
    }

    /// Shows the automatic `backups` in the open dialog (ignored when it
    /// was closed meanwhile).
    pub fn auto_backups_loaded(&mut self, backups: Vec<AutoBackup>) {
        if let Some(dialog) = &mut self.auto_backups {
            dialog.loaded(backups);
        }
    }

    /// An automatic backup arrived to restore: the list closes and the
    /// Restore confirmation opens with it, as for a file.
    pub fn auto_backup_fetched(&mut self, backup: Backup, data: &Snapshot) {
        self.auto_backups = None;
        self.open_restore(backup, data);
    }

    /// Shows the signed-in `devices` in the open dialog (ignored when it
    /// was closed meanwhile).
    pub fn devices_loaded(&mut self, devices: Vec<SignedInDevice>) {
        if let Some(dialog) = &mut self.devices {
            dialog.loaded(devices);
        }
    }

    /// Opens the Undo… list of `points` (newest first), at `now`.
    pub fn open_undo(&mut self, points: Vec<UndoPoint>, now: DateTime<FixedOffset>) {
        self.undo = Some(UndoDialog::new(points, now));
    }

    /// Closes the Undo… list after a point was undone.
    pub fn undo_done(&mut self) {
        self.undo = None;
    }

    /// Keeps the loaded two-factor `status` (the dialog's selection stays in
    /// range).
    pub fn two_factor_loaded(&mut self, status: TwoFactorStatus) {
        let devices = status.devices.len();
        self.two_factor = Some(status);
        if let Some(dialog) = &mut self.two_factor_dialog {
            dialog.selected = dialog.selected.min(devices.saturating_sub(1));
        }
    }

    /// A new pending key arrived: the dialog shows its QR code and key.
    pub fn two_factor_setup_started(&mut self, setup: &TwoFactorSetup) {
        if let Some(dialog) = &mut self.two_factor_dialog {
            dialog.show_setup(setup);
        }
    }

    /// Two-factor sign-in is on: the dialog shows the recovery `codes` once.
    pub fn two_factor_enabled(&mut self, codes: RecoveryCodes) {
        let status = self.two_factor.get_or_insert_with(TwoFactorStatus::default);
        status.enabled = true;
        status.recovery_codes_left = u32::try_from(codes.recovery_codes.len()).unwrap_or(u32::MAX);
        if let Some(dialog) = &mut self.two_factor_dialog {
            dialog.show_codes(codes.recovery_codes);
        }
    }

    /// New recovery codes replaced the old ones: the dialog shows them once.
    pub fn recovery_codes_replaced(&mut self, codes: RecoveryCodes) {
        self.two_factor_enabled(codes);
    }

    /// Two-factor sign-in is off: no codes, no remembered devices.
    pub fn two_factor_disabled(&mut self) {
        self.two_factor = Some(TwoFactorStatus::default());
        if let Some(dialog) = &mut self.two_factor_dialog {
            dialog.show_list(0);
        }
    }

    /// A remembered device was forgotten: the list drops it.
    pub fn device_forgotten(&mut self, id: txn_core::DeviceId) {
        let devices = self.two_factor.as_mut().map_or(0, |status| {
            status.devices.retain(|device| device.id != id);
            status.devices.len()
        });
        if let Some(dialog) = &mut self.two_factor_dialog {
            dialog.show_list_keeping_step(devices);
        }
    }

    /// Every remembered device was forgotten.
    pub fn all_devices_forgotten(&mut self) {
        if let Some(status) = &mut self.two_factor {
            status.devices.clear();
        }
        if let Some(dialog) = &mut self.two_factor_dialog {
            dialog.show_list_keeping_step(0);
        }
    }

    /// The recovery codes were written to their file.
    pub fn recovery_codes_saved(&mut self) {
        if let Some(dialog) = &mut self.two_factor_dialog {
            dialog.codes_saved();
        }
    }

    /// Closes the restore confirmation after the backup was restored.
    pub fn restore_done(&mut self) {
        self.restore = None;
    }
}

/// The Back up… prompt, suggesting today's file name (a relative path goes
/// in the current folder).
fn backup_prompt(today: NaiveDate) -> PathPrompt {
    PathPrompt::new(suggested_file_name(today))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::backup::{NO_PASSWORD, NO_PATH, Password};
    use crate::test_support::{ch, ctrl, data, key, today};

    /// Sends `key` to `page` with the default settings (Summary as the
    /// startup tab, default pie size).
    fn press(page: &mut SettingsPage, key: &KeyEvent) -> Reaction {
        page.handle_key(key, &UserSettings::default(), &data(), today())
    }

    /// Settings with `start_page` as the startup tab.
    fn starting_on(start_page: Page) -> UserSettings {
        UserSettings {
            start_page: start_page.into(),
            ..UserSettings::default()
        }
    }

    /// Page with the dialog open and `text` typed.
    fn typed(text: &str) -> SettingsPage {
        let mut page = SettingsPage::default();
        press(&mut page, &ch('d'));
        for c in text.chars() {
            press(&mut page, &ch(c));
        }
        page
    }

    /// Page with "Pie charts show the top …" selected.
    fn on_pie() -> SettingsPage {
        let mut page = SettingsPage::default();
        press(&mut page, &key(KeyCode::Down));
        page
    }

    /// Page with the pie item selected, its input cleared and `text` typed.
    fn pie_typed(text: &str) -> SettingsPage {
        let mut page = on_pie();
        press(&mut page, &ctrl('u'));
        for c in text.chars() {
            press(&mut page, &ch(c));
        }
        page
    }

    /// Page with "Match the amount too …" selected.
    fn on_amount_words() -> SettingsPage {
        let mut page = on_pie();
        press(&mut page, &key(KeyCode::Down));
        page
    }

    /// Page with the folded sections item selected.
    fn on_folded_sections() -> SettingsPage {
        let mut page = on_amount_words();
        press(&mut page, &key(KeyCode::Down));
        page
    }

    /// Page with "Upcoming Transactions shows the next … days" selected.
    fn on_upcoming_days() -> SettingsPage {
        let mut page = on_folded_sections();
        press(&mut page, &key(KeyCode::Down));
        page
    }

    /// Page with "Track new accounts" selected.
    fn on_track_new_accounts() -> SettingsPage {
        let mut page = on_upcoming_days();
        press(&mut page, &key(KeyCode::Down));
        page
    }

    /// Page with "Change password" selected.
    fn on_change_password() -> SettingsPage {
        let mut page = on_track_new_accounts();
        press(&mut page, &key(KeyCode::Down));
        page
    }

    /// Page with "Two-factor sign-in" selected.
    fn on_two_factor() -> SettingsPage {
        let mut page = on_change_password();
        press(&mut page, &key(KeyCode::Down));
        page
    }

    /// Page with "Signed-in devices" selected.
    fn on_devices() -> SettingsPage {
        let mut page = on_two_factor();
        press(&mut page, &key(KeyCode::Down));
        page
    }

    /// Page with "Back up…" selected.
    fn on_back_up() -> SettingsPage {
        let mut page = on_devices();
        press(&mut page, &key(KeyCode::Down));
        page
    }

    /// Page with "Restore…" selected.
    fn on_restore() -> SettingsPage {
        let mut page = on_back_up();
        press(&mut page, &key(KeyCode::Down));
        page
    }

    /// Page with "Undo…" selected.
    fn on_undo() -> SettingsPage {
        let mut page = on_restore();
        press(&mut page, &key(KeyCode::Down));
        page
    }

    /// Page with "Automatic backups…" selected.
    fn on_auto_backups() -> SettingsPage {
        let mut page = on_undo();
        press(&mut page, &key(KeyCode::Down));
        page
    }

    /// Page with "Delete all data" selected.
    fn on_delete_all() -> SettingsPage {
        let mut page = on_auto_backups();
        press(&mut page, &key(KeyCode::Down));
        page
    }

    /// Page with "Sign out" selected.
    fn on_sign_out() -> SettingsPage {
        let mut page = on_delete_all();
        press(&mut page, &key(KeyCode::Down));
        page
    }

    mod startup_tab {
        use super::*;

        #[test]
        fn is_selected_first() {
            assert_eq!(SettingsPage::default().selected, SettingsItem::StartPage);
        }

        #[test]
        fn right_picks_the_next_page() {
            assert_eq!(
                SettingsPage::default().handle_key(
                    &key(KeyCode::Right),
                    &starting_on(Page::Entry),
                    &data(),
                    today()
                ),
                Reaction::SetStartPage(Page::Lookahead)
            );
        }

        #[test]
        fn left_picks_the_previous_page() {
            assert_eq!(
                SettingsPage::default().handle_key(
                    &key(KeyCode::Left),
                    &starting_on(Page::Entry),
                    &data(),
                    today()
                ),
                Reaction::SetStartPage(Page::Summary)
            );
        }

        #[test]
        fn space_picks_the_next_page() {
            assert_eq!(
                SettingsPage::default().handle_key(
                    &ch(' '),
                    &starting_on(Page::Settings),
                    &data(),
                    today()
                ),
                Reaction::SetStartPage(Page::Summary)
            );
        }

        #[test]
        fn enter_does_not_open_the_dialog() {
            let mut page = SettingsPage::default();
            press(&mut page, &key(KeyCode::Enter));
            assert_eq!(page.delete, None);
        }

        #[test]
        fn arrows_do_nothing_on_delete_all() {
            assert_eq!(
                press(&mut on_delete_all(), &key(KeyCode::Right)),
                Reaction::Ignored
            );
        }

        #[test]
        fn arrows_in_the_dialog_do_not_change_it() {
            assert!(!matches!(
                press(&mut typed(""), &key(KeyCode::Right)),
                Reaction::SetStartPage(_)
            ));
        }
    }

    mod selection {
        use super::*;

        #[test]
        fn down_selects_delete_all() {
            assert_eq!(on_delete_all().selected, SettingsItem::DeleteAll);
        }

        #[test]
        fn down_from_delete_all_selects_sign_out() {
            assert_eq!(on_sign_out().selected, SettingsItem::SignOut);
        }

        #[test]
        fn down_stays_on_the_last_item() {
            let mut page = on_sign_out();
            press(&mut page, &key(KeyCode::Down));
            assert_eq!(page.selected, SettingsItem::SignOut);
        }

        #[test]
        fn up_from_sign_out_selects_delete_all() {
            let mut page = on_sign_out();
            press(&mut page, &key(KeyCode::Up));
            assert_eq!(page.selected, SettingsItem::DeleteAll);
        }

        #[test]
        fn up_from_delete_all_selects_automatic_backups() {
            let mut page = on_delete_all();
            press(&mut page, &key(KeyCode::Up));
            assert_eq!(page.selected, SettingsItem::AutoBackups);
        }

        #[test]
        fn up_from_automatic_backups_selects_undo() {
            let mut page = on_auto_backups();
            press(&mut page, &key(KeyCode::Up));
            assert_eq!(page.selected, SettingsItem::Undo);
        }

        #[test]
        fn enter_on_automatic_backups_opens_and_fetches_them() {
            let mut page = on_auto_backups();
            assert_eq!(
                (press(&mut page, &key(KeyCode::Enter)), page.dialog_open()),
                (Reaction::Run(Command::LoadAutoBackups), true)
            );
        }

        #[test]
        fn up_from_undo_selects_restore() {
            let mut page = on_undo();
            press(&mut page, &key(KeyCode::Up));
            assert_eq!(page.selected, SettingsItem::Restore);
        }

        #[test]
        fn u_asks_for_the_restore_points() {
            let mut page = SettingsPage::default();
            assert_eq!(press(&mut page, &ch('u')), Reaction::Run(Command::LoadUndo));
        }

        #[test]
        fn enter_on_undo_asks_for_the_restore_points() {
            let mut page = on_undo();
            assert_eq!(
                press(&mut page, &key(KeyCode::Enter)),
                Reaction::Run(Command::LoadUndo)
            );
        }

        #[test]
        fn open_undo_dialog_counts_as_a_dialog() {
            let mut page = SettingsPage::default();
            page.open_undo(vec![], chrono::Local::now().fixed_offset());
            assert!(page.dialog_open());
        }

        #[test]
        fn esc_closes_the_undo_dialog() {
            let mut page = SettingsPage::default();
            page.open_undo(vec![], chrono::Local::now().fixed_offset());
            press(&mut page, &key(KeyCode::Esc));
            assert_eq!(page.undo, None);
        }

        #[test]
        fn up_from_restore_selects_back_up() {
            let mut page = on_restore();
            press(&mut page, &key(KeyCode::Up));
            assert_eq!(page.selected, SettingsItem::BackUp);
        }

        #[test]
        fn up_from_back_up_selects_devices() {
            let mut page = on_back_up();
            press(&mut page, &key(KeyCode::Up));
            assert_eq!(page.selected, SettingsItem::Devices);
        }

        #[test]
        fn up_from_devices_selects_two_factor() {
            let mut page = on_devices();
            press(&mut page, &key(KeyCode::Up));
            assert_eq!(page.selected, SettingsItem::TwoFactor);
        }

        #[test]
        fn up_selects_the_startup_tab() {
            let mut page = on_pie();
            press(&mut page, &key(KeyCode::Up));
            assert_eq!(page.selected, SettingsItem::StartPage);
        }

        #[test]
        fn up_stays_on_the_first_item() {
            let mut page = SettingsPage::default();
            press(&mut page, &key(KeyCode::Up));
            assert_eq!(page.selected, SettingsItem::StartPage);
        }

        #[test]
        fn moving_is_handled() {
            assert_eq!(
                press(&mut SettingsPage::default(), &key(KeyCode::Down)),
                Reaction::Handled
            );
        }

        #[test]
        fn d_opens_the_dialog_from_the_startup_tab() {
            let mut page = SettingsPage::default();
            press(&mut page, &ch('d'));
            assert_eq!(page.delete, Some(DeleteDialog::default()));
        }
    }

    mod pie_slices {
        use txn_core::details::PieSlicesError;

        use super::*;

        fn enter(page: &mut SettingsPage) -> Reaction {
            press(page, &key(KeyCode::Enter))
        }

        #[test]
        fn input_starts_at_the_default() {
            assert_eq!(SettingsPage::default().pie_input, "5");
        }

        #[test]
        fn down_from_the_startup_tab_selects_the_pie_item() {
            assert_eq!(on_pie().selected, SettingsItem::PieSlices);
        }

        #[test]
        fn down_from_the_pie_item_selects_the_amount_words() {
            assert_eq!(on_amount_words().selected, SettingsItem::AmountWords);
        }

        #[test]
        fn down_from_the_amount_words_selects_the_folded_sections() {
            assert_eq!(on_folded_sections().selected, SettingsItem::FoldedSections);
        }

        #[test]
        fn down_from_the_folded_sections_selects_the_upcoming_days() {
            assert_eq!(on_upcoming_days().selected, SettingsItem::UpcomingDays);
        }

        #[test]
        fn down_from_the_upcoming_days_selects_track_new_accounts() {
            assert_eq!(
                on_track_new_accounts().selected,
                SettingsItem::TrackNewAccounts
            );
        }

        #[test]
        fn down_from_track_new_accounts_selects_change_password() {
            assert_eq!(on_change_password().selected, SettingsItem::ChangePassword);
        }

        #[test]
        fn letters_on_the_upcoming_days_stay_page_shortcuts() {
            let mut page = on_upcoming_days();
            assert_eq!(press(&mut page, &ch('s')), Reaction::Run(Command::SignOut));
        }

        #[test]
        fn digits_are_typed() {
            assert_eq!(pie_typed("7").pie_input, "7");
        }

        #[test]
        fn backspace_deletes() {
            let mut page = pie_typed("12");
            press(&mut page, &key(KeyCode::Backspace));
            assert_eq!(page.pie_input, "1");
        }

        #[test]
        fn letters_are_left_for_shortcuts() {
            assert_eq!(press(&mut on_pie(), &ch('q')), Reaction::Ignored);
        }

        #[test]
        fn s_still_signs_out() {
            assert_eq!(
                press(&mut on_pie(), &ch('s')),
                Reaction::Run(Command::SignOut)
            );
        }

        #[test]
        fn enter_applies_a_changed_value() {
            assert_eq!(enter(&mut pie_typed("3")), Reaction::SetPieSlices(3));
        }

        #[test]
        fn applied_value_is_tidied() {
            let mut page = pie_typed("03");
            enter(&mut page);
            assert_eq!(page.pie_input, "3");
        }

        #[test]
        fn enter_on_the_saved_value_changes_nothing() {
            assert_eq!(enter(&mut pie_typed("5")), Reaction::Handled);
        }

        #[test]
        fn zero_is_refused() {
            assert_eq!(
                enter(&mut pie_typed("0")),
                Reaction::Error(PieSlicesError.to_string())
            );
        }

        #[test]
        fn nine_is_refused() {
            assert_eq!(
                enter(&mut pie_typed("9")),
                Reaction::Error(PieSlicesError.to_string())
            );
        }

        #[test]
        fn blank_is_refused() {
            assert_eq!(
                enter(&mut pie_typed("")),
                Reaction::Error(PieSlicesError.to_string())
            );
        }

        #[test]
        fn refused_value_stays_in_the_input() {
            let mut page = pie_typed("99");
            enter(&mut page);
            assert_eq!(page.pie_input, "99");
        }

        #[test]
        fn esc_puts_back_the_saved_value() {
            let mut page = pie_typed("99");
            page.handle_key(
                &key(KeyCode::Esc),
                &UserSettings {
                    pie_slices: 4,
                    ..UserSettings::default()
                },
                &data(),
                today(),
            );
            assert_eq!(page.pie_input, "4");
        }

        #[test]
        fn typed_value_is_pending() {
            assert!(pie_typed("3").is_pie_pending(5));
        }

        #[test]
        fn saved_value_is_not_pending() {
            assert!(!pie_typed("5").is_pie_pending(5));
        }
    }

    mod amount_words {
        use super::*;

        fn words(text: &str) -> Vec<String> {
            text.split(", ").map(str::to_owned).collect()
        }

        /// Page on the item with its input cleared and `text` typed.
        fn typed_words(text: &str) -> SettingsPage {
            let mut page = on_amount_words();
            press(&mut page, &ctrl('u'));
            for c in text.chars() {
                press(&mut page, &ch(c));
            }
            page
        }

        fn enter(page: &mut SettingsPage) -> Reaction {
            press(page, &key(KeyCode::Enter))
        }

        #[test]
        fn input_starts_at_the_default() {
            assert_eq!(SettingsPage::default().amount_words_input, "PayPal");
        }

        #[test]
        fn letters_and_commas_are_typed_not_shortcuts() {
            let mut page = on_amount_words();
            let reactions = [press(&mut page, &ch('s')), press(&mut page, &ch(','))];
            assert_eq!(
                (reactions, page.amount_words_input.as_str()),
                ([Reaction::Handled, Reaction::Handled], "PayPals,")
            );
        }

        #[test]
        fn q_is_typed_not_quit() {
            assert_eq!(press(&mut on_amount_words(), &ch('q')), Reaction::Handled);
        }

        #[test]
        fn arrows_still_move_the_selection() {
            let mut page = on_amount_words();
            press(&mut page, &key(KeyCode::Up));
            assert_eq!(page.selected, SettingsItem::PieSlices);
        }

        #[test]
        fn backspace_deletes() {
            let mut page = on_amount_words();
            press(&mut page, &key(KeyCode::Backspace));
            assert_eq!(page.amount_words_input, "PayPa");
        }

        #[test]
        fn enter_applies_changed_words() {
            assert_eq!(
                enter(&mut typed_words("PayPal, Venmo")),
                Reaction::SetAmountWords(words("PayPal, Venmo"))
            );
        }

        #[test]
        fn applied_text_is_tidied() {
            let mut page = typed_words("  venmo ,Square,,");
            enter(&mut page);
            assert_eq!(page.amount_words_input, "venmo, Square");
        }

        #[test]
        fn enter_on_the_saved_words_changes_nothing() {
            assert_eq!(enter(&mut typed_words("PayPal")), Reaction::Handled);
        }

        #[test]
        fn blank_applies_an_empty_list() {
            assert_eq!(
                enter(&mut typed_words("")),
                Reaction::SetAmountWords(vec![])
            );
        }

        #[test]
        fn too_long_a_word_is_refused_and_kept() {
            let long = "x".repeat(41);
            let mut page = typed_words(&long);
            let reaction = enter(&mut page);
            assert_eq!(
                (
                    matches!(reaction, Reaction::Error(_)),
                    page.amount_words_input
                ),
                (true, long)
            );
        }

        #[test]
        fn refusal_uses_the_core_message() {
            let long = "x".repeat(41);
            let error = parse_amount_words(&long).unwrap_err();
            assert_eq!(
                enter(&mut typed_words(&long)),
                Reaction::Error(error.to_string())
            );
        }

        #[test]
        fn esc_puts_back_the_saved_words() {
            let mut page = typed_words("Venmo");
            page.handle_key(
                &key(KeyCode::Esc),
                &UserSettings {
                    amount_words: words("Square"),
                    ..UserSettings::default()
                },
                &data(),
                today(),
            );
            assert_eq!(page.amount_words_input, "Square");
        }

        #[test]
        fn typed_words_are_pending() {
            assert!(typed_words("Venmo").is_amount_words_pending(&words("PayPal")));
        }

        #[test]
        fn saved_words_are_not_pending() {
            assert!(!typed_words("paypal").is_amount_words_pending(&words("paypal")));
        }
    }

    mod change_password {
        use super::*;

        /// Page with the dialog open and each box filled in.
        fn filled(current: &str, new: &str, confirm: &str) -> SettingsPage {
            let mut page = SettingsPage::default();
            press(&mut page, &ch('p'));
            for (text, last) in [(current, false), (new, false), (confirm, true)] {
                for c in text.chars() {
                    press(&mut page, &ch(c));
                }
                if !last {
                    press(&mut page, &key(KeyCode::Tab));
                }
            }
            page
        }

        fn dialog(page: &SettingsPage) -> &PasswordDialog {
            page.password.as_ref().unwrap()
        }

        #[test]
        fn p_opens_the_dialog() {
            let mut page = SettingsPage::default();
            press(&mut page, &ch('p'));
            assert_eq!(page.password, Some(PasswordDialog::default()));
        }

        #[test]
        fn enter_on_the_item_opens_the_dialog() {
            let mut page = on_change_password();
            press(&mut page, &key(KeyCode::Enter));
            assert!(page.password.is_some());
        }

        #[test]
        fn dialog_starts_on_the_current_password() {
            let mut page = SettingsPage::default();
            press(&mut page, &ch('p'));
            assert_eq!(dialog(&page).focus, PasswordField::Current);
        }

        #[test]
        fn typing_fills_each_box() {
            let page = filled("old pass", "new pass", "new pass2");
            let dialog = dialog(&page);
            assert_eq!(
                (
                    dialog.current.as_str(),
                    dialog.new.as_str(),
                    dialog.confirm.as_str()
                ),
                ("old pass", "new pass", "new pass2")
            );
        }

        #[test]
        fn letters_are_typed_not_shortcuts() {
            let mut page = filled("", "", "");
            assert_eq!(
                (press(&mut page, &ch('s')), press(&mut page, &ch('q'))),
                (Reaction::Handled, Reaction::Handled)
            );
        }

        #[test]
        fn shift_tab_moves_back_and_wraps() {
            let mut page = SettingsPage::default();
            press(&mut page, &ch('p'));
            press(&mut page, &key(KeyCode::BackTab));
            assert_eq!(dialog(&page).focus, PasswordField::Confirm);
        }

        #[test]
        fn up_moves_back() {
            let mut page = filled("", "", "");
            press(&mut page, &key(KeyCode::Up));
            assert_eq!(dialog(&page).focus, PasswordField::New);
        }

        #[test]
        fn esc_closes_the_dialog() {
            let mut page = filled("a", "b", "c");
            press(&mut page, &key(KeyCode::Esc));
            assert_eq!(page.password, None);
        }

        #[test]
        fn enter_changes_the_password() {
            let mut page = filled("old pass", "new password", "new password");
            assert_eq!(
                press(&mut page, &key(KeyCode::Enter)),
                Reaction::Run(Command::ChangePassword(PasswordChange {
                    current: "old pass".into(),
                    new: "new password".into(),
                }))
            );
        }

        #[test]
        fn dialog_stays_open_while_saving() {
            let mut page = filled("old pass", "new password", "new password");
            press(&mut page, &key(KeyCode::Enter));
            assert!(page.password.is_some());
        }

        #[test]
        fn blank_current_password_is_refused() {
            let mut page = filled("", "new password", "new password");
            assert_eq!(
                press(&mut page, &key(KeyCode::Enter)),
                Reaction::Error(txn_core::messages::MISSING_CURRENT_PASSWORD.to_owned())
            );
        }

        #[test]
        fn blank_current_password_is_focused() {
            let mut page = filled("", "new password", "new password");
            press(&mut page, &key(KeyCode::Enter));
            assert_eq!(dialog(&page).focus, PasswordField::Current);
        }

        #[test]
        fn short_password_is_refused() {
            let mut page = filled("old pass", "short", "short");
            assert_eq!(
                press(&mut page, &key(KeyCode::Enter)),
                Reaction::Error(PasswordError::TooShort.to_string())
            );
        }

        #[test]
        fn short_password_focuses_the_new_box() {
            let mut page = filled("old pass", "short", "short");
            press(&mut page, &key(KeyCode::Enter));
            assert_eq!(dialog(&page).focus, PasswordField::New);
        }

        #[test]
        fn mismatch_is_refused() {
            let mut page = filled("old pass", "new password", "new passwort");
            assert_eq!(
                press(&mut page, &key(KeyCode::Enter)),
                Reaction::Error(PasswordError::Mismatch.to_string())
            );
        }

        #[test]
        fn mismatch_focuses_the_confirmation() {
            let mut page = filled("old pass", "new password", "new passwort");
            press(&mut page, &key(KeyCode::Down));
            press(&mut page, &key(KeyCode::Enter));
            assert_eq!(dialog(&page).focus, PasswordField::Confirm);
        }

        #[test]
        fn password_changed_closes_the_dialog() {
            let mut page = filled("old pass", "new password", "new password");
            page.password_changed();
            assert_eq!(page.password, None);
        }

        #[test]
        fn debug_hides_what_was_typed() {
            let page = filled("hunter22", "swordfish", "swordfish");
            let text = format!("{page:?}");
            assert!(
                !text.contains("hunter22") && !text.contains("swordfish"),
                "{text}"
            );
        }
    }

    mod sign_out {
        use super::*;

        #[test]
        fn s_signs_out() {
            assert_eq!(
                press(&mut SettingsPage::default(), &ch('s')),
                Reaction::Run(Command::SignOut)
            );
        }

        #[test]
        fn s_signs_out_from_the_pie_item() {
            assert_eq!(
                press(&mut on_pie(), &ch('s')),
                Reaction::Run(Command::SignOut)
            );
        }

        #[test]
        fn enter_on_sign_out_signs_out() {
            assert_eq!(
                press(&mut on_sign_out(), &key(KeyCode::Enter)),
                Reaction::Run(Command::SignOut)
            );
        }

        #[test]
        fn enter_on_sign_out_does_not_open_the_delete_dialog() {
            let mut page = on_sign_out();
            press(&mut page, &key(KeyCode::Enter));
            assert_eq!(page.delete, None);
        }

        #[test]
        fn s_in_the_delete_dialog_is_typed() {
            let mut page = typed("");
            press(&mut page, &ch('s'));
            assert_eq!(page.delete.map(|d| d.password), Some(Password::new("s")));
        }

        #[test]
        fn ctrl_s_does_not_sign_out() {
            assert_eq!(
                press(&mut SettingsPage::default(), &ctrl('s')),
                Reaction::Ignored
            );
        }
    }

    #[test]
    fn d_opens_the_dialog() {
        assert_eq!(typed("").delete, Some(DeleteDialog::default()));
    }

    #[test]
    fn enter_on_delete_all_opens_the_dialog() {
        let mut page = on_delete_all();
        press(&mut page, &key(KeyCode::Enter));
        assert_eq!(page.delete, Some(DeleteDialog::default()));
    }

    #[test]
    fn delete_key_opens_the_dialog() {
        let mut page = SettingsPage::default();
        press(&mut page, &key(KeyCode::Delete));
        assert!(page.delete.is_some());
    }

    #[test]
    fn opening_the_dialog_runs_nothing() {
        let mut page = SettingsPage::default();
        assert_eq!(press(&mut page, &ch('d')), Reaction::Handled);
    }

    #[test]
    fn q_outside_the_dialog_is_ignored() {
        assert_eq!(
            press(&mut SettingsPage::default(), &ch('q')),
            Reaction::Ignored
        );
    }

    #[test]
    fn typing_fills_the_password() {
        assert_eq!(
            typed("pw").delete.map(|d| d.password),
            Some(Password::new("pw"))
        );
    }

    #[test]
    fn letters_in_the_dialog_are_typed_not_shortcuts() {
        let mut page = typed("");
        assert_eq!(press(&mut page, &ch('q')), Reaction::Handled);
    }

    #[test]
    fn password_and_enter_resets_all_data() {
        let mut page = typed("pw");
        assert_eq!(
            press(&mut page, &key(KeyCode::Enter)),
            Reaction::Run(Command::ResetAll {
                password: Password::new("pw")
            })
        );
    }

    #[test]
    fn enter_without_a_password_is_refused() {
        let mut page = typed("");
        assert_eq!(
            press(&mut page, &key(KeyCode::Enter)),
            Reaction::Error(NO_PASSWORD.into())
        );
    }

    #[test]
    fn refused_enter_keeps_the_dialog_open() {
        let mut page = typed("");
        press(&mut page, &key(KeyCode::Enter));
        assert!(page.delete.is_some());
    }

    #[test]
    fn esc_closes_the_dialog() {
        let mut page = typed("pw");
        press(&mut page, &key(KeyCode::Esc));
        assert_eq!(page.delete, None);
    }

    #[test]
    fn ctrl_d_does_not_open_the_dialog() {
        let mut page = SettingsPage::default();
        press(&mut page, &ctrl('d'));
        assert_eq!(page.delete, None);
    }

    #[test]
    fn reset_done_closes_the_dialog() {
        let mut page = typed("pw");
        page.reset_done();
        assert_eq!(page.delete, None);
    }

    #[test]
    fn ctrl_b_in_the_dialog_opens_the_backup_prompt_with_todays_name() {
        let mut page = typed("pw");
        press(&mut page, &ctrl('b'));
        assert_eq!(
            page.backup,
            Some(PathPrompt::new(suggested_file_name(today())))
        );
    }

    #[test]
    fn backing_up_first_keeps_the_dialog_and_password() {
        let mut page = typed("pw");
        press(&mut page, &ctrl('b'));
        assert_eq!(page.delete.map(|d| d.password), Some(Password::new("pw")));
    }

    #[test]
    fn keys_go_to_the_backup_prompt_over_the_dialog() {
        let mut page = typed("pw");
        press(&mut page, &ctrl('b'));
        press(&mut page, &key(KeyCode::Esc));
        assert_eq!((page.backup.is_none(), page.delete.is_some()), (true, true));
    }

    mod backing_up {
        use super::*;

        #[test]
        fn b_opens_the_prompt_with_the_suggested_name() {
            let mut page = SettingsPage::default();
            press(&mut page, &ch('b'));
            assert_eq!(
                page.backup,
                Some(PathPrompt::new(suggested_file_name(today())))
            );
        }

        #[test]
        fn enter_on_the_item_opens_the_prompt() {
            let mut page = on_back_up();
            press(&mut page, &key(KeyCode::Enter));
            assert!(page.backup.is_some());
        }

        #[test]
        fn enter_sends_the_typed_path() {
            let mut page = SettingsPage::default();
            press(&mut page, &ch('b'));
            assert_eq!(
                press(&mut page, &key(KeyCode::Enter)),
                Reaction::Run(Command::BackUp {
                    path: suggested_file_name(today())
                })
            );
        }

        #[test]
        fn ctrl_s_sends_the_path_too() {
            let mut page = SettingsPage::default();
            press(&mut page, &ch('b'));
            assert!(matches!(
                press(&mut page, &ctrl('s')),
                Reaction::Run(Command::BackUp { .. })
            ));
        }

        #[test]
        fn a_cleared_path_is_refused() {
            let mut page = SettingsPage::default();
            press(&mut page, &ch('b'));
            press(&mut page, &ctrl('u'));
            assert_eq!(
                press(&mut page, &key(KeyCode::Enter)),
                Reaction::Error(NO_PATH.into())
            );
        }

        #[test]
        fn esc_cancels_without_a_command() {
            let mut page = SettingsPage::default();
            press(&mut page, &ch('b'));
            assert_eq!(press(&mut page, &key(KeyCode::Esc)), Reaction::Handled);
        }

        #[test]
        fn esc_closes_the_prompt() {
            let mut page = SettingsPage::default();
            press(&mut page, &ch('b'));
            press(&mut page, &key(KeyCode::Esc));
            assert_eq!(page.backup, None);
        }

        #[test]
        fn failure_keeps_the_prompt_until_backup_done() {
            let mut page = SettingsPage::default();
            press(&mut page, &ch('b'));
            press(&mut page, &key(KeyCode::Enter));
            assert!(page.backup.is_some());
        }

        #[test]
        fn backup_done_closes_the_prompt() {
            let mut page = SettingsPage::default();
            press(&mut page, &ch('b'));
            page.backup_done();
            assert_eq!(page.backup, None);
        }

        #[test]
        fn b_on_the_pie_item_still_backs_up() {
            let mut page = on_pie();
            press(&mut page, &ch('b'));
            assert!(page.backup.is_some());
        }
    }

    mod restoring {
        use chrono::Utc;

        use super::*;

        /// A temporary folder holding `name` with `text`, and its path.
        fn file(name: &str, text: &str) -> (tempfile::TempDir, String) {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            let path = path.display().to_string();
            (dir, path)
        }

        fn backup_json() -> String {
            Backup::new(Utc::now(), UserSettings::default()).to_json_pretty()
        }

        /// Page whose Restore… prompt has `path` typed.
        fn choosing(path: &str) -> SettingsPage {
            let mut page = SettingsPage::default();
            press(&mut page, &ch('r'));
            for c in path.chars() {
                press(&mut page, &ch(c));
            }
            page
        }

        #[test]
        fn r_opens_an_empty_prompt() {
            let mut page = SettingsPage::default();
            press(&mut page, &ch('r'));
            assert_eq!(page.restore_path, Some(PathPrompt::new("")));
        }

        #[test]
        fn enter_on_the_item_opens_the_prompt() {
            let mut page = on_restore();
            press(&mut page, &key(KeyCode::Enter));
            assert!(page.restore_path.is_some());
        }

        #[test]
        fn a_blank_path_is_refused() {
            let mut page = choosing("");
            assert_eq!(
                press(&mut page, &key(KeyCode::Enter)),
                Reaction::Error(NO_PATH.into())
            );
        }

        #[test]
        fn a_missing_file_is_reported_and_the_prompt_stays() {
            let mut page = choosing("no-such-backup-file.json");
            let reaction = press(&mut page, &key(KeyCode::Enter));
            assert!(
                matches!(&reaction, Reaction::Error(m) if m.contains("Could not read")),
                "{reaction:?}"
            );
            assert!(page.restore_path.is_some());
        }

        #[test]
        fn a_file_that_is_not_a_backup_is_reported_and_nothing_opens() {
            let (_dir, path) = file("other.json", "{\"hello\": 1}");
            let mut page = choosing(&path);
            let reaction = press(&mut page, &key(KeyCode::Enter));
            assert!(matches!(reaction, Reaction::Error(_)), "{reaction:?}");
            assert!(page.restore.is_none());
        }

        #[test]
        fn a_good_file_opens_the_confirmation_in_place_of_the_prompt() {
            let (_dir, path) = file("b.json", &backup_json());
            let mut page = choosing(&path);
            press(&mut page, &key(KeyCode::Enter));
            assert_eq!(
                (page.restore_path.is_none(), page.restore.is_some()),
                (true, true)
            );
        }

        #[test]
        fn the_confirmation_says_what_will_be_replaced() {
            let (_dir, path) = file("b.json", &backup_json());
            let mut page = choosing(&path);
            press(&mut page, &key(KeyCode::Enter));
            let message = page.restore.map(|d| d.message).unwrap_or_default();
            assert!(message.starts_with("Replace all your data"), "{message}");
        }

        #[test]
        fn enter_without_a_password_is_refused() {
            let (_dir, path) = file("b.json", &backup_json());
            let mut page = choosing(&path);
            press(&mut page, &key(KeyCode::Enter));
            assert_eq!(
                press(&mut page, &key(KeyCode::Enter)),
                Reaction::Error(NO_PASSWORD.into())
            );
        }

        #[test]
        fn password_and_enter_restores() {
            let (_dir, path) = file("b.json", &backup_json());
            let mut page = choosing(&path);
            press(&mut page, &key(KeyCode::Enter));
            press(&mut page, &ch('p'));
            assert!(matches!(
                press(&mut page, &key(KeyCode::Enter)),
                Reaction::Run(Command::Restore { .. })
            ));
        }

        #[test]
        fn esc_cancels_the_confirmation() {
            let (_dir, path) = file("b.json", &backup_json());
            let mut page = choosing(&path);
            press(&mut page, &key(KeyCode::Enter));
            press(&mut page, &key(KeyCode::Esc));
            assert_eq!(page.restore, None);
        }

        #[test]
        fn restore_done_closes_the_confirmation() {
            let (_dir, path) = file("b.json", &backup_json());
            let mut page = choosing(&path);
            press(&mut page, &key(KeyCode::Enter));
            page.restore_done();
            assert_eq!(page.restore, None);
        }
    }

    mod track_new_accounts {
        use super::*;

        fn toggled(preferences: &UserSettings, pressed: KeyEvent) -> Reaction {
            on_track_new_accounts().handle_key(&pressed, preferences, &data(), today())
        }

        #[test]
        fn space_turns_it_off_and_saves() {
            assert_eq!(
                toggled(&UserSettings::default(), ch(' ')),
                Reaction::Run(Command::SaveSettings {
                    settings: UserSettings {
                        track_new_accounts: false,
                        ..UserSettings::default()
                    },
                    change: SettingChange::TrackNewAccounts(false),
                })
            );
        }

        #[test]
        fn enter_turns_it_back_on() {
            let off = UserSettings {
                track_new_accounts: false,
                pie_slices: 3,
                ..UserSettings::default()
            };
            assert_eq!(
                toggled(&off, key(KeyCode::Enter)),
                Reaction::Run(Command::SaveSettings {
                    settings: UserSettings {
                        track_new_accounts: true,
                        ..off.clone()
                    },
                    change: SettingChange::TrackNewAccounts(true),
                })
            );
        }

        #[test]
        fn letters_stay_page_shortcuts() {
            assert_eq!(
                toggled(&UserSettings::default(), ch('s')),
                Reaction::Run(Command::SignOut)
            );
        }
    }

    mod folded_sections {
        use super::*;

        fn saved(reaction: Reaction) -> UserSettings {
            match reaction {
                Reaction::Run(Command::SaveSettings { settings, change }) => {
                    assert_eq!(change, SettingChange::Folding);
                    settings
                }
                other => panic!("not a settings save: {other:?}"),
            }
        }

        #[test]
        fn the_cursor_starts_on_balances() {
            assert_eq!(on_folded_sections().fold_cursor, 0);
        }

        #[test]
        fn space_folds_the_section_under_the_cursor() {
            let mut page = on_folded_sections();
            let settings = saved(press(&mut page, &ch(' ')));
            assert_eq!(settings.folded, [SummarySection::Balances]);
        }

        #[test]
        fn enter_toggles_too() {
            let mut page = on_folded_sections();
            let settings = saved(press(&mut page, &key(KeyCode::Enter)));
            assert_eq!(settings.folded, [SummarySection::Balances]);
        }

        #[test]
        fn right_moves_to_the_next_section() {
            let mut page = on_folded_sections();
            press(&mut page, &key(KeyCode::Right));
            press(&mut page, &key(KeyCode::Right));
            let settings = saved(press(&mut page, &ch(' ')));
            assert_eq!(settings.folded, [SummarySection::NetWorth]);
        }

        #[test]
        fn right_stops_at_the_last_section() {
            let mut page = on_folded_sections();
            for _ in 0..9 {
                press(&mut page, &key(KeyCode::Right));
            }
            assert_eq!(page.fold_cursor, SummarySection::ALL.len() - 1);
        }

        #[test]
        fn left_stops_at_the_first_section() {
            let mut page = on_folded_sections();
            press(&mut page, &key(KeyCode::Left));
            assert_eq!(page.fold_cursor, 0);
        }

        #[test]
        fn space_unfolds_a_folded_section() {
            let mut page = on_folded_sections();
            let mut preferences = UserSettings::default();
            preferences.set_folded(SummarySection::Balances, true);
            preferences.set_folded(SummarySection::Year, true);
            let reaction = page.handle_key(&ch(' '), &preferences, &data(), today());
            assert_eq!(saved(reaction).folded, [SummarySection::Year]);
        }

        #[test]
        fn toggling_keeps_the_other_settings() {
            let mut page = on_folded_sections();
            let preferences = UserSettings {
                pie_slices: 3,
                ..UserSettings::default()
            };
            let reaction = page.handle_key(&ch(' '), &preferences, &data(), today());
            assert_eq!(saved(reaction).pie_slices, 3);
        }

        #[test]
        fn letters_still_work_as_shortcuts() {
            let mut page = on_folded_sections();
            press(&mut page, &ch('p'));
            assert!(page.password.is_some());
        }
    }

    mod devices {
        use super::*;

        #[test]
        fn v_opens_the_dialog_and_fetches_the_list() {
            let mut page = SettingsPage::default();
            assert_eq!(
                (press(&mut page, &ch('v')), page.devices.is_some()),
                (Reaction::Run(Command::LoadDevices), true)
            );
        }

        #[test]
        fn enter_on_the_item_opens_it() {
            let mut page = on_devices();
            assert_eq!(
                press(&mut page, &key(KeyCode::Enter)),
                Reaction::Run(Command::LoadDevices)
            );
        }

        #[test]
        fn the_item_sits_between_two_factor_and_back_up() {
            assert_eq!(on_devices().selected, SettingsItem::Devices);
        }

        #[test]
        fn the_open_dialog_counts_as_a_dialog() {
            let mut page = SettingsPage::default();
            press(&mut page, &ch('v'));
            assert!(page.dialog_open());
        }

        #[test]
        fn esc_closes_it() {
            let mut page = SettingsPage::default();
            press(&mut page, &ch('v'));
            press(&mut page, &key(KeyCode::Esc));
            assert_eq!(page.devices, None);
        }

        #[test]
        fn s_in_the_dialog_does_not_sign_out() {
            let mut page = SettingsPage::default();
            press(&mut page, &ch('v'));
            assert_eq!(press(&mut page, &ch('s')), Reaction::Handled);
        }

        #[test]
        fn loaded_devices_fill_the_open_dialog() {
            let mut page = SettingsPage::default();
            press(&mut page, &ch('v'));
            page.devices_loaded(vec![]);
            assert_eq!(page.devices.and_then(|d| d.devices), Some(vec![]));
        }
    }
}
