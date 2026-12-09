//! Window-free bookkeeping for syncing with the database: the automatic
//! sync interval, whether a Sync is already loading, and which finished
//! reload is newest.
//!
//! Every reload (at startup, after a command, from the Sync button or from
//! the automatic timer) takes a [`Ticket`] from [`SyncState::begin`] and
//! hands its result to [`SyncState::finish`], which says whether to show the
//! data, what to put in the status bar and whether to restart the countdown
//! to the next automatic sync. Reloads can overlap, so a result older than
//! the data already shown is dropped instead of replacing newer data.

use std::time::Duration;

use txn_core::sync::{SYNCED, interval};

/// Why data is being reloaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The first load when the window opens.
    Startup,
    /// After a command changed the database.
    Command,
    /// The user pressed Sync.
    Manual,
    /// The automatic sync timer fired.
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
    /// Whether to restart the countdown to the next automatic sync (after
    /// any successful reload).
    pub restart_countdown: bool,
}

/// Sync bookkeeping kept by the app root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncState {
    minutes: u32,
    /// Id of the last ticket handed out.
    issued: u64,
    /// Id of the newest reload whose data is shown.
    shown: u64,
    /// Id of the Sync that is loading, if any.
    syncing: Option<u64>,
}

impl SyncState {
    /// Starts with automatic syncs every `minutes` and nothing loading.
    pub const fn new(minutes: u32) -> Self {
        Self {
            minutes,
            issued: 0,
            shown: 0,
            syncing: None,
        }
    }

    /// Changes the minutes between automatic syncs.
    pub const fn set_minutes(&mut self, minutes: u32) {
        self.minutes = minutes;
    }

    /// Time between automatic syncs.
    pub fn interval(&self) -> Duration {
        interval(self.minutes)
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
                    restart_countdown: true,
                }
            }
            Err(message) => Finished {
                data: None,
                report: Report::Error(format!("Could not load data: {message}")),
                restart_countdown: false,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use txn_core::sync::DEFAULT_MINUTES;

    use super::*;

    fn state() -> SyncState {
        SyncState::new(DEFAULT_MINUTES)
    }

    mod interval {
        use super::*;

        #[test]
        fn follows_the_minutes() {
            assert_eq!(SyncState::new(5).interval(), Duration::from_secs(300));
        }

        #[test]
        fn changing_the_minutes_changes_it() {
            let mut sync = state();
            sync.set_minutes(2);
            assert_eq!(sync.interval(), Duration::from_secs(120));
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
        fn success_restarts_the_countdown() {
            assert!(finished(Reason::Command, Ok(7)).restart_countdown);
        }

        #[test]
        fn failure_keeps_the_countdown() {
            assert!(!finished(Reason::Auto, Err("x".into())).restart_countdown);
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
