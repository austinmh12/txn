//! Syncing with the database: the "Sync" button, the automatic sync timer
//! and the "Sync every … minutes" setting.
//!
//! Syncing reloads the whole `Snapshot`, so changes saved by the terminal or
//! desktop app (or another tab) show up. Pages keep their own state (forms,
//! filters, months, open edits) apart from the snapshot, so a reload only
//! refreshes the data they show.
//!
//! The poll asks `GET /api/version` every `POLL_INTERVAL` while the tab is
//! visible; core's `SyncTracker` (here `VersionTracker`) says what to
//! reload. [`LoadTracker`] only orders loads in flight.

use std::fmt::Display;

use chrono::NaiveDate;
use txn_core::api::Versions;
use txn_core::messages;
use txn_core::sync::{SYNCED, SyncNeeds};

pub use txn_core::sync::SyncTracker as VersionTracker;

use super::api::ApiError;
use super::status::Status;

/// Why the data is being reloaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncKind {
    /// The user pressed "Sync".
    Manual,
    /// A silent reload: the first load or a poll found a change.
    Auto,
    /// Something was just saved (`Ctx::reload`).
    AfterSave,
}

/// Which reloads are in flight, and which result is the newest.
///
/// Every load gets a ticket from [`LoadTracker::begin`] and hands it back to
/// [`LoadTracker::finish`] when it completes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LoadTracker {
    /// Loads started but not finished.
    pending: u32,
    /// Ticket of the last load started.
    started: u64,
    /// Ticket of the newest load whose snapshot was used.
    applied: u64,
}

/// Identifies one load handed out by [`LoadTracker::begin`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncTicket(u64);

impl LoadTracker {
    /// Starts a load, or returns `None` when a manual or automatic sync
    /// would only repeat one already in flight. A reload after a save
    /// always starts: an in-flight load may predate the save.
    pub fn begin(&mut self, kind: SyncKind) -> Option<SyncTicket> {
        if self.is_syncing() && kind != SyncKind::AfterSave {
            return None;
        }
        self.pending += 1;
        self.started += 1;
        Some(SyncTicket(self.started))
    }

    /// Records that the load `ticket` finished. Returns whether its
    /// snapshot should be shown: `false` when a newer load already was.
    pub fn finish(&mut self, ticket: SyncTicket) -> bool {
        self.pending = self.pending.saturating_sub(1);
        let newest = ticket.0 > self.applied;
        if newest {
            self.applied = ticket.0;
        }
        newest
    }

    /// Whether any load is in flight (the "Sync" button is disabled).
    pub const fn is_syncing(&self) -> bool {
        self.pending > 0
    }
}

/// The status line after a load of `kind`: `None` leaves it as it is.
///
/// A manual sync reports [`SYNCED`]; automatic syncs and reloads after a
/// save are silent on success (the save already reported). Any failure is
/// shown.
pub fn sync_status<E: Display>(kind: SyncKind, result: Result<(), &E>) -> Option<Status> {
    match (kind, result) {
        (_, Err(error)) => Some(Status::error(error)),
        (SyncKind::Manual, Ok(())) => Some(Status::success(SYNCED)),
        (SyncKind::Auto | SyncKind::AfterSave, Ok(())) => None,
    }
}

/// What to do with the answer to a version poll.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollOutcome {
    /// What to reload.
    pub needs: SyncNeeds,
    /// A streak of failed polls just ended: clear the poll's error if the
    /// status line still shows it.
    pub clear_error: bool,
    /// The error to show (the first failure of a streak only).
    pub show: Option<Status>,
    /// The session ended: go back to sign-in.
    pub session_lost: bool,
}

/// Decides what a finished `GET /api/version` means for `tracker`.
///
/// A lost session goes to sign-in without counting as a failed poll; any
/// other failure is shown once per streak; a success reports what changed.
pub fn poll_outcome(
    tracker: &mut VersionTracker,
    result: Result<&Versions, &ApiError>,
    today: NaiveDate,
) -> PollOutcome {
    let mut outcome = PollOutcome {
        needs: SyncNeeds::default(),
        clear_error: false,
        show: None,
        session_lost: false,
    };
    match result {
        Ok(versions) => {
            outcome.clear_error = tracker.poll_succeeded();
            outcome.needs = tracker.check(versions, today);
        }
        Err(error) if error.is_unauthorized() => outcome.session_lost = true,
        Err(error) => {
            if tracker.poll_failed() {
                outcome.show = Some(Status::error(&messages::sync_check_failed(
                    &error.to_string(),
                )));
            }
        }
    }
    outcome
}

#[cfg(test)]
#[path = "tests/sync.rs"]
mod tests;
