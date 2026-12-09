//! Syncing with the database: the "Sync" button, the automatic sync timer
//! and the "Sync every … minutes" setting.
//!
//! Syncing reloads the whole `Snapshot`, so changes saved by the terminal or
//! desktop app (or another tab) show up. Pages keep their own state (forms,
//! filters, months, open edits) apart from the snapshot, so a reload only
//! refreshes the data they show.
//!
//! The interval is stored in the browser under [`SYNC_MINUTES_STORAGE_KEY`]
//! and read back with [`minutes_or_default`].

use std::fmt::Display;

use txn_core::sync::{MinutesError, SYNCED, minutes_or_default, parse_minutes};

use super::status::Status;

/// Browser storage key holding the minutes between automatic syncs.
pub const SYNC_MINUTES_STORAGE_KEY: &str = "txn-web.sync-minutes";

/// Why the data is being reloaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncKind {
    /// The user pressed "Sync".
    Manual,
    /// The automatic sync timer fired.
    Auto,
    /// Something was just saved (`Ctx::reload`).
    AfterSave,
}

/// Which reloads are in flight, and which result is the newest.
///
/// Every load gets a ticket from [`SyncTracker::begin`] and hands it back to
/// [`SyncTracker::finish`] when it completes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncTracker {
    /// Loads started but not finished.
    pending: u32,
    /// Ticket of the last load started.
    started: u64,
    /// Ticket of the newest load whose snapshot was used.
    applied: u64,
    /// Loads finished, successful or not.
    completed: u64,
}

/// Identifies one load handed out by [`SyncTracker::begin`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncTicket(u64);

impl SyncTracker {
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
        self.completed += 1;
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

    /// How many loads have finished; the automatic sync countdown restarts
    /// whenever this changes.
    pub const fn completed(&self) -> u64 {
        self.completed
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

/// The "Sync every [N] minutes" setting: what is typed, the minutes in use
/// (the last valid input) and why the input was refused, if it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncSetting {
    /// What is in the input, exactly as typed.
    pub text: String,
    /// Minutes between automatic syncs.
    pub minutes: u32,
    /// Why the current input was refused, if it was.
    pub error: Option<MinutesError>,
}

impl SyncSetting {
    /// The setting from a stored value; missing or invalid gives the default.
    pub fn loaded(saved: Option<&str>) -> Self {
        let minutes = minutes_or_default(saved);
        Self {
            text: minutes.to_string(),
            minutes,
            error: None,
        }
    }

    /// Records new input text. Valid text is applied and returned so it can
    /// be saved; invalid text keeps the previous minutes and records the
    /// error.
    pub fn set_text(&mut self, text: String) -> Option<u32> {
        let parsed = parse_minutes(&text);
        self.text = text;
        match parsed {
            Ok(minutes) => {
                self.minutes = minutes;
                self.error = None;
                Some(minutes)
            }
            Err(error) => {
                self.error = Some(error);
                None
            }
        }
    }

    /// The message for refused input, shown beside it.
    pub fn error_text(&self) -> Option<String> {
        self.error.map(|error| error.to_string())
    }
}

#[cfg(test)]
#[path = "tests/sync.rs"]
mod tests;
