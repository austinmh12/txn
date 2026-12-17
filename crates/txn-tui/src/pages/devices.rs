//! The Settings page's Signed-in devices dialog: the user's sessions (this
//! one first) and "Sign out other devices". `o` asks to confirm, `y` signs
//! the others out, `n` or Esc goes back; Esc on the list closes.

use chrono::{DateTime, Local, NaiveDate, Utc};
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::api::SignedInDevice;
use txn_core::{messages, sessions};

use crate::command::Command;

/// What a key did to the [`DevicesDialog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DevicesKey {
    /// Used (or ignored); the dialog stays open.
    Handled,
    /// Esc on the list: close the dialog.
    Close,
    /// Run this command (the dialog stays open).
    Run(Command),
    /// Nothing to do; show this note in the status line.
    Notice(String),
}

/// The open Signed-in devices dialog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DevicesDialog {
    /// The devices, this one first; `None` while loading.
    pub devices: Option<Vec<SignedInDevice>>,
    /// Whether "Sign out other devices" is waiting for `y`.
    pub confirming: bool,
}

/// The day of `time` in the user's time zone.
fn local_date(time: DateTime<Utc>) -> NaiveDate {
    time.with_timezone(&Local).date_naive()
}

impl DevicesDialog {
    /// Shows the loaded `devices` (and leaves any confirmation).
    pub fn loaded(&mut self, devices: Vec<SignedInDevice>) {
        self.devices = Some(devices);
        self.confirming = false;
    }

    /// One line per device, dates in the user's time zone.
    pub fn lines(&self) -> Vec<String> {
        self.devices
            .iter()
            .flatten()
            .map(|device| sessions::line(device, local_date))
            .collect()
    }

    /// The confirmation while asking.
    pub fn confirm_text(&self) -> Option<String> {
        if !self.confirming {
            return None;
        }
        self.devices
            .as_deref()
            .and_then(sessions::confirm_sign_out_others)
    }

    /// Handles a key: on the list `o` asks to sign out the others (a note
    /// when there are none), Esc closes; on the confirmation `y` signs them
    /// out, `n`/Esc goes back. Every other key is swallowed.
    pub fn handle_key(&mut self, key: &KeyEvent) -> DevicesKey {
        if self.confirming {
            return match key.code {
                KeyCode::Char('y' | 'Y') => {
                    self.confirming = false;
                    DevicesKey::Run(Command::SignOutOtherDevices)
                }
                KeyCode::Char('n' | 'N') | KeyCode::Esc => {
                    self.confirming = false;
                    DevicesKey::Handled
                }
                _ => DevicesKey::Handled,
            };
        }
        match key.code {
            KeyCode::Esc => DevicesKey::Close,
            KeyCode::Char('o') => match &self.devices {
                Some(devices) if sessions::other_count(devices) > 0 => {
                    self.confirming = true;
                    DevicesKey::Handled
                }
                Some(_) => DevicesKey::Notice(messages::NO_OTHER_DEVICES.to_owned()),
                None => DevicesKey::Handled,
            },
            _ => DevicesKey::Handled,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{ch, key};

    fn device(label: &str, current: bool) -> SignedInDevice {
        let at = Utc::now();
        SignedInDevice {
            label: label.to_owned(),
            created_at: at,
            last_used_at: at,
            current,
        }
    }

    fn with_others() -> DevicesDialog {
        let mut dialog = DevicesDialog::default();
        dialog.loaded(vec![device("Here", true), device("There", false)]);
        dialog
    }

    #[test]
    fn lists_one_line_per_device() {
        let lines = with_others().lines();
        assert_eq!(
            (lines.len(), lines[0].starts_with("Here (this device)")),
            (2, true)
        );
    }

    #[test]
    fn esc_closes_the_list() {
        assert_eq!(
            with_others().handle_key(&key(KeyCode::Esc)),
            DevicesKey::Close
        );
    }

    #[test]
    fn o_asks_to_confirm() {
        let mut dialog = with_others();
        dialog.handle_key(&ch('o'));
        assert_eq!(
            dialog.confirm_text(),
            Some(messages::confirm_sign_out_others(1))
        );
    }

    #[test]
    fn y_signs_out_the_others() {
        let mut dialog = with_others();
        dialog.handle_key(&ch('o'));
        assert_eq!(
            dialog.handle_key(&ch('y')),
            DevicesKey::Run(Command::SignOutOtherDevices)
        );
    }

    #[test]
    fn n_goes_back_to_the_list() {
        let mut dialog = with_others();
        dialog.handle_key(&ch('o'));
        dialog.handle_key(&ch('n'));
        assert!(!dialog.confirming);
    }

    #[test]
    fn enter_does_not_confirm() {
        let mut dialog = with_others();
        dialog.handle_key(&ch('o'));
        assert_eq!(dialog.handle_key(&key(KeyCode::Enter)), DevicesKey::Handled);
    }

    #[test]
    fn alone_there_is_nobody_to_sign_out() {
        let mut dialog = DevicesDialog::default();
        dialog.loaded(vec![device("Here", true)]);
        assert_eq!(
            dialog.handle_key(&ch('o')),
            DevicesKey::Notice(messages::NO_OTHER_DEVICES.to_owned())
        );
    }

    #[test]
    fn o_does_nothing_while_loading() {
        let mut dialog = DevicesDialog::default();
        dialog.handle_key(&ch('o'));
        assert!(!dialog.confirming);
    }
}
