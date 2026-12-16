//! JSON request/response bodies shared by the API server and the web client.
//!
//! Routes (all under `/api`); [`request`] builds a request for each one:
//!
//! | Method & path | Body | Response |
//! |---|---|---|
//! | `POST /session` | [`Credentials`](crate::signin::Credentials) | [`SessionResponse`], also sets the [`SESSION_COOKIE`] |
//! | `DELETE /session` | | 204, deletes the session and clears the cookie |
//! | `GET /settings` | | [`SettingsResponse`] (the settings' fields plus `settings_version`) |
//! | `PUT /settings` | [`UserSettings`](crate::settings::UserSettings) | 204; moves the settings version |
//! | `GET /version` | | [`Versions`] (`data`, `settings`) |
//! | `PUT /password` | [`PasswordChange`] | 204; other sessions of the user are signed out |
//! | `GET /snapshot` | | [`Snapshot`](crate::Snapshot) (with the `data_version` it reflects) |
//! | `GET/POST /categories`, `PUT /categories/{id}` | [`NameRequest`] | `Category` |
//! | `DELETE /categories/{id}` | | [`DeleteCategoryResponse`] |
//! | `PUT /categories/{id}/budget` | [`BudgetChange`] | [`BudgetSaved`] (`budget` is `null` after a removal) |
//! | `GET /accounts`, `PATCH /accounts/{id}` | [`AccountUpdate`] | `Account` |
//! | `PATCH /accounts` | [`TrackAll`](crate::accounts::TrackAll) | [`TrackedResponse`] |
//! | `POST /accounts/rename` | [`RenameAccounts`](crate::accounts::RenameAccounts) | [`AccountsRenamed`](crate::accounts::AccountsRenamed) |
//! | `POST /accounts/{id}/merge` | [`MergeRequest`] | [`AccountMerge`](crate::accounts::AccountMerge) |
//! | `POST /accounts/{id}/reconcile` | [`ReconcileRequest`] | [`ReconcileResponse`] |
//! | `GET/POST /transactions`, `PUT/DELETE /transactions/{id}` | `TransactionDraft` | `Transaction` |
//! | `PUT /transactions/bulk` | [`BulkEdit`](crate::bulk::BulkEdit) | [`BulkEdited`](crate::bulk::BulkEdited) |
//! | `PUT /transactions/{id}/matching` | [`UpdateWithMatching`](crate::bulk::UpdateWithMatching) (with a [`BulkScope`](crate::bulk::BulkScope), default `all`) | [`UpdatedWithMatching`](crate::bulk::UpdatedWithMatching) |
//! | `POST /transactions/import` | [`ImportBatch`](crate::import::ImportBatch) | [`ImportResponse`] |
//! | `POST /repeats`, `PUT /repeats/{id}` | `RepeatDraft` | [`RepeatSaved`] (201 for `POST`) |
//! | `DELETE /repeats/{id}` | | [`RepeatDeleted`] |
//! | `POST /data/reset` | [`ResetRequest`] | [`DataReset`] |
//! | `GET /backup` | | [`Backup`](crate::backup::Backup) |
//! | `POST /restore` | [`RestoreRequest`] (up to 64 MB) | [`RestoreSummary`] |
//! | `GET /undo` | | `Vec<`[`UndoPoint`](crate::undo::UndoPoint)`>`, newest first |
//! | `POST /undo/{id}` | | [`UndoSummary`](crate::undo::UndoSummary) |
//!
//! `GET /version` is the cheap call apps poll every 30 seconds
//! ([`sync`](crate::sync)): one row read, no snapshot and no repeat top-up.
//! `data` moves with every change to the user's data (not settings and not
//! the top-up); `settings` moves with every `PUT /settings` and every
//! `POST /restore`. `GET /snapshot` carries the `data_version` read before
//! loading, and `GET /settings` the `settings_version` read with the
//! settings, so a change racing a load makes the next poll reload again
//! rather than be missed. Both default to 0 when absent (older servers).
//!
//! `GET /snapshot` first tops up every repeat's transactions to 12 months
//! after the server's today ([`horizon`](crate::schedule::horizon)).
//! `POST /repeats` saves the repeat and its transactions from its start
//! through the horizon (or its end). `PUT /repeats/{id}` replaces its
//! transactions after today that weren't edited on their own; past ones stay.
//! `DELETE /repeats/{id}` deletes those same upcoming transactions and the
//! repeat; past and edited ones stay as ordinary transactions. Another
//! user's repeat id answers 404.
//!
//! `POST /accounts/{id}/reconcile` marks the listed transactions cleared on
//! that account's side, then checks the account's cleared balance as of the
//! statement date equals the statement balance and saves the
//! reconciliation, all in one database transaction. Another user's account
//! answers 404; a transaction that isn't the user's or isn't on the account,
//! or a balance that doesn't match, answers 422 and changes nothing.
//!
//! `POST /data/reset` and `POST /restore` ask for the user's password
//! again, checked like `PUT /password`: while too many wrong passwords lock
//! the user or address they answer 429 before checking it, and a wrong one
//! answers 401 [`BAD_LOGIN`](crate::messages::BAD_LOGIN) (the session stays
//! signed in; apps show [`WRONG_PASSWORD`](crate::messages::WRONG_PASSWORD)).
//! `POST /restore` validates the backup (422 with the message), then in one
//! database transaction deletes everything `POST /data/reset` deletes,
//! replaces the settings and loads the backup: on any failure nothing
//! changes.
//!
//! Undo ([`undo`](crate::undo)): the bulk changes (`POST /accounts/{id}/merge`,
//! `POST /accounts/rename`, `PUT /transactions/bulk` and
//! `PUT /transactions/{id}/matching` when they list any transactions,
//! `DELETE /categories/{id}`, `PUT` and `DELETE /repeats/{id}`, and a
//! non-empty `POST /transactions/import`, whose [`ImportBatch`](crate::import::ImportBatch)
//! may carry a `file_name` for the label) each save a restore point in the
//! same database transaction as the change; a failed change saves none.
//! `POST /undo/{id}` puts the data back as it was before that change, in
//! one database transaction, undoing every change made since too but
//! keeping the settings; it deletes that point and every newer one (another
//! user's point answers 404). It needs no password: the app asks for a
//! confirmation ([`confirm_undo`](crate::messages::confirm_undo)). The
//! newest 10 points are kept; `POST /restore` and `POST /data/reset` delete
//! them all.
//!
//! `PUT /categories/{id}/budget` sets or removes one entry of the
//! category's monthly budget ([`budgets`](crate::budgets)): an `amount`
//! (zero or more; 0 = no budget from that month on) saves the entry for
//! `from_month` (any day of it counts as the month), replacing one for the
//! same month; `amount: null` deletes the entry for exactly that month (404
//! when there is none). Another user's category answers 404; "Start", or
//! a negative amount, answers 422. It is not an undoable bulk change.
//!
//! `PUT /transactions/{id}/matching` with scope `this_and_later` copies only
//! to listed transactions dated on or after the edited one's date as saved,
//! amount included; with `all` (or no scope) it never copies the amount.
//!
//! Every route except `POST /session` needs a session: the token from
//! [`SessionResponse`] sent as `Authorization: Bearer <token>` (terminal and
//! desktop) or the [`SESSION_COOKIE`] (web). A missing, unknown or expired
//! session answers 401 with [`NOT_SIGNED_IN`](crate::messages::NOT_SIGNED_IN)
//! and the app goes back to the sign-in page. A wrong username or password
//! (signing in, the current password in `PUT /password`, or the password in
//! `POST /data/reset` and `POST /restore`) answers 401 with
//! [`BAD_LOGIN`](crate::messages::BAD_LOGIN). Every user sees only their own
//! data.
//!
//! Errors use [`ErrorResponse`].

