use chrono::{TimeZone, Utc};
use txn_core::DeviceId;
use txn_core::api::{RecoveryCodes, RememberedDevice, TwoFactorSetup, TwoFactorStatus};
use txn_core::messages::{
    BAD_LOGIN, CODE_INVALID, NO_PENDING_SETUP, RECOVERY_CODES_REPLACED, TWO_FACTOR_DISABLED,
    TWO_FACTOR_ENABLED, WRONG_PASSWORD, WRONG_SETUP_CODE,
};
use txn_core::two_factor::QrMatrix;

use super::*;
use crate::state::api::Method;
use crate::state::status::Status;

const URI: &str = "otpauth://totp/Transactions:austin?secret=JBSWY3DPEHPK3PXP&issuer=Transactions";

fn server_error(status: u16, message: &str) -> ApiError {
    ApiError::Server {
        status,
        message: message.into(),
    }
}

fn setup() -> TwoFactorSetup {
    TwoFactorSetup {
        secret: "JBSWY3DPEHPK3PXP".into(),
        uri: URI.into(),
    }
}

fn codes() -> RecoveryCodes {
    RecoveryCodes {
        recovery_codes: vec!["abcd-efgh-jk".into(), "mnpq-rstu-vw".into()],
    }
}

fn typed(flow: Flow, password: &str) -> TwoFactorDialog {
    let mut dialog = TwoFactorDialog::new(flow);
    dialog.edit_password(password.to_owned());
    dialog
}

/// A set-up dialog on its code step.
fn scanning() -> TwoFactorDialog {
    let mut dialog = typed(Flow::SetUp, "secret");
    dialog.begin();
    dialog.setup_received(&setup());
    dialog
}

fn device(id: i64, label: &str, current: bool) -> RememberedDevice {
    RememberedDevice {
        id: DeviceId(id),
        label: label.into(),
        created_at: Utc.with_ymd_and_hms(2026, 12, 1, 8, 0, 0).unwrap(),
        last_used_at: Utc.with_ymd_and_hms(2026, 12, 16, 8, 0, 0).unwrap(),
        expires_at: Utc.with_ymd_and_hms(2027, 1, 15, 8, 0, 0).unwrap(),
        current,
    }
}

mod password_step {
    use super::*;

    #[test]
    fn cannot_confirm_without_a_password() {
        assert!(!TwoFactorDialog::new(Flow::SetUp).can_confirm());
    }

    #[test]
    fn set_up_asks_for_a_new_key() {
        let call = typed(Flow::SetUp, "secret").begin().unwrap();
        assert_eq!(
            (call.request, call.reply),
            (
                ApiRequest::start_two_factor_setup("secret").unwrap(),
                Reply::Setup
            )
        );
    }

    #[test]
    fn turn_off_sends_the_password_to_disable() {
        let call = typed(Flow::TurnOff, "secret").begin().unwrap();
        assert_eq!(
            (call.request, call.reply),
            (
                ApiRequest::disable_two_factor("secret").unwrap(),
                Reply::Nothing
            )
        );
    }

    #[test]
    fn new_codes_ask_for_recovery_codes() {
        let call = typed(Flow::NewCodes, "secret").begin().unwrap();
        assert_eq!(
            (call.request, call.reply),
            (
                ApiRequest::new_recovery_codes("secret").unwrap(),
                Reply::Codes
            )
        );
    }

    #[test]
    fn begin_marks_the_dialog_busy_and_refuses_a_second_call() {
        let mut dialog = typed(Flow::SetUp, "secret");
        dialog.begin();
        assert!((dialog.busy, dialog.begin().is_none()) == (true, true));
    }

    #[test]
    fn begin_refuses_an_empty_password() {
        assert!(TwoFactorDialog::new(Flow::TurnOff).begin().is_none());
    }

    #[test]
    fn editing_clears_the_error() {
        let mut dialog = typed(Flow::SetUp, "x");
        dialog.begin();
        dialog.failed(&server_error(401, BAD_LOGIN));
        dialog.edit_password("y".into());
        assert_eq!(dialog.error, None);
    }

    #[test]
    fn the_prompts_differ_per_flow() {
        let prompts: Vec<_> = [Flow::SetUp, Flow::TurnOff, Flow::NewCodes]
            .into_iter()
            .map(|flow| TwoFactorDialog::new(flow).prompt())
            .collect();
        assert!(prompts[0] != prompts[1] && prompts[1] != prompts[2] && prompts[0] != prompts[2]);
    }

    #[test]
    fn turn_off_is_the_dangerous_one() {
        assert!(TwoFactorDialog::new(Flow::TurnOff).is_danger());
    }
}

mod failed {
    use super::*;

