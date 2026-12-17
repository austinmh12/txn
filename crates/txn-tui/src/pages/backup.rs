//! The Settings page's Back up, Restore and Delete all data dialogs: a file
//! path prompt (backing up and choosing the file to restore), the restore
//! confirmation and the delete-all confirmation, the last two asking for the
//! user's password (masked, and hidden from `Debug`).

use std::fmt;

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use txn_core::Backup;

use crate::command::Command;
use crate::text::edit_text;

/// Error when the path box is blank.
pub const NO_PATH: &str = "Type a file path";

/// Error when Enter is pressed in a password dialog with nothing typed.
pub const NO_PASSWORD: &str = "Type your password to confirm, or press Esc to cancel";

/// A typed password. `Debug` hides it, so commands and dialogs holding one
/// can be logged or compared in tests safely.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Password(String);

impl Password {
    /// A password with this text, for tests.
    #[cfg(test)]
    pub fn new(text: &str) -> Self {
        Self(text.to_owned())
    }

    /// What was typed.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether nothing is typed.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// One mask character per typed character.
    pub fn masked(&self, mask: char) -> String {
        self.0.chars().map(|_| mask).collect()
    }

    /// Applies an editing key; `true` when it was used.
    pub fn edit(&mut self, key: &KeyEvent) -> bool {
        edit_text(&mut self.0, key)
    }
}

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Password(***)")
    }
}

/// What a key did to a password dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasswordKey {
    /// Used (or ignored); the dialog stays open.
    Handled,
    /// Esc: close the dialog.
    Cancel,
    /// Enter with a password typed.
    Submit,
    /// Enter with no password: the message to show.
    Error(String),
}

/// Shared keys of the password dialogs: typing edits, Enter submits (only
/// with a password), Esc cancels.
fn password_key(password: &mut Password, key: &KeyEvent) -> PasswordKey {
    match key.code {
        KeyCode::Esc => PasswordKey::Cancel,
        KeyCode::Enter if password.is_empty() => PasswordKey::Error(NO_PASSWORD.to_owned()),
        KeyCode::Enter => PasswordKey::Submit,
        _ => {
            password.edit(key);
            PasswordKey::Handled
        }
    }
}

/// What a key did to a [`PathPrompt`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathKey {
    /// Used; the prompt stays open.
    Handled,
    /// Esc: close the prompt.
    Cancel,
    /// Enter or Ctrl+S: the trimmed path to use.
    Submit(String),
    /// Nothing to use: the message to show.
    Error(String),
}

/// A one-line file path prompt (Back up…, and choosing the Restore… file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathPrompt {
    /// The path as typed.
    pub path: String,
}

impl PathPrompt {
    /// A prompt starting with `path` typed in.
    pub fn new(path: impl Into<String>) -> Self {
        Self { path: path.into() }
    }

    /// Typing edits the path; Enter or Ctrl+S submits it; Esc cancels.
    pub fn handle_key(&mut self, key: &KeyEvent) -> PathKey {
        let ctrl_s =
            key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('s');
        match key.code {
            KeyCode::Esc => PathKey::Cancel,
            KeyCode::Enter => self.submit(),
            _ if ctrl_s => self.submit(),
            _ => {
                edit_text(&mut self.path, key);
                PathKey::Handled
            }
        }
    }

    fn submit(&self) -> PathKey {
        let path = self.path.trim();
        if path.is_empty() {
            PathKey::Error(NO_PATH.to_owned())
        } else {
            PathKey::Submit(path.to_owned())
        }
    }
}

/// The open restore confirmation for a backup that was read and checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreDialog {
    /// The parsed backup, sent when confirmed.
    pub backup: Box<Backup>,
    /// The day it was made, in the user's time zone.
    pub created_on: NaiveDate,
    /// [`txn_core::messages::confirm_restore`] text.
    pub message: String,
    /// The password typed so far.
    pub password: Password,
}

impl RestoreDialog {
    /// Handles a key: typing edits the password, Enter restores (only with
    /// a password), Esc cancels.
    pub fn handle_key(&mut self, key: &KeyEvent) -> RestoreKey {
        match password_key(&mut self.password, key) {
            PasswordKey::Handled => RestoreKey::Handled,
            PasswordKey::Cancel => RestoreKey::Cancel,
            PasswordKey::Error(message) => RestoreKey::Error(message),
            PasswordKey::Submit => RestoreKey::Submit,
        }
    }

    /// The command that restores the backup with the typed password.
    pub fn command(&self) -> Command {
        Command::Restore {
            password: self.password.clone(),
            backup: self.backup.clone(),
            created_on: self.created_on,
        }
    }
}

/// What a key did to a [`RestoreDialog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestoreKey {
    /// Used; the dialog stays open.
    Handled,
    /// Esc: close the dialog.
    Cancel,
    /// Enter with a password: send the restore ([`RestoreDialog::command`]).
    Submit,
    /// Enter without a password: the message to show.
    Error(String),
}

