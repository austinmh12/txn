//! Syncing with the server: noticing changes saved by another interface (or
//! another copy of this one) and reloading only what changed.
//!
//! Every [`POLL_INTERVAL`] each app asks the server for the user's change
//! counters (`GET /api/version`, answered with [`Versions`]) and hands them
//! to its [`SyncTracker`]. [`SyncTracker::check`] says whether the snapshot,
//! the settings, or both need reloading: a counter differs from the one the
//! app last loaded, nothing has been loaded yet, or (for the snapshot) the
//! local date changed since the last load, so "today", Lookahead and the
//! repeats' top-up follow midnight. Apps record every load, including the
//! reloads after their own saves, with [`SyncTracker::loaded_snapshot`] and
//! [`SyncTracker::loaded_settings`] so their own changes don't cause a
//! second reload.
//!
//! The manual Sync action reloads straight away and shows [`SYNCED`]; a
//! poll's reload is silent. A failed poll shows its error once per streak of
//! failures ([`SyncTracker::poll_failed`]); the next success ends the streak
//! silently ([`SyncTracker::poll_succeeded`]).

use std::time::Duration;

use chrono::NaiveDate;

use crate::api::Versions;

/// Time between two polls of the user's change counters.
pub const POLL_INTERVAL: Duration = Duration::from_secs(30);

/// Status line shown after a sync the user asked for.
pub const SYNCED: &str = "Synced with the database";

/// What a poll found out of date.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncNeeds {
    /// Reload the snapshot (`GET /api/snapshot`).
    pub snapshot: bool,
    /// Reload the settings (`GET /api/settings`).
    pub settings: bool,
}

impl SyncNeeds {
    /// Whether anything needs reloading.
    #[must_use]
    pub const fn any(self) -> bool {
        self.snapshot || self.settings
    }
}

/// The versions an app holds and the state of its polling. Pure: the app
/// passes in the server's [`Versions`] and the local date.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncTracker {
    /// Data version of the loaded snapshot; `None` before the first load.
    data: Option<u64>,
    /// Version of the loaded settings; `None` before the first load.
    settings: Option<u64>,
    /// Local date of the last snapshot load.
    loaded_on: Option<NaiveDate>,
    /// Whether the last poll failed (an error is already showing).
    failing: bool,
}

