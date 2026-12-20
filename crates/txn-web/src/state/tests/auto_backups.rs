use chrono::{FixedOffset, TimeZone, Utc};
use txn_core::BackupCounts;

use super::*;
use crate::state::api::Method;

fn listed(id: i64) -> AutoBackup {
    AutoBackup {
        id: AutoBackupId(id),
        // 23:30 UTC on Dec 17: already Dec 18 east of UTC.
        created_at: Utc.with_ymd_and_hms(2026, 12, 17, 23, 30, 0).unwrap(),
        counts: BackupCounts {
            transactions: 2,
            repeats: 0,
            accounts: 1,
            categories: 2,
            reconciliations: 0,
            budgets: 0,
            groups: 0,
        },
    }
}

fn utc() -> FixedOffset {
    FixedOffset::east_opt(0).unwrap()
}

fn east() -> FixedOffset {
    FixedOffset::east_opt(2 * 3600).unwrap()
}

fn loaded(ids: &[i64]) -> AutoBackupDialog {
    let mut dialog = AutoBackupDialog::loading();
    dialog.loaded(ids.iter().copied().map(listed).collect());
    dialog
}

fn server_error(status: u16) -> ApiError {
    ApiError::Server {
        status,
        message: "nope".into(),
    }
}

#[test]
fn list_request_gets_the_list() {
    assert_eq!(list_request().method, Method::Get);
    assert_eq!(list_request().path, "/api/backups/automatic");
}

#[test]
fn is_loading_until_the_list_arrives() {
    let dialog = AutoBackupDialog::loading();
    assert!(dialog.is_loading());
    assert!(!loaded(&[]).is_loading());
}

#[test]
fn rows_use_the_core_line_at_the_offset() {
    let rows = loaded(&[3]).rows(east());
    assert_eq!(
        rows,
        [AutoBackupRow {
            id: AutoBackupId(3),
            line: "12/18/2026 · 2 transactions, 0 repeats, 1 account and 2 categories".into(),
        }]
    );
}

#[test]
fn empty_note_only_once_loaded_and_empty() {
    assert_eq!(AutoBackupDialog::loading().empty_note(), None);
    assert_eq!(loaded(&[]).empty_note(), Some(NO_AUTO_BACKUPS));
    assert_eq!(loaded(&[1]).empty_note(), None);
}

#[test]
fn begin_fetches_the_backup_once() {
    let mut dialog = loaded(&[1, 2]);
    let request = dialog.begin(AutoBackupId(2), AutoBackupAction::Restore);
    assert_eq!(
        request.map(|r| r.path),
        Some("/api/backups/automatic/2".to_owned())
    );
    assert_eq!(
        dialog.begin(AutoBackupId(1), AutoBackupAction::Download),
        None
    );
    assert_eq!(
        dialog.busy,
        Some((AutoBackupId(2), AutoBackupAction::Restore))
    );
}

#[test]
fn begin_ignores_an_unlisted_backup() {
    let mut dialog = loaded(&[1]);
    assert_eq!(
        dialog.begin(AutoBackupId(9), AutoBackupAction::Download),
        None
    );
}

#[test]
fn a_missing_backup_leaves_the_list() {
    let mut dialog = loaded(&[1, 2]);
    dialog.begin(AutoBackupId(1), AutoBackupAction::Download);
    let lost = dialog.failed(&server_error(404));
    assert!(!lost);
    assert_eq!(dialog.rows(utc()).len(), 1);
    assert_eq!(dialog.busy, None);
    assert_eq!(dialog.error.as_deref(), Some("nope"));
}

#[test]
fn a_401_is_a_lost_session() {
    let mut dialog = loaded(&[1]);
    dialog.begin(AutoBackupId(1), AutoBackupAction::Download);
    assert!(dialog.failed(&server_error(401)));
}

#[test]
fn download_is_named_after_its_local_date() {
    let backup = Backup::from_json(
        r#"{"format":"txn-backup","version":1,"created_at":"2026-12-17T23:30:00Z","settings":{},"categories":[],"accounts":[],"repeats":[],"transactions":[],"reconciliations":[]}"#,
    )
    .unwrap();
    let file = download_file(&backup, &listed(1), east());
    assert_eq!(
        (file.file_name.as_str(), file.message.as_str()),
        (
            "txn-backup-2026-12-18.json",
            "Saved the automatic backup from 12/18/2026 to \"txn-backup-2026-12-18.json\""
        )
    );
}
