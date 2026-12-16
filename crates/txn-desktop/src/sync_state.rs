//! Window-free bookkeeping for syncing with the database: whether a Sync or
//! a version poll is already running, and which finished reload is newest.
//!
//! Every reload (at startup, after a command, from the Sync button or from
//! a poll that found changes) takes a [`Ticket`] from [`SyncState::begin`]
//! and hands its result to [`SyncState::finish`], which says whether to show
//! the data and what to put in the status bar. Reloads can overlap, so a
//! result older than the data already shown is dropped instead of replacing
//! newer data. The poll itself ([`SyncState::begin_poll`]) runs one at a
//! time and never while a Sync is loading. What the poll's answer means is
//! decided by `txn_core::sync::SyncTracker`.

use txn_core::sync::SYNCED;

/// Why data is being reloaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The first load when the window opens.
    Startup,
    /// After a command changed the database.
    Command,
    /// The user pressed Sync.
    Manual,
    /// A poll found changes made elsewhere (silent unless it fails).
    Auto,
}

impl Reason {
    /// Whether this reload is a Sync (manual or automatic), of which only
    /// one runs at a time.
    const fn is_sync(self) -> bool {
        matches!(self, Self::Manual | Self::Auto)
    }
}

/// One started reload; give it back to [`SyncState::finish`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticket {
    id: u64,
    reason: Reason,
}

impl Ticket {
    /// Why this reload was started.
    pub const fn reason(self) -> Reason {
        self.reason
    }
}

/// What the status bar should show once a reload finishes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    /// Leave the status bar alone (an automatic sync, or a reload after a
    /// command whose own message is already shown).
    Keep,
    /// Show a success message.
    Success(String),
    /// Show an error.
    Error(String),
}

/// What to do with a finished reload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished<T> {
    /// The data to show, or `None` if loading failed or newer data is
    /// already shown.
    pub data: Option<T>,
    /// The status bar update.
    pub report: Report,
}

/// Sync bookkeeping kept by the app root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncState {
    /// Id of the last ticket handed out.
    issued: u64,
    /// Id of the newest reload whose data is shown.
    shown: u64,
    /// Id of the Sync that is loading, if any.
    syncing: Option<u64>,
    /// A version poll is waiting for the server.
    polling: bool,
}

impl Default for SyncState {
    fn default() -> Self {
        Self::new()
    }
}

impl SyncState {
    /// Starts with nothing loading.
    pub const fn new() -> Self {
        Self {
            issued: 0,
            shown: 0,
            syncing: None,
            polling: false,
        }
    }

    /// Starts a version poll, or returns `false` while another poll or a
    /// Sync is still running.
    pub const fn begin_poll(&mut self) -> bool {
        if self.polling || self.syncing.is_some() {
            return false;
        }
        self.polling = true;
        true
    }

    /// The poll started by [`Self::begin_poll`] got its answer.
    pub const fn end_poll(&mut self) {
        self.polling = false;
    }

    /// Whether a Sync (manual or automatic) is loading.
    pub const fn is_syncing(&self) -> bool {
        self.syncing.is_some()
    }

    /// Starts a reload, or returns `None` for a Sync while another Sync is
    /// still loading.
    pub const fn begin(&mut self, reason: Reason) -> Option<Ticket> {
        if reason.is_sync() && self.syncing.is_some() {
            return None;
        }
        self.issued += 1;
        if reason.is_sync() {
            self.syncing = Some(self.issued);
        }
        Some(Ticket {
            id: self.issued,
            reason,
        })
    }