pub mod request;

use std::fmt;

use serde::{Deserialize, Serialize};

use chrono::NaiveDate;

use crate::backup::{Backup, BackupCounts};
use crate::model::{AccountId, Budget, Reconciliation, Repeat, TransactionId};
use crate::money::Money;
use crate::settings::UserSettings;

/// Name of the `HttpOnly` cookie that carries the web session token.
pub const SESSION_COOKIE: &str = "txn_session";

/// Response to signing in (`POST /session`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionResponse {
    /// Session token for `Authorization: Bearer <token>`.
    pub token: String,
    /// The signed-in user's name as stored.
    pub username: String,
}

impl fmt::Debug for SessionResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionResponse")
            .field("token", &"***")
            .field("username", &self.username)
            .finish()
    }
}

/// Body of `PUT /password`: the current password and the new one. `Debug`
/// hides both.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasswordChange {
    /// The password the user signs in with now.
    pub current: String,
    /// The new password.
    pub new: String,
}

impl fmt::Debug for PasswordChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasswordChange")
            .field("current", &"***")
            .field("new", &"***")
            .finish()
    }
}

/// Body for creating or renaming a category.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NameRequest {
    /// New name.
    pub name: String,
}

/// Response to deleting a category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteCategoryResponse {
    /// Transactions moved to "Other".
    pub moved: u64,
}