/// The open Delete all data confirmation: just the password.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeleteDialog {
    /// The password typed so far.
    pub password: Password,
}

/// What a key did to a [`DeleteDialog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeleteKey {
    /// Used; the dialog stays open.
    Handled,
    /// Esc: close the dialog.
    Cancel,
    /// Ctrl+B: back up first (the dialog stays open underneath).
    BackUpFirst,
    /// Enter with a password: delete everything ([`DeleteDialog::command`]).
    Submit,
    /// Enter without a password: the message to show.
    Error(String),
}

impl DeleteDialog {
    /// Typing edits the password, Enter deletes (only with a password),
    /// Ctrl+B backs up first, Esc cancels.
    pub fn handle_key(&mut self, key: &KeyEvent) -> DeleteKey {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('b') {
            return DeleteKey::BackUpFirst;
        }
        match password_key(&mut self.password, key) {
            PasswordKey::Handled => DeleteKey::Handled,
            PasswordKey::Cancel => DeleteKey::Cancel,
            PasswordKey::Error(message) => DeleteKey::Error(message),
            PasswordKey::Submit => DeleteKey::Submit,
        }
    }

    /// The command that deletes everything with the typed password.
    pub fn command(&self) -> Command {
        Command::ResetAll {
            password: self.password.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use txn_core::UserSettings;

    use super::*;
    use crate::test_support::{ch, ctrl, key, today};

    fn typed_password(password: &str) -> DeleteDialog {
        let mut dialog = DeleteDialog::default();
        for c in password.chars() {
            dialog.handle_key(&ch(c));
        }
        dialog
    }

    fn restore_dialog() -> RestoreDialog {
        RestoreDialog {
            backup: Box::new(Backup::new(Utc::now(), UserSettings::default())),
            created_on: today(),
            message: String::new(),
            password: Password::default(),
        }
    }

    #[test]
    fn password_debug_hides_the_text() {
        assert_eq!(format!("{:?}", Password::new("hunter22")), "Password(***)");
    }

    #[test]
    fn path_enter_submits_the_trimmed_path() {
        let mut prompt = PathPrompt::new("  a.json ");
        assert_eq!(
            prompt.handle_key(&key(KeyCode::Enter)),
            PathKey::Submit("a.json".into())
        );
    }

    #[test]
    fn path_ctrl_s_submits() {
        let mut prompt = PathPrompt::new("a.json");
        assert_eq!(
            prompt.handle_key(&ctrl('s')),
            PathKey::Submit("a.json".into())
        );
    }

    #[test]
    fn path_esc_cancels() {
        assert_eq!(
            PathPrompt::new("a").handle_key(&key(KeyCode::Esc)),
            PathKey::Cancel
        );
    }

    #[test]
    fn blank_path_is_an_error() {
        assert_eq!(
            PathPrompt::new(" ").handle_key(&key(KeyCode::Enter)),
            PathKey::Error(NO_PATH.into())
        );
    }

    #[test]
    fn path_typing_appends() {
        let mut prompt = PathPrompt::new("a");
        prompt.handle_key(&ch('b'));
        assert_eq!(prompt.path, "ab");
    }

    #[test]
    fn delete_enter_without_a_password_is_an_error() {
        assert_eq!(
            DeleteDialog::default().handle_key(&key(KeyCode::Enter)),
            DeleteKey::Error(NO_PASSWORD.into())
        );
    }

    #[test]
    fn delete_enter_with_a_password_runs_reset() {
        let mut dialog = typed_password("pw");
        assert_eq!(
            (dialog.handle_key(&key(KeyCode::Enter)), dialog.command()),
            (
                DeleteKey::Submit,
                Command::ResetAll {
                    password: Password::new("pw")
                }
            )
        );
    }

    #[test]
    fn delete_ctrl_b_backs_up_first() {
        assert_eq!(
            DeleteDialog::default().handle_key(&ctrl('b')),
            DeleteKey::BackUpFirst
        );
    }

    #[test]
    fn delete_letters_are_typed_not_shortcuts() {
        assert_eq!(typed_password("bdq").password.as_str(), "bdq");
    }

    #[test]
    fn restore_enter_without_a_password_is_an_error() {
        assert_eq!(
            restore_dialog().handle_key(&key(KeyCode::Enter)),
            RestoreKey::Error(NO_PASSWORD.into())
        );
    }

    #[test]
    fn restore_enter_with_a_password_sends_the_backup() {
        let mut dialog = restore_dialog();
        dialog.handle_key(&ch('x'));
        assert_eq!(dialog.handle_key(&key(KeyCode::Enter)), RestoreKey::Submit);
        let Command::Restore {
            password, backup, ..
        } = dialog.command()
        else {
            panic!("expected a restore");
        };
        assert_eq!((password, backup), (Password::new("x"), dialog.backup));
    }

    #[test]
    fn restore_esc_cancels() {
        assert_eq!(
            restore_dialog().handle_key(&key(KeyCode::Esc)),
            RestoreKey::Cancel
        );
    }
}
