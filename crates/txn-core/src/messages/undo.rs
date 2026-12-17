//! Messages and labels for the undo history.

use std::fmt::Write as _;

use super::plural;

use chrono::{DateTime, FixedOffset};

use crate::dates::format_date;
use crate::undo::UndoPoint;

// ---- undo -----------------------------------------------------------------

/// Settings → Your data item that lists the restore points.
pub const UNDO_BUTTON: &str = "Undo…";

/// Title of the undo list and its confirm button.
pub const UNDO: &str = "Undo";

/// The undo list when there are no restore points.
pub const NO_UNDO: &str = "Nothing to undo";

/// Where to reverse a bulk change; [`with_undo_hint`] appends it to the
/// change's status line.
pub const UNDO_HINT: &str = "Settings → Undo to reverse";

/// `status` after an undoable bulk change, with [`UNDO_HINT`]:
/// `Merged "Ally 2" into "Ally" (Settings → Undo to reverse)`.
#[must_use]
pub fn with_undo_hint(status: &str) -> String {
    format!("{status} ({UNDO_HINT})")
}

/// When a restore point was taken, in the user's time zone (`now`'s
/// offset): `3:42 PM` today, `12/12/2026 3:42 PM` on another day.
#[must_use]
pub fn undo_time(point: &UndoPoint, now: DateTime<FixedOffset>) -> String {
    let local = point.created_at.with_timezone(now.offset());
    let time = local.format("%-I:%M %p").to_string();
    if local.date_naive() == now.date_naive() {
        time
    } else {
        format!("{} {time}", format_date(local.date_naive()))
    }
}

/// `3 changes since` for an undo list row; `None` when nothing changed
/// after the point.
#[must_use]
pub fn changes_since(point: &UndoPoint) -> Option<String> {
    (point.changes_since > 0).then(|| {
        let count = usize::try_from(point.changes_since).unwrap_or(usize::MAX);
        format!("{} since", plural(count, "change"))
    })
}

/// The undo confirmation: `Undo "Merged "Ally 2" into "Ally"" from 3:42 PM?
/// Your data goes back to how it was before it. 3 changes made since will
/// also be undone.` (the last sentence only when there were any). `now`
/// gives the user's time zone, as for [`undo_time`].
#[must_use]
pub fn confirm_undo(point: &UndoPoint, now: DateTime<FixedOffset>) -> String {
    let mut text = format!(
        "Undo \"{}\" from {}? Your data goes back to how it was before it.",
        point.label,
        undo_time(point, now)
    );
    if point.changes_since > 0 {
        let count = usize::try_from(point.changes_since).unwrap_or(usize::MAX);
        let _ = write!(
            text,
            " {} made since will also be undone.",
            plural(count, "change")
        );
    }
    text
}

/// Status after undoing: `Undid "Merged "Ally 2" into "Ally""`.
#[must_use]
pub fn undone(point: &UndoPoint) -> String {
    format!("Undid \"{}\"", point.label)
}

/// Restore point label of a merge: `Merged "Ally 2" into "Ally"`.
#[must_use]
pub fn undo_label_merge(from: &str, into: &str) -> String {
    format!("Merged \"{}\" into \"{}\"", from.trim(), into.trim())
}

/// Restore point label of Rename accounts: `Renamed 3 accounts to "Amazon"`.
#[must_use]
pub fn undo_label_rename_accounts(count: usize, name: &str) -> String {
    format!(
        "Renamed {} to \"{}\"",
        plural(count, "account"),
        name.trim()
    )
}

/// Restore point label of Rename descriptions: `Renamed 14 descriptions to
/// "Spotify"`.
#[must_use]
pub fn undo_label_rename_descriptions(count: usize, description: &str) -> String {
    format!(
        "Renamed {} to \"{}\"",
        plural(count, "description"),
        description.trim()
    )
}

/// Restore point label of a bulk edit that doesn't change descriptions:
/// `Changed 12 transactions`.
#[must_use]
pub fn undo_label_bulk_edit(count: usize) -> String {
    format!("Changed {}", plural(count, "transaction"))
}

/// Restore point label of an edit applied to matching transactions:
/// `Changed 12 transactions like "RENT"` (`count` includes the edited one).
#[must_use]
pub fn undo_label_edit_matching(count: usize, memo: &str) -> String {
    format!(
        "Changed {} like \"{}\"",
        plural(count, "transaction"),
        memo.trim()
    )
}

/// Restore point label of deleting a category: `Deleted category "Gas"`.
#[must_use]
pub fn undo_label_delete_category(name: &str) -> String {
    format!("Deleted category \"{}\"", name.trim())
}

/// Restore point label of editing a repeat: `Edited repeat "Rent"`.
#[must_use]
pub fn undo_label_edit_repeat(memo: &str) -> String {
    format!("Edited repeat \"{}\"", memo.trim())
}