    fn busy(flow: Flow) -> TwoFactorDialog {
        let mut dialog = typed(flow, "wrong");
        dialog.begin();
        dialog
    }

    #[test]
    fn a_wrong_password_stays_signed_in() {
        let mut dialog = busy(Flow::SetUp);
        assert!(!dialog.failed(&server_error(401, BAD_LOGIN)));
    }

    #[test]
    fn a_wrong_password_says_so_and_clears_the_box() {
        let mut dialog = busy(Flow::SetUp);
        dialog.failed(&server_error(401, BAD_LOGIN));
        assert_eq!(
            (dialog.error, dialog.password, dialog.busy),
            (Some(WRONG_PASSWORD.to_owned()), String::new(), false)
        );
    }

    #[test]
    fn any_other_401_is_a_lost_session() {
        let mut dialog = busy(Flow::TurnOff);
        assert!(dialog.failed(&server_error(401, "Not signed in")));
    }

    #[test]
    fn other_errors_show_their_text() {
        let mut dialog = busy(Flow::NewCodes);
        dialog.failed(&server_error(429, "Too many tries"));
        assert_eq!(dialog.error, Some("Too many tries".to_owned()));
    }

    #[test]
    fn a_wrong_setup_code_keeps_the_step_and_clears_the_code() {
        let mut dialog = scanning();
        dialog.edit_code("123456".into());
        dialog.begin();
        let lost = dialog.failed(&server_error(422, WRONG_SETUP_CODE));
        assert_eq!(
            (
                lost,
                dialog.error.clone(),
                dialog.code.clone(),
                dialog.is_scanning()
            ),
            (
                false,
                Some(WRONG_SETUP_CODE.to_owned()),
                String::new(),
                true
            )
        );
    }

    #[test]
    fn a_missing_pending_key_shows_its_text() {
        let mut dialog = scanning();
        dialog.edit_code("123456".into());
        dialog.begin();
        dialog.failed(&server_error(409, NO_PENDING_SETUP));
        assert_eq!(dialog.error, Some(NO_PENDING_SETUP.to_owned()));
    }
}

mod scan_step {
    use super::*;

    #[test]
    fn follows_the_password_step() {
        assert!(scanning().is_scanning());
    }

    #[test]
    fn shows_the_key_in_groups() {
        let dialog = scanning();
        assert_eq!(dialog.scan().unwrap().key, "JBSW Y3DP EHPK 3PXP");
    }

    #[test]
    fn draws_the_qr_code() {
        assert!(scanning().scan().unwrap().qr.is_ok());
    }

    #[test]
    fn a_qr_that_cannot_be_drawn_says_so_and_keeps_the_key() {
        let mut dialog = typed(Flow::SetUp, "secret");
        dialog.begin();
        dialog.setup_received(&TwoFactorSetup {
            secret: "JBSWY3DPEHPK3PXP".into(),
            uri: "x".repeat(8000),
        });
        let scan = dialog.scan().unwrap();
        assert_eq!(
            (scan.qr.is_err(), scan.key.as_str()),
            (true, "JBSW Y3DP EHPK 3PXP")
        );
    }

    #[test]
    fn forgets_the_password() {
        assert_eq!(scanning().password, "");
    }

    #[test]
    fn is_not_busy_after_the_key_arrives() {
        assert!(!scanning().busy);
    }

    #[test]
    fn enabling_sends_the_code() {
        let mut dialog = scanning();
        dialog.edit_code("123 456".into());
        let call = dialog.begin().unwrap();
        assert_eq!(
            (call.request, call.reply),
            (
                ApiRequest::enable_two_factor("123456").unwrap(),
                Reply::Codes
            )
        );
    }

    #[test]
    fn refuses_a_malformed_code_with_the_reason() {
        let mut dialog = scanning();
        dialog.edit_code("12".into());
        assert_eq!(
            (dialog.begin().is_none(), dialog.error),
            (true, Some(CODE_INVALID.to_owned()))
        );
    }

    #[test]
    fn refuses_a_recovery_code_as_the_setup_code() {
        let mut dialog = scanning();
        dialog.edit_code("abcd-efgh-jk".into());
        assert!(dialog.begin().is_none());
    }

    #[test]
    fn cannot_confirm_without_a_code() {
        assert!(!scanning().can_confirm());
    }
}

mod codes_step {
    use super::*;

    fn showing(flow: Flow) -> (TwoFactorDialog, Status) {
        let mut dialog = typed(flow, "secret");
        dialog.begin();
        if flow == Flow::SetUp {
            dialog.setup_received(&setup());
            dialog.edit_code("123456".into());
            dialog.begin();
        }
        let status = dialog.codes_received(&codes());
        (dialog, status)
    }