impl SyncTracker {
    /// A tracker that holds nothing yet: the first check asks for both.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            data: None,
            settings: None,
            loaded_on: None,
            failing: false,
        }
    }

    /// Records a snapshot load: its [`data_version`](crate::Snapshot::data_version)
    /// and the local date it was loaded on.
    pub const fn loaded_snapshot(&mut self, version: u64, today: NaiveDate) {
        self.data = Some(version);
        self.loaded_on = Some(today);
    }

    /// Records a settings load: its
    /// [`settings_version`](crate::api::SettingsResponse::settings_version).
    pub const fn loaded_settings(&mut self, version: u64) {
        self.settings = Some(version);
    }

    /// Records the settings version read back after this app's own save,
    /// without applying the settings. It is taken only when it is exactly one
    /// past the held version (this save alone); otherwise another device saved
    /// too, or nothing is held yet, so the held version stays and the next
    /// [`check`](Self::check) reloads the settings.
    pub const fn saved_settings(&mut self, version: u64) {
        if let Some(held) = self.settings
            && held + 1 == version
        {
            self.settings = Some(version);
        }
    }

    /// What needs reloading given the server's `versions` and the local
    /// date: the snapshot when its version differs from the loaded one,
    /// none is loaded yet, or `today` isn't the day it was loaded; the
    /// settings when their version differs or none are loaded yet.
    #[must_use]
    pub fn check(&self, versions: &Versions, today: NaiveDate) -> SyncNeeds {
        SyncNeeds {
            snapshot: self.data != Some(versions.data) || self.loaded_on != Some(today),
            settings: self.settings != Some(versions.settings),
        }
    }

    /// Records a failed poll (other than a lost session, which goes back to
    /// sign-in). Returns whether to show its error in the status line: only
    /// for the first failure of a streak, not every poll.
    pub const fn poll_failed(&mut self) -> bool {
        let first = !self.failing;
        self.failing = true;
        first
    }

    /// Records a successful poll, ending any streak of failures silently.
    /// Returns whether a streak just ended (an app may then clear the
    /// error if its status line still shows it).
    pub const fn poll_succeeded(&mut self) -> bool {
        let ended = self.failing;
        self.failing = false;
        ended
    }

    /// Whether the last poll failed.
    #[must_use]
    pub const fn is_failing(&self) -> bool {
        self.failing
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::date;

    fn today() -> NaiveDate {
        date(2026, 12, 16)
    }

    fn versions(data: u64, settings: u64) -> Versions {
        Versions { data, settings }
    }

    /// A tracker that loaded data version 4 and settings version 2 today.
    fn loaded() -> SyncTracker {
        let mut tracker = SyncTracker::new();
        tracker.loaded_snapshot(4, today());
        tracker.loaded_settings(2);
        tracker
    }

    mod saved_settings {
        use super::*;

        #[test]
        fn records_the_next_version_after_an_own_save() {
            let mut tracker = loaded();
            tracker.saved_settings(3);
            assert!(!tracker.check(&versions(4, 3), today()).settings);
        }

        #[test]
        fn leaves_a_jump_for_the_next_check_to_reload() {
            // Another device saved too: the read-back is two past what we hold.
            let mut tracker = loaded();
            tracker.saved_settings(4);
            assert!(tracker.check(&versions(4, 4), today()).settings);
        }

        #[test]
        fn records_nothing_before_settings_were_loaded() {
            let mut tracker = SyncTracker::new();
            tracker.saved_settings(1);
            assert!(tracker.check(&versions(0, 1), today()).settings);
        }
    }

    #[test]
    fn polls_every_thirty_seconds() {
        assert_eq!(POLL_INTERVAL, Duration::from_secs(30));
    }

    mod check {
        use super::*;

        #[test]
        fn nothing_loaded_reloads_both() {
            assert_eq!(
                SyncTracker::new().check(&versions(0, 0), today()),
                SyncNeeds {
                    snapshot: true,
                    settings: true,
                }
            );
        }

        #[test]
        fn same_versions_same_day_reload_nothing() {
            assert_eq!(
                loaded().check(&versions(4, 2), today()),
                SyncNeeds::default()
            );
        }

        #[test]
        fn version_zero_once_loaded_is_up_to_date() {
            let mut tracker = SyncTracker::new();
            tracker.loaded_snapshot(0, today());
            tracker.loaded_settings(0);
            assert!(!tracker.check(&versions(0, 0), today()).any());
        }

        #[test]
        fn new_data_version_reloads_the_snapshot_only() {
            assert_eq!(
                loaded().check(&versions(5, 2), today()),
                SyncNeeds {
                    snapshot: true,
                    settings: false,
                }
            );
        }

        #[test]
        fn lower_data_version_reloads_the_snapshot() {
            assert!(loaded().check(&versions(3, 2), today()).snapshot);
        }

        #[test]
        fn new_settings_version_reloads_the_settings_only() {
            assert_eq!(
                loaded().check(&versions(4, 3), today()),
                SyncNeeds {
                    snapshot: false,
                    settings: true,
                }
            );
        }

        #[test]
        fn a_new_day_reloads_the_snapshot() {
            assert_eq!(
                loaded().check(&versions(4, 2), date(2026, 12, 17)),
                SyncNeeds {
                    snapshot: true,
                    settings: false,
                }
            );
        }

        #[test]
        fn settings_loaded_alone_still_reload_the_snapshot() {
            let mut tracker = SyncTracker::new();
            tracker.loaded_settings(2);
            assert_eq!(
                tracker.check(&versions(4, 2), today()),
                SyncNeeds {
                    snapshot: true,
                    settings: false,
                }
            );
        }

        #[test]
        fn recording_the_reload_settles_it() {
            let mut tracker = loaded();
            tracker.loaded_snapshot(5, date(2026, 12, 17));
            assert!(!tracker.check(&versions(5, 2), date(2026, 12, 17)).any());
        }
    }

    mod needs {
        use super::*;

        #[test]
        fn any_is_false_for_nothing() {
            assert!(!SyncNeeds::default().any());
        }

        #[test]
        fn any_is_true_for_settings_alone() {
            assert!(
                SyncNeeds {
                    snapshot: false,
                    settings: true,
                }
                .any()
            );
        }
    }

    mod errors {
        use super::*;

        #[test]
        fn first_failure_is_shown() {
            assert!(SyncTracker::new().poll_failed());
        }

        #[test]
        fn later_failures_in_a_streak_are_not_shown() {
            let mut tracker = SyncTracker::new();
            tracker.poll_failed();
            assert!(!tracker.poll_failed());
        }

        #[test]
        fn a_success_ends_the_streak() {
            let mut tracker = SyncTracker::new();
            tracker.poll_failed();
            assert!(tracker.poll_succeeded());
        }

        #[test]
        fn a_success_without_a_streak_ends_nothing() {
            assert!(!SyncTracker::new().poll_succeeded());
        }

        #[test]
        fn a_failure_after_a_success_is_shown_again() {
            let mut tracker = SyncTracker::new();
            tracker.poll_failed();
            tracker.poll_succeeded();
            assert!(tracker.poll_failed());
        }

        #[test]
        fn is_failing_follows_the_streak() {
            let mut tracker = SyncTracker::new();
            tracker.poll_failed();
            assert!(tracker.is_failing());
        }

        #[test]
        fn loads_do_not_end_the_streak() {
            let mut tracker = SyncTracker::new();
            tracker.poll_failed();
            tracker.loaded_snapshot(1, today());
            assert!(tracker.is_failing());
        }
    }
}
