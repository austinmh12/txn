//! The Settings page's "Two-factor sign-in" dialog: the status with the
//! remembered devices, and the steps behind it (password, then for Set up…
//! the QR code and key with a confirmation code, then the recovery codes
//! shown once).
//!
//! Key handling is pure like the other dialogs: [`TwoFactorDialog::handle_key`]
//! returns a [`DialogKey`], and the page turns it into a
//! [`Command`](crate::command::Command). The answers come back through the
//! `SettingsPage` methods that call [`TwoFactorDialog`]'s transitions.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use txn_core::api::{RecoveryCodes, RememberedDevice, TwoFactorSetup, TwoFactorStatus};
use txn_core::messages;
use txn_core::two_factor::{Code, QR_QUIET_ZONE, QrMatrix, format_secret, parse_code};

use crate::command::Command;
use crate::pages::backup::{NO_PASSWORD, Password, PathKey, PathPrompt};
use crate::text::{edit_text, is_plain};

/// Quiet zone (light border, in modules) a scanner likes best.
pub const QR_PREFERRED_QUIET_ZONE: usize = 4;

/// Asked for with the password step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// Set up… (a new key; also replaces the key while it is on).
    SetUp,
    /// Turn off…
    TurnOff,
    /// New recovery codes…
    NewCodes,
}

impl Purpose {
    /// What the password dialog says it is for.
    pub const fn message(self) -> &'static str {
        match self {
            Self::SetUp => messages::SETUP_PASSWORD_HINT,
            Self::TurnOff => messages::CONFIRM_TURN_OFF_TWO_FACTOR,
            Self::NewCodes => messages::NEW_RECOVERY_CODES_PROMPT,
        }
    }
}

/// The QR code step of Set up…: the code as text lines (or why there is
/// none), the key to type in and the confirmation code typed so far.
#[derive(Clone, PartialEq, Eq)]
pub struct Setup {
    /// The QR code drawn for a terminal with the preferred quiet zone
    /// ([`QR_PREFERRED_QUIET_ZONE`]); empty when it can't be made.
    pub qr_wide: Vec<String>,
    /// The same with the smallest quiet zone ([`QR_QUIET_ZONE`]), for a
    /// terminal with too few rows for the wide one.
    pub qr_tight: Vec<String>,
    /// Why there is no QR code ([`messages::QR_TOO_LONG`]).
    pub qr_error: Option<String>,
    /// The key in groups of four, to type into the authenticator app.
    pub key: String,
    /// The code typed to confirm the setup.
    pub code: String,
}

impl std::fmt::Debug for Setup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Setup(***)")
    }
}

impl Setup {
    /// The step for a new pending key.
    pub fn new(setup: &TwoFactorSetup) -> Self {
        let (qr_wide, qr_tight, qr_error) = match QrMatrix::new(&setup.uri) {
            Ok(matrix) => (
                matrix.half_block_lines(QR_PREFERRED_QUIET_ZONE),
                matrix.half_block_lines(QR_QUIET_ZONE),
                None,
            ),
            Err(error) => (Vec::new(), Vec::new(), Some(error.to_string())),
        };
        Self {
            qr_wide,
            qr_tight,
            qr_error,
            key: format_secret(&setup.secret),
            code: String::new(),
        }
    }
}

/// The recovery codes, shown once.
#[derive(Clone, PartialEq, Eq)]
pub struct Codes {
    /// The codes as formatted by the server.
    pub codes: Vec<String>,
    /// The open Save to file… prompt.
    pub save: Option<PathPrompt>,
}

impl std::fmt::Debug for Codes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Codes({} codes)", self.codes.len())
    }
}

/// Where the dialog is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// The status and the remembered devices.
    List,
    /// Asking for the password.
    Password {
        /// What it is for.
        purpose: Purpose,
        /// Typed so far (`Debug` hides it).
        password: Password,
    },
    /// The QR code, the key and the confirmation code.
    Setup(Setup),
    /// The new recovery codes.
    Codes(Codes),
}

/// What a key did to the dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::large_enum_variant,
    reason = "short-lived, like `Reaction`, which carries a `Command` the same way"
)]
pub enum DialogKey {
    /// Used or ignored; the dialog stays open.
    Handled,
    /// Close the dialog.
    Close,
    /// Send this command.
    Run(Command),
    /// Show this error; the dialog stays open.
    Error(String),
}

/// The open Two-factor sign-in dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TwoFactorDialog {
    /// The step shown.
    pub step: Step,
    /// The selected remembered device (index into the status's devices).
    pub selected: usize,
}

