use chrono::{FixedOffset, TimeZone, Utc};
use txn_core::undo::UndoKind;

use super::*;
use crate::state::api::Method;

fn now() -> DateTime<FixedOffset> {
    Utc.with_ymd_and_hms(2026, 12, 14, 18, 0, 0)
        .unwrap()
        .fixed_offset()
}

fn point(id: i64, label: &str, since: u64) -> UndoPoint {
    UndoPoint {
        id: UndoId(id),
        kind: UndoKind::MergeAccounts,
        label: label.into(),
        created_at: Utc.with_ymd_and_hms(2026, 12, 14, 15, 42, 0).unwrap(),
        changes_since: since,
    }
}

fn loaded() -> UndoDialog {
    let mut dialog = UndoDialog::loading();
    dialog.loaded(vec![point(2, "Second", 1), point(1, "First", 0)]);
    dialog
}

fn server_error(status: u16) -> ApiError {
    ApiError::Server {
        status,
        message: "gone".into(),
    }
}

#[test]
fn opens_loading() {
    assert!(UndoDialog::loading().is_loading());
}

#[test]
fn list_request_is_a_get() {
    let request = list_request();
    assert_eq!(
        (request.method, request.path.as_str()),
        (Method::Get, "/api/undo")
    );
}

#[test]
fn rows_keep_the_order_with_time_and_changes_since() {
    let rows = loaded().rows(now());
    assert_eq!(
        rows,
        vec![
            UndoRow {
                id: UndoId(2),
                label: "Second".into(),
                time: "3:42 PM".into(),
                since: Some("1 change since".into()),
            },
            UndoRow {
                id: UndoId(1),
                label: "First".into(),
                time: "3:42 PM".into(),
                since: None,
            },
        ]
    );
}

#[test]
fn empty_list_says_nothing_to_undo() {
    let mut dialog = UndoDialog::loading();
    dialog.loaded(Vec::new());
    assert_eq!(dialog.empty_note(), Some("Nothing to undo"));
}

#[test]
fn loading_list_has_no_empty_note() {
    assert_eq!(UndoDialog::loading().empty_note(), None);
}

#[test]
fn choosing_asks_the_core_question() {
    let mut dialog = loaded();
    dialog.choose(UndoId(2));
    assert_eq!(
        dialog.confirm_text(now()),
        Some(messages::confirm_undo(&point(2, "Second", 1), now()))
    );
}

#[test]
fn back_returns_to_the_list() {
    let mut dialog = loaded();
    dialog.choose(UndoId(2));
    dialog.back();
    assert_eq!(dialog.chosen, None);
}

#[test]
fn begin_posts_the_chosen_point_and_goes_busy() {
    let mut dialog = loaded();
    dialog.choose(UndoId(1));
    let request = dialog.begin().unwrap();
    assert_eq!(
        (request.method, request.path.as_str(), dialog.busy),
        (Method::Post, "/api/undo/1", true)
    );
}

#[test]
fn begin_needs_a_choice() {
    assert!(loaded().begin().is_none());
}

#[test]
fn begin_twice_sends_once() {
    let mut dialog = loaded();
    dialog.choose(UndoId(1));
    dialog.begin();
    assert!(dialog.begin().is_none());
}

#[test]
fn a_gone_point_leaves_the_list() {
    let mut dialog = loaded();
    dialog.choose(UndoId(2));
    dialog.begin();
    let lost = dialog.failed(&server_error(404));
    assert_eq!(
        (lost, dialog.chosen.is_none(), dialog.rows(now()).len()),
        (false, true, 1)
    );
}

#[test]
fn other_errors_keep_the_choice_and_show_the_text() {
    let mut dialog = loaded();
    dialog.choose(UndoId(2));
    dialog.begin();
    dialog.failed(&server_error(500));
    assert_eq!(
        (dialog.busy, dialog.chosen.is_some(), dialog.error.is_some()),
        (false, true, true)
    );
}

#[test]
fn unauthorized_is_a_lost_session() {
    let mut dialog = loaded();
    dialog.choose(UndoId(2));
    dialog.begin();
    assert!(dialog.failed(&server_error(401)));
}

#[test]
fn undone_status_names_the_change() {
    let summary = UndoSummary {
        point: point(1, "Merged \"A\" into \"B\"", 0),
        restored: txn_core::BackupCounts::default(),
    };
    assert_eq!(
        undone_status(&summary).text,
        "Undid \"Merged \"A\" into \"B\"\""
    );
}