/// Restore point label of deleting a repeat: `Deleted repeat "Rent"`.
#[must_use]
pub fn undo_label_delete_repeat(memo: &str) -> String {
    format!("Deleted repeat \"{}\"", memo.trim())
}

/// Restore point label of an import: `Imported 120 transactions from
/// "bank.csv"` (only the file name of a path), or `Imported 120
/// transactions` without a file name.
#[must_use]
pub fn undo_label_import(count: usize, file_name: Option<&str>) -> String {
    let imported = format!("Imported {}", plural(count, "transaction"));
    let name = file_name
        .map(|path| path.rsplit(['/', '\\']).next().unwrap_or(path).trim())
        .filter(|name| !name.is_empty());
    match name {
        Some(name) => format!("{imported} from \"{name}\""),
        None => imported,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::undo::{UndoId, UndoKind};
    use chrono::{TimeZone, Utc};

    /// 3:42 PM on 12/14/2026 in UTC-5.
    fn now() -> DateTime<FixedOffset> {
        FixedOffset::west_opt(5 * 3600)
            .unwrap()
            .with_ymd_and_hms(2026, 12, 14, 18, 0, 0)
            .unwrap()
    }

    fn point(changes_since: u64) -> UndoPoint {
        UndoPoint {
            id: UndoId(1),
            kind: UndoKind::MergeAccounts,
            label: undo_label_merge("Ally 2", "Ally"),
            // 3:42 PM in UTC-5.
            created_at: Utc.with_ymd_and_hms(2026, 12, 14, 20, 42, 0).unwrap(),
            changes_since,
        }
    }

    #[test]
    fn time_today_is_only_the_time() {
        assert_eq!(undo_time(&point(0), now()), "3:42 PM");
    }

    #[test]
    fn time_on_another_day_has_the_date() {
        let mut point = point(0);
        point.created_at = Utc.with_ymd_and_hms(2026, 12, 12, 14, 5, 0).unwrap();
        assert_eq!(undo_time(&point, now()), "12/12/2026 9:05 AM");
    }

    #[test]
    fn confirm_without_later_changes() {
        assert_eq!(
            confirm_undo(&point(0), now()),
            "Undo \"Merged \"Ally 2\" into \"Ally\"\" from 3:42 PM? Your data goes back to \
             how it was before it."
        );
    }

    #[test]
    fn confirm_counts_later_changes() {
        assert_eq!(
            confirm_undo(&point(3), now()),
            "Undo \"Merged \"Ally 2\" into \"Ally\"\" from 3:42 PM? Your data goes back to \
             how it was before it. 3 changes made since will also be undone."
        );
    }

    #[test]
    fn confirm_one_later_change_is_singular() {
        assert!(
            confirm_undo(&point(1), now()).ends_with(" 1 change made since will also be undone.")
        );
    }

    #[test]
    fn changes_since_row_text() {
        assert_eq!(changes_since(&point(0)), None);
        assert_eq!(changes_since(&point(2)).as_deref(), Some("2 changes since"));
    }

    #[test]
    fn undone_names_the_label() {
        assert_eq!(
            undone(&point(0)),
            "Undid \"Merged \"Ally 2\" into \"Ally\"\""
        );
    }

    #[test]
    fn hint_is_appended() {
        assert_eq!(
            with_undo_hint("Merged \"Ally 2\" into \"Ally\""),
            "Merged \"Ally 2\" into \"Ally\" (Settings → Undo to reverse)"
        );
    }

    #[test]
    fn labels() {
        assert_eq!(
            undo_label_rename_accounts(3, "Amazon"),
            "Renamed 3 accounts to \"Amazon\""
        );
        assert_eq!(
            undo_label_rename_descriptions(14, "Spotify"),
            "Renamed 14 descriptions to \"Spotify\""
        );
        assert_eq!(
            undo_label_edit_matching(12, "RENT"),
            "Changed 12 transactions like \"RENT\""
        );
        assert_eq!(undo_label_bulk_edit(2), "Changed 2 transactions");
        assert_eq!(
            undo_label_delete_category("Gas"),
            "Deleted category \"Gas\""
        );
        assert_eq!(undo_label_edit_repeat("Rent"), "Edited repeat \"Rent\"");
        assert_eq!(undo_label_delete_repeat("Rent"), "Deleted repeat \"Rent\"");
    }

    #[test]
    fn import_label_uses_the_file_name_of_a_path() {
        assert_eq!(
            undo_label_import(120, Some("C:\\Users\\me\\bank.csv")),
            "Imported 120 transactions from \"bank.csv\""
        );
    }

    #[test]
    fn import_label_without_a_file_name() {
        assert_eq!(undo_label_import(1, None), "Imported 1 transaction");
        assert_eq!(undo_label_import(2, Some(" ")), "Imported 2 transactions");
    }
}