/// Partial update of an account; unset fields are left unchanged.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountUpdate {
    /// New name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// New tracked flag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracked: Option<bool>,
}

/// Body for merging an account into another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeRequest {
    /// The account that remains.
    pub into: AccountId,
}

/// Response to Track All / Untrack All.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackedResponse {
    /// Accounts changed.
    pub changed: u64,
}

/// Response to creating or editing a repeat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepeatSaved {
    /// The repeat as saved.
    pub repeat: Repeat,
    /// Transactions generated for it now.
    pub created: usize,
}

/// Response to deleting a repeat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepeatDeleted {
    /// Upcoming transactions deleted with it.
    pub removed: usize,
}

/// Body of `POST /accounts/{id}/reconcile`: the transactions to mark
/// cleared on the account and the statement they should match.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconcileRequest {
    /// Closing date of the statement.
    pub statement_date: NaiveDate,
    /// Closing balance, signed as the app shows balances.
    pub balance: Money,
    /// Transactions to mark cleared on the account's side.
    pub transactions: Vec<TransactionId>,
}

/// Response to reconciling an account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconcileResponse {
    /// The saved reconciliation.
    pub reconciliation: Reconciliation,
    /// Transactions marked cleared.
    pub cleared: usize,
}

/// Body of `PUT /categories/{id}/budget`: one change to the category's
/// monthly budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetChange {
    /// The month the entry starts (any day of it; saved as the 1st).
    pub from_month: NaiveDate,
    /// The monthly amount from that month on (0 = no budget from then on),
    /// or `None` to delete the entry for exactly that month.
    #[serde(default)]
    pub amount: Option<Money>,
}

/// Response to `PUT /categories/{id}/budget`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetSaved {
    /// The entry as saved, or `None` when the change removed one.
    pub budget: Option<Budget>,
}

/// Response to importing transactions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportResponse {
    /// Transactions saved.
    pub imported: usize,
}

/// Response to deleting all data (Settings → Reset): how many rows of each
/// kind were removed. The built-in "Other" and "Start" categories are kept
/// and not counted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataReset {
    /// Transactions removed.
    pub transactions: u64,
    /// Accounts removed.
    pub accounts: u64,
    /// User categories removed.
    pub categories: u64,
}

/// Body of `POST /data/reset`: the user's password, asked again because
/// deleting everything can't be undone. `Debug` hides it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResetRequest {
    /// The password the user signs in with.
    pub password: String,
}

impl fmt::Debug for ResetRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResetRequest")
            .field("password", &"***")
            .finish()
    }
}

/// Body of `POST /restore`: the user's password and the backup that
/// replaces all their data. `Debug` hides the password and shows only the
/// backup's counts.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreRequest {
    /// The password the user signs in with.
    pub password: String,
    /// What to restore.
    pub backup: Backup,
}

impl fmt::Debug for RestoreRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RestoreRequest")
            .field("password", &"***")
            .field("backup", &self.backup.counts())
            .finish()
    }
}

/// Response to restoring a backup.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreSummary {
    /// What was deleted first.
    pub deleted: DataReset,
    /// What the backup held and is now saved
    /// ([`Backup::counts`](crate::backup::Backup::counts)).
    pub restored: BackupCounts,
}

/// Response to `GET /version`: the user's change counters. Apps poll it
/// (see [`sync`](crate::sync)) and reload only what changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Versions {
    /// Moves with every change to the user's data (not settings, and not
    /// the server topping up repeats); [`Snapshot::data_version`](crate::Snapshot::data_version)
    /// is the one a snapshot reflects.
    pub data: u64,
    /// Moves with every save of the user's settings (and a restore);
    /// [`SettingsResponse::settings_version`] is the one a settings load
    /// reflects.
    pub settings: u64,
}

