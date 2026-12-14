//! Undo for bulk changes: before each one the server saves the user's data
//! as a [`Backup`](crate::backup::Backup) (a *restore point*), and undoing
//! puts it back exactly.
//!
//! Undoing a point also undoes every change made after it (the confirmation,
//! [`messages::confirm_undo`](crate::messages::confirm_undo), says how many)
//! and removes that point and every newer one; older points stay, so the user
//! can undo again. The newest [`UNDO_POINTS_KEPT`] points per user are kept.
//! Restoring a backup and Delete all data remove every point. The user's
//! settings are never changed by an undo.
//!
//! Pure types (no database), shared by the server and every app.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::backup::BackupCounts;
pub use crate::model::UndoId;

/// How many restore points are kept per user; older ones are deleted when a
/// new one is taken.
pub const UNDO_POINTS_KEPT: usize = 10;

/// What kind of bulk change a restore point was taken before. Serialised as
/// its [`key`](UndoKind::key), which is also what the database stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UndoKind {
    /// Merging an account into another (renaming it to an existing name).
    MergeAccounts,
    /// Rename accounts by pattern.
    RenameAccounts,
    /// Rename descriptions (`PUT /transactions/bulk`).
    RenameDescriptions,
    /// The edit dialog's "Also apply to N other transactions".
    EditMatching,
    /// Deleting a category.
    DeleteCategory,
    /// Editing a repeat.
    EditRepeat,
    /// Deleting a repeat.
    DeleteRepeat,
    /// Importing transactions.
    Import,
    /// A kind this version doesn't know (written by a newer server).
    #[serde(other)]
    Other,
}

impl UndoKind {
    /// Every known kind.
    pub const ALL: [Self; 8] = [
        Self::MergeAccounts,
        Self::RenameAccounts,
        Self::RenameDescriptions,
        Self::EditMatching,
        Self::DeleteCategory,
        Self::EditRepeat,
        Self::DeleteRepeat,
        Self::Import,
    ];

    /// The stored key, e.g. `"merge_accounts"`.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::MergeAccounts => "merge_accounts",
            Self::RenameAccounts => "rename_accounts",
            Self::RenameDescriptions => "rename_descriptions",
            Self::EditMatching => "edit_matching",
            Self::DeleteCategory => "delete_category",
            Self::EditRepeat => "edit_repeat",
            Self::DeleteRepeat => "delete_repeat",
            Self::Import => "import",
            Self::Other => "other",
        }
    }

    /// The kind stored as `key`; [`UndoKind::Other`] for an unknown key.
    #[must_use]
    pub fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|kind| kind.key() == key)
            .unwrap_or(Self::Other)
    }
}

/// A restore point, as listed by `GET /api/undo` (newest first).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoPoint {
    /// Its id, for `POST /api/undo/{id}`.
    pub id: UndoId,
    /// What kind of change it was taken before.
    pub kind: UndoKind,
    /// What was done, e.g. `Merged "Ally 2" into "Ally"` (from
    /// [`messages`](crate::messages)).
    pub label: String,
    /// When the change was made (UTC).
    pub created_at: DateTime<Utc>,
    /// Changes to the user's data made after this one (not counting the
    /// change itself); undoing this point undoes them too.
    pub changes_since: u64,
}

/// Response to `POST /api/undo/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoSummary {
    /// The point that was undone, as it was just before
    /// ([`messages::undone`](crate::messages::undone)).
    pub point: UndoPoint,
    /// What the user's data holds now.
    pub restored: BackupCounts,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip() {
        for kind in UndoKind::ALL {
            assert_eq!(UndoKind::from_key(kind.key()), kind);
        }
    }

    #[test]
    fn unknown_key_is_other() {
        assert_eq!(UndoKind::from_key("time_travel"), UndoKind::Other);
    }

    #[test]
    fn serde_uses_the_key() {
        assert_eq!(
            serde_json::to_string(&UndoKind::MergeAccounts).unwrap(),
            "\"merge_accounts\""
        );
    }

    #[test]
    fn serde_reads_an_unknown_kind_as_other() {
        let kind: UndoKind = serde_json::from_str("\"time_travel\"").unwrap();
        assert_eq!(kind, UndoKind::Other);
    }
}