    #[test]
    fn shows_the_codes() {
        let (dialog, _) = showing(Flow::NewCodes);
        assert_eq!(dialog.codes().unwrap(), codes().recovery_codes.as_slice());
    }

    #[test]
    fn setting_up_says_two_factor_is_on() {
        assert_eq!(showing(Flow::SetUp).1, Status::success(TWO_FACTOR_ENABLED));
    }

    #[test]
    fn new_codes_say_the_old_ones_stopped() {
        assert_eq!(
            showing(Flow::NewCodes).1,
            Status::success(RECOVERY_CODES_REPLACED)
        );
    }

    #[test]
    fn is_idle_and_cannot_be_confirmed() {
        let (dialog, _) = showing(Flow::NewCodes);
        assert_eq!((dialog.busy, dialog.can_confirm()), (false, false));
    }

    #[test]
    fn copy_text_has_one_code_per_line() {
        let (dialog, _) = showing(Flow::NewCodes);
        assert_eq!(dialog.copy_text(), "abcd-efgh-jk\nmnpq-rstu-vw");
    }

    #[test]
    fn the_file_names_the_user() {
        let (dialog, _) = showing(Flow::NewCodes);
        assert_eq!(
            dialog.file_text("austin"),
            txn_core::messages::recovery_codes_file("austin", &codes().recovery_codes)
        );
    }

    #[test]
    fn the_codes_are_not_kept_in_the_next_dialog() {
        assert!(TwoFactorDialog::new(Flow::NewCodes).codes().is_none());
    }
}

mod turned_off {
    use super::*;

    #[test]
    fn says_it_is_off() {
        assert_eq!(
            typed(Flow::TurnOff, "secret").turned_off(),
            Status::success(TWO_FACTOR_DISABLED)
        );
    }
}

mod qr_image {
    use super::*;

    fn image() -> (QrMatrix, QrImage) {
        let matrix = QrMatrix::new(URI).unwrap();
        let image = qr_image(&matrix);
        (matrix, image)
    }

    #[test]
    fn has_a_four_module_light_border_all_round() {
        let (matrix, image) = image();
        assert_eq!(image.size, matrix.width() + 8);
    }

    #[test]
    fn draws_one_square_per_dark_module() {
        let (matrix, image) = image();
        let dark = matrix.rows().flatten().filter(|&&dark| dark).count();
        assert_eq!(image.path.matches('M').count(), dark);
    }

    #[test]
    fn puts_the_first_dark_module_inside_the_border() {
        let (matrix, image) = image();
        let (x, y) = (0..matrix.width())
            .flat_map(|y| (0..matrix.width()).map(move |x| (x, y)))
            .find(|&(x, y)| matrix.is_dark(x, y))
            .unwrap();
        assert!(
            image
                .path
                .starts_with(&format!("M{} {}h1v1h-1z", x + 4, y + 4))
        );
    }
}

mod panel {
    use super::*;

    fn on(left: u32, devices: Vec<RememberedDevice>) -> TwoFactorStatus {
        TwoFactorStatus {
            enabled: true,
            recovery_codes_left: left,
            devices,
        }
    }

    #[test]
    fn the_status_line_says_on_with_the_codes_left() {
        assert_eq!(status_line(&on(8, vec![])), "On · 8 recovery codes left");
    }

    #[test]
    fn the_status_line_says_off() {
        assert_eq!(status_line(&TwoFactorStatus::default()), "Off");
    }

    #[test]
    fn a_device_row_describes_the_device() {
        let rows = device_rows(&on(8, vec![device(3, "Firefox on Windows", true)]));
        assert_eq!(
            (rows[0].id, rows[0].line.as_str()),
            (
                DeviceId(3),
                "Firefox on Windows (this device) · last used 12/16/2026 · until 1/15/2027"
            )
        );
    }

    #[test]
    fn rows_keep_the_servers_order() {
        let rows = device_rows(&on(
            8,
            vec![
                device(2, "Chrome on Mac", false),
                device(1, "txn-tui", false),
            ],
        ));
        assert_eq!(
            rows.iter()
                .map(|row| row.label.as_str())
                .collect::<Vec<_>>(),
            ["Chrome on Mac", "txn-tui"]
        );
    }

    #[test]
    fn forgetting_one_deletes_that_device() {
        let request = forget_request(DeviceId(3));
        assert_eq!(
            (request.method, request.path.as_str()),
            (Method::Delete, "/api/two-factor/devices/3")
        );
    }

    #[test]
    fn forgetting_all_deletes_the_list() {
        assert_eq!(forget_all_request().path, "/api/two-factor/devices");
    }

    #[test]
    fn forgetting_names_the_device() {
        assert_eq!(forgot_status("txn-tui"), Status::success("Forgot txn-tui"));
    }
}
