//! Automatic backups (pure, wasm-safe): once a day the server saves each
//! user's data as a [`Backup`](crate::backup::Backup) and keeps the newest
//! [`AUTO_BACKUPS_KEPT`], so an accident between manual Back ups can be
//! undone. Settings lists them (`GET /api/backups/automatic`); each can be
//! downloaded (`GET /api/backups/automatic/{id}`, the same file Back up
//! writes) or restored through the normal Restore (`POST /api/restore`,
//! which asks for the password).
//!
//! A backup is due when the user has none from the current UTC day
//! ([`is_due`]), so there is at most one per day. Restore and Delete all
//! data keep them (that is what they are for); deleting the user deletes
//! them.

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use crate::backup::{BackupCounts, suggested_file_name};
use crate::messages;
pub use crate::model::AutoBackupId;

/// How many automatic backups are kept per user; older ones are deleted
/// when a new one is taken.
pub const AUTO_BACKUPS_KEPT: usize = 14;

/// An automatic backup, as listed by `GET /api/backups/automatic` (newest
/// first).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoBackup {
    /// Its id, for `GET /api/backups/automatic/{id}`.
    pub id: AutoBackupId,
    /// When it was taken (UTC, whole seconds).
    pub created_at: DateTime<Utc>,
    /// What it holds.
    pub counts: BackupCounts,
}

/// The start of `now`'s UTC day: a user with no automatic backup since then
/// is due one.
#[must_use]
pub fn day_start(now: DateTime<Utc>) -> DateTime<Utc> {
    now.date_naive().and_time(chrono::NaiveTime::MIN).and_utc()
}

/// Whether a user whose newest automatic backup was taken at `latest`
/// (`None`: never) is due another at `now`: when it is from an earlier UTC
/// day.
#[must_use]
pub fn is_due(latest: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
    latest.is_none_or(|taken| taken < day_start(now))
}

/// The list's line for `backup` ([`messages::auto_backup_line`]), its time
/// turned into a date by `date` (each UI picks the user's time zone).
#[must_use]
pub fn line(backup: &AutoBackup, date: impl Fn(DateTime<Utc>) -> NaiveDate) -> String {
    messages::auto_backup_line(date(backup.created_at), &backup.counts)
}

/// The suggested file name when downloading `backup`
/// (`txn-backup-2026-12-18.json`, its date by `date`).
#[must_use]
pub fn file_name(backup: &AutoBackup, date: impl Fn(DateTime<Utc>) -> NaiveDate) -> String {
    suggested_file_name(date(backup.created_at))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&Utc)
    }

    fn backup() -> AutoBackup {
        AutoBackup {
            id: AutoBackupId(3),
            created_at: at("2026-12-18T00:10:00Z"),
            counts: BackupCounts {
                transactions: 1234,
                repeats: 3,
                accounts: 12,
                categories: 20,
                reconciliations: 0,
                budgets: 0,
                groups: 0,
            },
        }
    }

    mod is_due {
        use super::*;

        #[test]
        fn is_due_with_no_backup_yet() {
            assert!(is_due(None, at("2026-12-18T12:00:00Z")));
        }

        #[test]
        fn is_not_due_after_one_today() {
            assert!(!is_due(
                Some(at("2026-12-18T00:00:00Z")),
                at("2026-12-18T23:59:59Z")
            ));
        }

        #[test]
        fn is_due_after_one_yesterday_even_an_hour_ago() {
            assert!(is_due(
                Some(at("2026-12-17T23:30:00Z")),
                at("2026-12-18T00:30:00Z")
            ));
        }
    }

    #[test]
    fn day_start_is_utc_midnight() {
        assert_eq!(
            day_start(at("2026-12-18T15:04:05Z")),
            at("2026-12-18T00:00:00Z")
        );
    }

    #[test]
    fn line_uses_the_uis_date_and_the_counts() {
        let previous_day = |time: DateTime<Utc>| time.date_naive().pred_opt().unwrap();
        assert_eq!(
            line(&backup(), previous_day),
            "12/17/2026 · 1,234 transactions, 3 repeats, 12 accounts and 20 categories"
        );
    }

    #[test]
    fn file_name_is_the_backup_file_name_of_its_date() {
        assert_eq!(
            file_name(&backup(), |time| time.date_naive()),
            "txn-backup-2026-12-18.json"
        );
    }

    #[test]
    fn serialises_as_the_api_sends_it() {
        let json = serde_json::to_value(backup()).unwrap();
        assert_eq!(json["id"], 3);
        assert_eq!(json["created_at"], "2026-12-18T00:10:00Z");
        assert_eq!(json["counts"]["transactions"], 1234);
    }
}