impl Default for TwoFactorDialog {
    fn default() -> Self {
        Self {
            step: Step::List,
            selected: 0,
        }
    }
}

impl TwoFactorDialog {
    /// Handles a key given the last loaded `status` (`None` while it loads).
    ///
    /// On the list: ↑↓ select a device, `s` sets up, `o` turns off, `n` makes
    /// new recovery codes, `f` forgets the selected device, `F` forgets all
    /// of them, Esc closes. The password and setup steps take typing, Enter
    /// to go on and Esc to go back. On the recovery codes `s` (or Ctrl+S)
    /// asks for a file to save them to and Enter ("I've saved them") goes
    /// back to the list; Esc does nothing, as the codes are shown only once.
    pub fn handle_key(&mut self, key: &KeyEvent, status: Option<&TwoFactorStatus>) -> DialogKey {
        match &mut self.step {
            Step::List => self.list_key(key, status),
            Step::Password { purpose, password } => {
                let purpose = *purpose;
                match key.code {
                    KeyCode::Esc => {
                        self.step = Step::List;
                        DialogKey::Handled
                    }
                    KeyCode::Enter if password.is_empty() => {
                        DialogKey::Error(NO_PASSWORD.to_owned())
                    }
                    KeyCode::Enter => {
                        let password = password.clone();
                        DialogKey::Run(match purpose {
                            Purpose::SetUp => Command::StartTwoFactorSetup { password },
                            Purpose::TurnOff => Command::DisableTwoFactor { password },
                            Purpose::NewCodes => Command::NewRecoveryCodes { password },
                        })
                    }
                    _ => {
                        password.edit(key);
                        DialogKey::Handled
                    }
                }
            }
            Step::Setup(setup) => match key.code {
                KeyCode::Esc => {
                    self.step = Step::List;
                    DialogKey::Handled
                }
                KeyCode::Enter => match parse_code(&setup.code) {
                    Ok(Code::Totp(code)) => DialogKey::Run(Command::EnableTwoFactor { code }),
                    Ok(Code::Recovery(_)) => DialogKey::Error(messages::CODE_INVALID.to_owned()),
                    Err(error) => DialogKey::Error(error.to_string()),
                },
                _ => {
                    edit_text(&mut setup.code, key);
                    DialogKey::Handled
                }
            },
            Step::Codes(codes) => {
                if let Some(prompt) = &mut codes.save {
                    return match prompt.handle_key(key) {
                        PathKey::Handled => DialogKey::Handled,
                        PathKey::Cancel => {
                            codes.save = None;
                            DialogKey::Handled
                        }
                        PathKey::Error(message) => DialogKey::Error(message),
                        PathKey::Submit(path) => DialogKey::Run(Command::SaveRecoveryCodes {
                            path,
                            codes: RecoveryCodes {
                                recovery_codes: codes.codes.clone(),
                            },
                        }),
                    };
                }
                let ctrl_s =
                    key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('s');
                if ctrl_s || (key.code == KeyCode::Char('s') && is_plain(key)) {
                    codes.save = Some(PathPrompt::new(messages::RECOVERY_CODES_FILE_NAME));
                } else if key.code == KeyCode::Enter {
                    self.step = Step::List;
                }
                DialogKey::Handled
            }
        }
    }

    /// The keys of the list step.
    fn list_key(&mut self, key: &KeyEvent, status: Option<&TwoFactorStatus>) -> DialogKey {
        if key.code == KeyCode::Esc {
            return DialogKey::Close;
        }
        let Some(status) = status else {
            return DialogKey::Handled;
        };
        if !is_plain(key) {
            return DialogKey::Handled;
        }
        match key.code {
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down => {
                self.selected = (self.selected + 1).min(status.devices.len().saturating_sub(1));
            }
            KeyCode::Char('s') => self.ask_password(Purpose::SetUp),
            KeyCode::Char('o') if status.enabled => self.ask_password(Purpose::TurnOff),
            KeyCode::Char('n') if status.enabled => self.ask_password(Purpose::NewCodes),
            KeyCode::Char('o' | 'n') => {
                return DialogKey::Error(messages::TWO_FACTOR_NOT_ENABLED.to_owned());
            }
            KeyCode::Char('f') | KeyCode::Delete => {
                if let Some(device) = status.devices.get(self.selected) {
                    return DialogKey::Run(forget_command(device));
                }
            }
            KeyCode::Char('F') if !status.devices.is_empty() => {
                return DialogKey::Run(Command::ForgetAllDevices);
            }
            _ => {}
        }
        DialogKey::Handled
    }