    /// Records that the reload `ticket` finished with `result` (the loaded
    /// data, or the error message) and says what to do with it.
    pub fn finish<T>(&mut self, ticket: Ticket, result: Result<T, String>) -> Finished<T> {
        if self.syncing == Some(ticket.id) {
            self.syncing = None;
        }
        match result {
            Ok(data) => {
                let newest = ticket.id > self.shown;
                if newest {
                    self.shown = ticket.id;
                }
                let report = if ticket.reason == Reason::Manual {
                    Report::Success(SYNCED.to_owned())
                } else {
                    Report::Keep
                };
                Finished {
                    data: newest.then_some(data),
                    report,
                }
            }
            Err(message) => Finished {
                data: None,
                report: Report::Error(format!("Could not load data: {message}")),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> SyncState {
        SyncState::new()
    }

    mod poll {
        use super::*;

        #[test]
        fn the_first_poll_starts() {
            assert!(state().begin_poll());
        }

        #[test]
        fn a_second_poll_waits_for_the_first() {
            let mut sync = state();
            sync.begin_poll();
            assert!(!sync.begin_poll());
        }

        #[test]
        fn a_poll_can_start_once_the_last_ended() {
            let mut sync = state();
            sync.begin_poll();
            sync.end_poll();
            assert!(sync.begin_poll());
        }

        #[test]
        fn no_poll_starts_while_a_sync_loads() {
            let mut sync = state();
            sync.begin(Reason::Manual);
            assert!(!sync.begin_poll());
        }

        #[test]
        fn a_poll_does_not_block_a_sync() {
            let mut sync = state();
            sync.begin_poll();
            assert!(sync.begin(Reason::Manual).is_some());
        }
    }

    mod begin {
        use super::*;

        #[test]
        fn nothing_is_syncing_at_first() {
            assert!(!state().is_syncing());
        }

        #[test]
        fn a_manual_sync_is_syncing() {
            let mut sync = state();
            sync.begin(Reason::Manual);
            assert!(sync.is_syncing());
        }

        #[test]
        fn a_command_reload_is_not_a_sync() {
            let mut sync = state();
            sync.begin(Reason::Command);
            assert!(!sync.is_syncing());
        }

        #[test]
        fn a_second_sync_waits_for_the_first() {
            let mut sync = state();
            sync.begin(Reason::Manual);
            assert_eq!(sync.begin(Reason::Auto), None);
        }

        #[test]
        fn a_second_manual_sync_is_refused_too() {
            let mut sync = state();
            sync.begin(Reason::Auto);
            assert_eq!(sync.begin(Reason::Manual), None);
        }

        #[test]
        fn command_reloads_still_run_during_a_sync() {
            let mut sync = state();
            sync.begin(Reason::Manual);
            assert!(sync.begin(Reason::Command).is_some());
        }

        #[test]
        fn a_sync_can_start_once_the_last_finished() {
            let mut sync = state();
            let ticket = sync.begin(Reason::Manual).unwrap();
            sync.finish(ticket, Ok(()));
            assert!(sync.begin(Reason::Manual).is_some());
        }

        #[test]
        fn a_failed_sync_also_frees_the_button() {
            let mut sync = state();
            let ticket = sync.begin(Reason::Manual).unwrap();
            sync.finish::<()>(ticket, Err("offline".into()));
            assert!(!sync.is_syncing());
        }

        #[test]
        fn a_command_reload_finishing_keeps_the_sync_running() {
            let mut sync = state();
            sync.begin(Reason::Manual);
            let command = sync.begin(Reason::Command).unwrap();
            sync.finish(command, Ok(()));
            assert!(sync.is_syncing());
        }
    }

    mod finish {
        use super::*;

        fn finished(reason: Reason, result: Result<u8, String>) -> Finished<u8> {
            let mut sync = state();
            let ticket = sync.begin(reason).unwrap();
            sync.finish(ticket, result)
        }

        #[test]
        fn manual_sync_reports_synced() {
            assert_eq!(
                finished(Reason::Manual, Ok(1)).report,
                Report::Success("Synced with the database".into())
            );
        }

        #[test]
        fn auto_sync_is_silent_on_success() {
            assert_eq!(finished(Reason::Auto, Ok(1)).report, Report::Keep);
        }

        #[test]
        fn command_reload_keeps_the_command_message() {
            assert_eq!(finished(Reason::Command, Ok(1)).report, Report::Keep);
        }

        #[test]
        fn auto_sync_failure_is_shown() {
            assert_eq!(
                finished(Reason::Auto, Err("connection refused".into())).report,
                Report::Error("Could not load data: connection refused".into())
            );
        }

        #[test]
        fn manual_sync_failure_is_shown() {
            assert_eq!(
                finished(Reason::Manual, Err("timed out".into())).report,
                Report::Error("Could not load data: timed out".into())
            );
        }

        #[test]
        fn success_shows_the_data() {
            assert_eq!(finished(Reason::Auto, Ok(7)).data, Some(7));
        }

        #[test]
        fn an_older_reload_finishing_late_is_not_shown() {
            let mut sync = state();
            let older = sync.begin(Reason::Command).unwrap();
            let newer = sync.begin(Reason::Manual).unwrap();
            sync.finish(newer, Ok(2));
            assert_eq!(sync.finish(older, Ok(1)).data, None);
        }

        #[test]
        fn a_newer_reload_finishing_late_is_shown() {
            let mut sync = state();
            let older = sync.begin(Reason::Command).unwrap();
            let newer = sync.begin(Reason::Manual).unwrap();
            sync.finish(older, Ok(1));
            assert_eq!(sync.finish(newer, Ok(2)).data, Some(2));
        }
    }
}