/// Response to `GET /settings`: the settings, plus the version they
/// reflect. In JSON the settings' fields sit at the top level next to
/// `settings_version`, so a client that reads plain
/// [`UserSettings`] ignores the version, and a response without one (an
/// older server) reads as version 0.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsResponse {
    /// The user's settings.
    #[serde(flatten)]
    pub settings: UserSettings,
    /// The [`Versions::settings`] these settings were read at.
    #[serde(default)]
    pub settings_version: u64,
}

/// Body of every error response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorResponse {
    /// Human-readable message, shown in the status line.
    pub error: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_update_omits_unset_fields() {
        let json = serde_json::to_string(&AccountUpdate {
            tracked: Some(false),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(json, r#"{"tracked":false}"#);
    }

    #[test]
    fn debug_hides_passwords_and_tokens() {
        let text = format!(
            "{:?} {:?}",
            PasswordChange {
                current: "hunter2".into(),
                new: "swordfish".into()
            },
            SessionResponse {
                token: "abc123".into(),
                username: "alice".into()
            }
        );
        assert!(
            !["hunter2", "swordfish", "abc123"]
                .iter()
                .any(|secret| text.contains(secret)),
            "{text}"
        );
    }

    #[test]
    fn debug_hides_reset_and_restore_passwords() {
        let backup = Backup::new(
            chrono::DateTime::UNIX_EPOCH,
            crate::settings::UserSettings::default(),
        );
        let text = format!(
            "{:?} {:?}",
            ResetRequest {
                password: "hunter2".into()
            },
            RestoreRequest {
                password: "swordfish".into(),
                backup
            }
        );
        assert!(
            !["hunter2", "swordfish"]
                .iter()
                .any(|secret| text.contains(secret)),
            "{text}"
        );
    }

    mod settings_response {
        use serde_json::json;

        use super::*;
        use crate::settings::Theme;

        fn dark() -> UserSettings {
            UserSettings {
                theme: Theme::Dark,
                ..UserSettings::default()
            }
        }

        #[test]
        fn puts_the_version_next_to_the_settings() {
            let json = serde_json::to_value(SettingsResponse {
                settings: dark(),
                settings_version: 7,
            })
            .unwrap();
            assert_eq!(
                (json["theme"].clone(), json["settings_version"].clone()),
                (json!("dark"), json!(7))
            );
        }

        #[test]
        fn round_trips() {
            let response = SettingsResponse {
                settings: dark(),
                settings_version: 7,
            };
            let json = serde_json::to_string(&response).unwrap();
            assert_eq!(
                serde_json::from_str::<SettingsResponse>(&json).unwrap(),
                response
            );
        }

        #[test]
        fn reads_as_plain_settings() {
            let json = serde_json::to_string(&SettingsResponse {
                settings: dark(),
                settings_version: 7,
            })
            .unwrap();
            assert_eq!(serde_json::from_str::<UserSettings>(&json).unwrap(), dark());
        }

        #[test]
        fn missing_version_reads_as_zero() {
            let response: SettingsResponse =
                serde_json::from_value(json!({ "theme": "dark" })).unwrap();
            assert_eq!(
                response,
                SettingsResponse {
                    settings: dark(),
                    settings_version: 0,
                }
            );
        }

        #[test]
        fn unreadable_fields_still_fall_back() {
            let response: SettingsResponse = serde_json::from_value(
                json!({ "theme": "sepia", "pie_slices": 99, "settings_version": 3 }),
            )
            .unwrap();
            assert_eq!(
                (response.settings.theme, response.settings.pie_slices),
                (Theme::System, 8)
            );
        }
    }

    #[test]
    fn versions_read_from_json() {
        let versions: Versions = serde_json::from_str(r#"{"data":4,"settings":2}"#).unwrap();
        assert_eq!(
            versions,
            Versions {
                data: 4,
                settings: 2
            }
        );
    }

    #[test]
    fn account_update_reads_empty_object() {
        let update: AccountUpdate = serde_json::from_str("{}").unwrap();
        assert_eq!(update, AccountUpdate::default());
    }
}