    fn ask_password(&mut self, purpose: Purpose) {
        self.step = Step::Password {
            purpose,
            password: Password::default(),
        };
    }

    /// The new pending key arrived: show its QR code and key.
    pub fn show_setup(&mut self, setup: &TwoFactorSetup) {
        self.step = Step::Setup(Setup::new(setup));
    }

    /// New recovery codes arrived (after turning on or asking for new ones).
    pub fn show_codes(&mut self, codes: Vec<String>) {
        self.step = Step::Codes(Codes { codes, save: None });
    }

    /// The codes were written to their file.
    pub fn codes_saved(&mut self) {
        if let Step::Codes(codes) = &mut self.step {
            codes.save = None;
        }
    }

    /// Back to the list (turned off), keeping the selection in range.
    pub fn show_list(&mut self, devices: usize) {
        self.step = Step::List;
        self.show_list_keeping_step(devices);
    }

    /// Keeps the selection in range after the list of `devices` shrank.
    pub fn show_list_keeping_step(&mut self, devices: usize) {
        self.selected = self.selected.min(devices.saturating_sub(1));
    }
}

/// The command that forgets `device`.
fn forget_command(device: &RememberedDevice) -> Command {
    Command::ForgetDevice {
        id: device.id,
        label: device.label.clone(),
        current: device.current,
    }
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};
    use txn_core::DeviceId;

    use super::*;
    use crate::test_support::{ch, ctrl, key};

    fn device(id: i64, label: &str, current: bool) -> RememberedDevice {
        let at = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        RememberedDevice {
            id: DeviceId(id),
            label: label.to_owned(),
            created_at: at,
            last_used_at: at,
            expires_at: at + chrono::Duration::days(30),
            current,
        }
    }

    fn on() -> TwoFactorStatus {
        TwoFactorStatus {
            enabled: true,
            recovery_codes_left: 8,
            devices: vec![
                device(1, "Terminal (txn-tui)", true),
                device(2, "Firefox", false),
            ],
        }
    }

    fn off() -> TwoFactorStatus {
        TwoFactorStatus::default()
    }

    fn press(dialog: &mut TwoFactorDialog, status: &TwoFactorStatus, k: &KeyEvent) -> DialogKey {
        dialog.handle_key(k, Some(status))
    }

    fn typed(dialog: &mut TwoFactorDialog, status: &TwoFactorStatus, text: &str) {
        for c in text.chars() {
            press(dialog, status, &ch(c));
        }
    }

    fn setup() -> TwoFactorSetup {
        TwoFactorSetup {
            secret: "JBSWY3DPEHPK3PXP".into(),
            uri: "otpauth://totp/Transactions:alice?secret=JBSWY3DPEHPK3PXP&issuer=Transactions"
                .into(),
        }
    }

    fn setting_up() -> TwoFactorDialog {
        let mut dialog = TwoFactorDialog::default();
        dialog.show_setup(&setup());
        dialog
    }

    fn showing_codes() -> TwoFactorDialog {
        let mut dialog = TwoFactorDialog::default();
        dialog.show_codes(vec!["abcd-efgh-jk".into(), "mnpq-rstv-wx".into()]);
        dialog
    }

    mod list {
        use super::*;

        #[test]
        fn esc_closes() {
            let mut dialog = TwoFactorDialog::default();
            assert_eq!(
                press(&mut dialog, &on(), &key(KeyCode::Esc)),
                DialogKey::Close
            );
        }

        #[test]
        fn esc_closes_while_the_status_is_loading() {
            let mut dialog = TwoFactorDialog::default();
            assert_eq!(
                dialog.handle_key(&key(KeyCode::Esc), None),
                DialogKey::Close
            );
        }

        #[test]
        fn other_keys_wait_for_the_status() {
            let mut dialog = TwoFactorDialog::default();
            dialog.handle_key(&ch('s'), None);
            assert_eq!(dialog.step, Step::List);
        }

        #[test]
        fn s_asks_for_the_password_to_set_up() {
            let mut dialog = TwoFactorDialog::default();
            press(&mut dialog, &off(), &ch('s'));
            assert!(matches!(
                dialog.step,
                Step::Password {
                    purpose: Purpose::SetUp,
                    ..
                }
            ));
        }

        #[test]
        fn s_also_replaces_the_key_while_on() {
            let mut dialog = TwoFactorDialog::default();
            press(&mut dialog, &on(), &ch('s'));
            assert!(matches!(dialog.step, Step::Password { .. }));
        }

        #[test]
        fn o_asks_for_the_password_to_turn_off() {
            let mut dialog = TwoFactorDialog::default();
            press(&mut dialog, &on(), &ch('o'));
            assert!(matches!(
                dialog.step,
                Step::Password {
                    purpose: Purpose::TurnOff,
                    ..
                }
            ));
        }

        #[test]
        fn n_asks_for_the_password_for_new_codes() {
            let mut dialog = TwoFactorDialog::default();
            press(&mut dialog, &on(), &ch('n'));
            assert!(matches!(
                dialog.step,
                Step::Password {
                    purpose: Purpose::NewCodes,
                    ..
                }
            ));
        }

        #[test]
        fn o_while_off_says_it_is_off() {
            let mut dialog = TwoFactorDialog::default();
            assert_eq!(
                press(&mut dialog, &off(), &ch('o')),
                DialogKey::Error(messages::TWO_FACTOR_NOT_ENABLED.to_owned())
            );
        }

        #[test]
        fn n_while_off_says_it_is_off() {
            let mut dialog = TwoFactorDialog::default();
            assert_eq!(
                press(&mut dialog, &off(), &ch('n')),
                DialogKey::Error(messages::TWO_FACTOR_NOT_ENABLED.to_owned())
            );
        }

        #[test]
        fn down_selects_the_next_device_and_stops_at_the_last() {
            let mut dialog = TwoFactorDialog::default();
            press(&mut dialog, &on(), &key(KeyCode::Down));
            press(&mut dialog, &on(), &key(KeyCode::Down));
            assert_eq!(dialog.selected, 1);
        }

        #[test]
        fn up_stops_at_the_first_device() {
            let mut dialog = TwoFactorDialog::default();
            press(&mut dialog, &on(), &key(KeyCode::Up));
            assert_eq!(dialog.selected, 0);
        }

        #[test]
        fn f_forgets_the_selected_device() {
            let mut dialog = TwoFactorDialog::default();
            press(&mut dialog, &on(), &key(KeyCode::Down));
            assert_eq!(
                press(&mut dialog, &on(), &ch('f')),
                DialogKey::Run(Command::ForgetDevice {
                    id: DeviceId(2),
                    label: "Firefox".into(),
                    current: false
                })
            );
        }

        #[test]
        fn forgetting_this_device_says_so() {
            let mut dialog = TwoFactorDialog::default();
            assert_eq!(
                press(&mut dialog, &on(), &ch('f')),
                DialogKey::Run(Command::ForgetDevice {
                    id: DeviceId(1),
                    label: "Terminal (txn-tui)".into(),
                    current: true
                })
            );
        }

        #[test]
        fn f_with_no_devices_does_nothing() {
            let mut dialog = TwoFactorDialog::default();
            assert_eq!(press(&mut dialog, &off(), &ch('f')), DialogKey::Handled);
        }

        #[test]
        fn capital_f_forgets_every_device() {
            let mut dialog = TwoFactorDialog::default();
            assert_eq!(
                press(&mut dialog, &on(), &ch('F')),
                DialogKey::Run(Command::ForgetAllDevices)
            );
        }

        #[test]
        fn capital_f_with_no_devices_does_nothing() {
            let mut dialog = TwoFactorDialog::default();
            assert_eq!(press(&mut dialog, &off(), &ch('F')), DialogKey::Handled);
        }

        #[test]
        fn control_keys_are_ignored() {
            let mut dialog = TwoFactorDialog::default();
            press(&mut dialog, &on(), &ctrl('s'));
            assert_eq!(dialog.step, Step::List);
        }

        #[test]
        fn showing_the_list_clamps_the_selection() {
            let mut dialog = TwoFactorDialog {
                step: Step::List,
                selected: 5,
            };
            dialog.show_list(2);
            assert_eq!(dialog.selected, 1);
        }
    }

    mod password {
        use super::*;

        fn asking(purpose: Purpose) -> TwoFactorDialog {
            TwoFactorDialog {
                step: Step::Password {
                    purpose,
                    password: Password::default(),
                },
                selected: 0,
            }
        }

        #[test]
        fn letters_are_typed_not_shortcuts() {
            let mut dialog = asking(Purpose::SetUp);
            typed(&mut dialog, &on(), "sofn");
            assert_eq!(
                dialog.step,
                Step::Password {
                    purpose: Purpose::SetUp,
                    password: Password::new("sofn")
                }
            );
        }

        #[test]
        fn enter_without_a_password_is_refused() {
            let mut dialog = asking(Purpose::SetUp);
            assert_eq!(
                press(&mut dialog, &on(), &key(KeyCode::Enter)),
                DialogKey::Error(NO_PASSWORD.to_owned())
            );
        }

        #[test]
        fn enter_starts_the_setup() {
            let mut dialog = asking(Purpose::SetUp);
            typed(&mut dialog, &off(), "pw");
            assert_eq!(
                press(&mut dialog, &off(), &key(KeyCode::Enter)),
                DialogKey::Run(Command::StartTwoFactorSetup {
                    password: Password::new("pw")
                })
            );
        }

        #[test]
        fn enter_turns_off() {
            let mut dialog = asking(Purpose::TurnOff);
            typed(&mut dialog, &on(), "pw");
            assert_eq!(
                press(&mut dialog, &on(), &key(KeyCode::Enter)),
                DialogKey::Run(Command::DisableTwoFactor {
                    password: Password::new("pw")
                })
            );
        }

        #[test]
        fn enter_asks_for_new_codes() {
            let mut dialog = asking(Purpose::NewCodes);
            typed(&mut dialog, &on(), "pw");
            assert_eq!(
                press(&mut dialog, &on(), &key(KeyCode::Enter)),
                DialogKey::Run(Command::NewRecoveryCodes {
                    password: Password::new("pw")
                })
            );
        }

        #[test]
        fn the_step_stays_after_enter_so_a_wrong_password_can_be_retyped() {
            let mut dialog = asking(Purpose::TurnOff);
            typed(&mut dialog, &on(), "pw");
            press(&mut dialog, &on(), &key(KeyCode::Enter));
            assert!(matches!(dialog.step, Step::Password { .. }));
        }

        #[test]
        fn esc_goes_back_to_the_list() {
            let mut dialog = asking(Purpose::TurnOff);
            press(&mut dialog, &on(), &key(KeyCode::Esc));
            assert_eq!(dialog.step, Step::List);
        }

        #[test]
        fn debug_hides_the_password() {
            let mut dialog = asking(Purpose::SetUp);
            typed(&mut dialog, &on(), "hunter2");
            assert!(!format!("{dialog:?}").contains("hunter2"));
        }

        #[test]
        fn each_purpose_has_its_own_message() {
            assert_ne!(Purpose::SetUp.message(), Purpose::NewCodes.message());
        }
    }

    mod setup_step {
        use super::*;

        #[test]
        fn shows_the_key_in_groups() {
            let Step::Setup(setup) = setting_up().step else {
                panic!("not the setup step");
            };
            assert_eq!(setup.key, "JBSW Y3DP EHPK 3PXP");
        }

        #[test]
        fn draws_the_qr_code_with_half_blocks() {
            let Step::Setup(setup) = setting_up().step else {
                panic!("not the setup step");
            };
            assert!(setup.qr_error.is_none() && !setup.qr_wide.is_empty());
        }

        #[test]
        fn the_wide_quiet_zone_needs_more_rows() {
            let Step::Setup(setup) = setting_up().step else {
                panic!("not the setup step");
            };
            assert!(setup.qr_wide.len() > setup.qr_tight.len());
        }

        #[test]
        fn a_text_too_long_for_a_qr_code_gives_the_core_text_and_keeps_the_key() {
            let mut dialog = TwoFactorDialog::default();
            dialog.show_setup(&TwoFactorSetup {
                secret: "JBSWY3DP".into(),
                uri: "x".repeat(8000),
            });
            let Step::Setup(setup) = dialog.step else {
                panic!("not the setup step");
            };
            assert_eq!(
                (
                    setup.qr_error.as_deref(),
                    setup.key.as_str(),
                    setup.qr_wide.len()
                ),
                (Some(messages::QR_TOO_LONG), "JBSW Y3DP", 0)
            );
        }

        #[test]
        fn typing_fills_the_code() {
            let mut dialog = setting_up();
            typed(&mut dialog, &off(), "123 456");
            let Step::Setup(setup) = dialog.step else {
                panic!("not the setup step");
            };
            assert_eq!(setup.code, "123 456");
        }

        #[test]
        fn enter_turns_two_factor_on_with_the_normalised_code() {
            let mut dialog = setting_up();
            typed(&mut dialog, &off(), "123 456");
            assert_eq!(
                press(&mut dialog, &off(), &key(KeyCode::Enter)),
                DialogKey::Run(Command::EnableTwoFactor {
                    code: "123456".into()
                })
            );
        }

        #[test]
        fn blank_code_is_refused_with_the_core_text() {
            let mut dialog = setting_up();
            assert_eq!(
                press(&mut dialog, &off(), &key(KeyCode::Enter)),
                DialogKey::Error(messages::CODE_MISSING.to_owned())
            );
        }

        #[test]
        fn a_recovery_code_does_not_confirm_the_setup() {
            let mut dialog = setting_up();
            typed(&mut dialog, &off(), "abcd-efgh-jk");
            assert_eq!(
                press(&mut dialog, &off(), &key(KeyCode::Enter)),
                DialogKey::Error(messages::CODE_INVALID.to_owned())
            );
        }

        #[test]
        fn esc_discards_the_key_and_goes_back_to_the_list() {
            let mut dialog = setting_up();
            press(&mut dialog, &off(), &key(KeyCode::Esc));
            assert_eq!(dialog.step, Step::List);
        }

        #[test]
        fn debug_hides_the_key() {
            assert!(!format!("{:?}", setting_up()).contains("JBSW"));
        }
    }

    mod codes_step {
        use super::*;

        #[test]
        fn esc_does_not_discard_the_codes() {
            let mut dialog = showing_codes();
            press(&mut dialog, &on(), &key(KeyCode::Esc));
            assert!(matches!(dialog.step, Step::Codes(_)));
        }

        #[test]
        fn enter_confirms_they_are_saved_and_shows_the_list() {
            let mut dialog = showing_codes();
            press(&mut dialog, &on(), &key(KeyCode::Enter));
            assert_eq!(dialog.step, Step::List);
        }

        #[test]
        fn s_opens_the_save_prompt_with_the_suggested_name() {
            let mut dialog = showing_codes();
            press(&mut dialog, &on(), &ch('s'));
            let Step::Codes(codes) = dialog.step else {
                panic!("not the codes step");
            };
            assert_eq!(
                codes.save,
                Some(PathPrompt::new(messages::RECOVERY_CODES_FILE_NAME))
            );
        }

        #[test]
        fn ctrl_s_opens_the_save_prompt() {
            let mut dialog = showing_codes();
            press(&mut dialog, &on(), &ctrl('s'));
            assert!(matches!(
                dialog.step,
                Step::Codes(Codes { save: Some(_), .. })
            ));
        }

        #[test]
        fn enter_in_the_prompt_saves_the_codes_to_the_path() {
            let mut dialog = showing_codes();
            press(&mut dialog, &on(), &ch('s'));
            assert_eq!(
                press(&mut dialog, &on(), &key(KeyCode::Enter)),
                DialogKey::Run(Command::SaveRecoveryCodes {
                    path: messages::RECOVERY_CODES_FILE_NAME.to_owned(),
                    codes: RecoveryCodes {
                        recovery_codes: vec!["abcd-efgh-jk".into(), "mnpq-rstv-wx".into()]
                    }
                })
            );
        }

        #[test]
        fn enter_in_the_prompt_does_not_confirm_the_codes() {
            let mut dialog = showing_codes();
            press(&mut dialog, &on(), &ch('s'));
            press(&mut dialog, &on(), &key(KeyCode::Enter));
            assert!(matches!(dialog.step, Step::Codes(_)));
        }

        #[test]
        fn esc_in_the_prompt_closes_only_the_prompt() {
            let mut dialog = showing_codes();
            press(&mut dialog, &on(), &ch('s'));
            press(&mut dialog, &on(), &key(KeyCode::Esc));
            assert!(matches!(dialog.step, Step::Codes(Codes { save: None, .. })));
        }

        #[test]
        fn a_blank_path_is_refused() {
            let mut dialog = showing_codes();
            press(&mut dialog, &on(), &ch('s'));
            press(&mut dialog, &on(), &ctrl('u'));
            assert_eq!(
                press(&mut dialog, &on(), &key(KeyCode::Enter)),
                DialogKey::Error(crate::pages::backup::NO_PATH.to_owned())
            );
        }

        #[test]
        fn saved_codes_close_the_prompt() {
            let mut dialog = showing_codes();
            press(&mut dialog, &on(), &ch('s'));
            dialog.codes_saved();
            assert!(matches!(dialog.step, Step::Codes(Codes { save: None, .. })));
        }

        #[test]
        fn debug_hides_the_codes() {
            assert!(!format!("{:?}", showing_codes()).contains("abcd"));
        }
    }
}
