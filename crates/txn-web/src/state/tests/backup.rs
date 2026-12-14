use chrono::{TimeZone, Utc};
use txn_core::api::{DataReset, RestoreSummary};
use txn_core::messages::{
    BACK_UP_FIRST, BAD_LOGIN, NOT_A_BACKUP, RESTORE, WRONG_PASSWORD, confirm_delete_all_data,
};
use txn_core::settings::UserSettings;
use txn_core::{BackupCounts, Snapshot};

use super::*;
use crate::state::api::Method;
use crate::state::status::StatusKind;
use crate::state::tests::fixtures::{data, date};

fn sample() -> Backup {
    let created = Utc.with_ymd_and_hms(2026, 12, 14, 9, 30, 0).unwrap();
    Backup::new(created, UserSettings::default())
}

fn server_error(status: u16, message: &str) -> ApiError {
    ApiError::Server {
        status,
        message: message.into(),
    }
}

fn restore_dialog() -> PasswordDialog {
    PasswordDialog::restore(sample(), &data())
}

fn typed(mut dialog: PasswordDialog, password: &str) -> PasswordDialog {
    dialog.edit(password.to_owned());
    dialog
}

mod backup_file {
    use super::*;

    #[test]
    fn is_named_after_today() {
        let file = backup_file(&sample(), date(2026, 12, 15));
        assert_eq!(file.file_name, "txn-backup-2026-12-15.json");
    }

    #[test]
    fn holds_the_pretty_json() {
        let backup = sample();
        assert_eq!(
            backup_file(&backup, date(2026, 12, 15)).json,
            backup.to_json_pretty()
        );
    }

    #[test]
    fn message_says_what_was_saved() {
        let file = backup_file(&sample(), date(2026, 12, 15));
        assert_eq!(
            file.message,
            txn_core::messages::backed_up(&BackupCounts::default(), &file.file_name)
        );
    }
}

mod read_backup {
    use super::*;

    #[test]
    fn accepts_a_written_backup() {
        let backup = sample();
        assert_eq!(read_backup(&backup.to_json_pretty()), Ok(backup));
    }

    #[test]
    fn refuses_other_json_with_the_core_text() {
        assert_eq!(read_backup("{}"), Err(NOT_A_BACKUP.to_owned()));
    }

    #[test]
    fn refuses_text_that_is_not_json() {
        assert!(read_backup("a,b,c").is_err());
    }
}

mod dialog {
    use super::*;

    #[test]
    fn restore_prompt_compares_backup_and_current_data() {
        let backup = sample();
        let expected = txn_core::messages::confirm_restore(
            backup.created_on(),
            &backup.counts(),
            &BackupCounts::of_snapshot(&data()),
        );
        assert_eq!(restore_dialog().prompt, expected);
    }

    #[test]
    fn delete_prompt_is_the_core_text() {
        let dialog = PasswordDialog::delete_all(&data());
        assert_eq!(dialog.prompt, confirm_delete_all_data(&data()));
    }

    #[test]
    fn restore_button_says_restore() {
        assert_eq!(restore_dialog().confirm_label(), RESTORE);
    }

    #[test]
    fn only_delete_offers_back_up_first() {
        assert!(!restore_dialog().offers_backup());
        assert!(PasswordDialog::delete_all(&Snapshot::default()).offers_backup());
        assert_eq!(BACK_UP_FIRST, "Back up first");
    }

    #[test]
    fn cannot_confirm_without_a_password() {
        assert!(!restore_dialog().can_confirm());
    }

    #[test]
    fn a_blank_password_cannot_confirm() {
        assert!(!typed(restore_dialog(), "").can_confirm());
    }

    #[test]
    fn a_typed_password_can_confirm() {
        assert!(typed(restore_dialog(), "secret").can_confirm());
    }

    #[test]
    fn begin_without_a_password_sends_nothing() {
        assert!(restore_dialog().begin().is_none());
    }

    #[test]
    fn begin_restore_builds_the_restore_request() {
        let mut dialog = typed(restore_dialog(), "secret");
        let request = dialog.begin().unwrap();
        assert_eq!(request.method, Method::Post);
        assert_eq!(request.path, "/api/restore");
    }

    #[test]
    fn begin_delete_builds_the_reset_request_with_the_password() {
        let mut dialog = typed(PasswordDialog::delete_all(&data()), "secret");
        let request = dialog.begin().unwrap();
        assert_eq!(request.path, "/api/data/reset");
        assert!(request.body.unwrap().contains("secret"));
    }

    #[test]
    fn begin_marks_the_dialog_busy_and_blocks_a_second_send() {
        let mut dialog = typed(restore_dialog(), "secret");
        dialog.begin();
        assert!(dialog.busy);
        assert!(dialog.begin().is_none());
    }

    #[test]
    fn busy_dialog_cannot_confirm() {
        let mut dialog = typed(restore_dialog(), "secret");
        dialog.begin();
        assert!(!dialog.can_confirm());
    }

    #[test]
    fn typing_clears_an_error() {
        let mut dialog = typed(restore_dialog(), "bad");
        dialog.begin();
        dialog.failed(&server_error(401, BAD_LOGIN));
        dialog.edit("b".into());
        assert_eq!(dialog.error, None);
    }

    #[test]
    fn debug_hides_the_password() {
        let dialog = typed(restore_dialog(), "hunter2");
        assert!(!format!("{dialog:?}").contains("hunter2"));
    }
}

mod failed {
    use super::*;

    fn busy() -> PasswordDialog {
        let mut dialog = typed(restore_dialog(), "secret");
        dialog.begin();
        dialog
    }

    #[test]
    fn wrong_password_keeps_the_dialog_with_the_core_text() {
        let mut dialog = busy();
        let lost = dialog.failed(&server_error(401, BAD_LOGIN));
        assert!(!lost);
        assert_eq!(dialog.error.as_deref(), Some(WRONG_PASSWORD));
    }

    #[test]
    fn wrong_password_clears_the_password_and_busy() {
        let mut dialog = busy();
        dialog.failed(&server_error(401, BAD_LOGIN));
        assert_eq!((dialog.password.as_str(), dialog.busy), ("", false));
    }

    #[test]
    fn too_many_attempts_shows_the_server_text() {
        let mut dialog = busy();
        let lost = dialog.failed(&server_error(429, "Too many attempts, try later"));
        assert!(!lost);
        assert_eq!(
            dialog.error.as_deref(),
            Some("Too many attempts, try later")
        );
    }

    #[test]
    fn another_401_means_the_session_is_lost() {
        let mut dialog = busy();
        assert!(dialog.failed(&server_error(401, "Not signed in")));
    }

    #[test]
    fn other_errors_show_their_text_and_allow_a_retry() {
        let mut dialog = busy();
        let lost = dialog.failed(&ApiError::Network("offline".into()));
        assert!(!lost);
        assert_eq!(
            dialog.error.as_deref(),
            Some("could not reach the server: offline")
        );
        assert!(!dialog.busy);
    }
}

mod messages {
    use super::*;

    #[test]
    fn restored_message_reports_what_was_restored() {
        let backup = sample();
        let summary = RestoreSummary {
            deleted: DataReset::default(),
            restored: BackupCounts {
                transactions: 1_234,
                ..BackupCounts::default()
            },
        };
        let status = restored_status(&backup, &summary);
        assert_eq!(status.kind, StatusKind::Success);
        assert!(status.text.contains("1,234 transactions"));
    }
}
