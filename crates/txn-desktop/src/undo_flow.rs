//! Window-free pieces of Settings → Your data → Undo…: the rows of the list
//! and the confirmation text.

use chrono::{DateTime, FixedOffset, Local};
use txn_core::messages::{changes_since, confirm_undo, undo_time};
use txn_core::undo::{UndoId, UndoPoint};

/// The current time in the user's time zone, for the texts that say "today".
pub fn now() -> DateTime<FixedOffset> {
    Local::now().fixed_offset()
}

/// One line of the undo list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoRow {
    /// The restore point it undoes.
    pub id: UndoId,
    /// What was done.
    pub label: String,
    /// When, e.g. `3:42 PM`.
    pub time: String,
    /// `2 changes since`, when later changes would be undone too.
    pub changes_since: Option<String>,
}

/// The list's rows, in the order given (newest first from the server).
pub fn rows(points: &[UndoPoint], now: DateTime<FixedOffset>) -> Vec<UndoRow> {
    points
        .iter()
        .map(|point| UndoRow {
            id: point.id,
            label: point.label.clone(),
            time: undo_time(point, now),
            changes_since: changes_since(point),
        })
        .collect()
}

/// The confirmation shown after choosing `id`; `None` if the list has no such
/// point any more.
pub fn confirmation(
    points: &[UndoPoint],
    id: UndoId,
    now: DateTime<FixedOffset>,
) -> Option<String> {
    points
        .iter()
        .find(|point| point.id == id)
        .map(|point| confirm_undo(point, now))
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};
    use txn_core::undo::UndoKind;

    use super::*;

    fn point(id: i64, label: &str, changes_since: u64) -> UndoPoint {
        UndoPoint {
            id: UndoId(id),
            kind: UndoKind::MergeAccounts,
            label: label.into(),
            created_at: Utc.with_ymd_and_hms(2026, 12, 12, 14, 5, 0).unwrap(),
            changes_since,
        }
    }

    fn now() -> DateTime<FixedOffset> {
        Utc.with_ymd_and_hms(2026, 12, 14, 12, 0, 0)
            .unwrap()
            .fixed_offset()
    }

    #[test]
    fn rows_keep_the_servers_order() {
        let points = [point(2, "Second", 0), point(1, "First", 0)];
        let ids: Vec<_> = rows(&points, now()).iter().map(|row| row.id).collect();
        assert_eq!(ids, [UndoId(2), UndoId(1)]);
    }

    #[test]
    fn a_row_shows_label_time_and_later_changes() {
        let rows = rows(&[point(1, "Merged \"A\" into \"B\"", 2)], now());
        assert_eq!(
            rows,
            [UndoRow {
                id: UndoId(1),
                label: "Merged \"A\" into \"B\"".into(),
                time: "12/12/2026 2:05 PM".into(),
                changes_since: Some("2 changes since".into()),
            }]
        );
    }

    #[test]
    fn a_row_without_later_changes_says_nothing_about_them() {
        assert_eq!(rows(&[point(1, "X", 0)], now())[0].changes_since, None);
    }

    #[test]
    fn the_confirmation_names_the_point() {
        let text = confirmation(&[point(1, "X", 1)], UndoId(1), now()).unwrap();
        assert!(
            text.starts_with("Undo \"X\" from 12/12/2026 2:05 PM?"),
            "{text}"
        );
    }

    #[test]
    fn no_confirmation_for_a_missing_point() {
        assert_eq!(confirmation(&[point(1, "X", 0)], UndoId(9), now()), None);
    }
}
