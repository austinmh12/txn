//! When to sync with the database on its own.
//!
//! The event loop in `main.rs` waits for a key with a timeout from
//! [`SyncTimer::wait`] and runs a [`Command::Reload`] once
//! [`SyncTimer::is_due`]. Everything here takes "now" as an argument so the
//! timing can be tested without waiting.

use std::time::{Duration, Instant};

use txn_core::sync;

use crate::command::Command;

/// Counts down to the next automatic sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncTimer {
    /// Time between automatic syncs.
    interval: Duration,
    /// When the data was last loaded (or a sync last tried).
    last: Instant,
}

impl SyncTimer {
    /// A timer syncing every `minutes` minutes, counting from `now` (when the
    /// data was just loaded).
    pub fn new(minutes: u32, now: Instant) -> Self {
        Self {
            interval: sync::interval(minutes),
            last: now,
        }
    }

    /// Changes the interval to `minutes`; the next sync is then due that long
    /// after the last one (straight away if that time has already passed).
    pub fn set_minutes(&mut self, minutes: u32) {
        self.interval = sync::interval(minutes);
    }

    /// Whether an automatic sync should run at `now`.
    pub fn is_due(&self, now: Instant) -> bool {
        self.wait(now).is_zero()
    }

    /// When the next automatic sync is due.
    pub fn next_due(&self) -> Instant {
        // Only an interval far beyond the 60-minute maximum could overflow.
        self.last.checked_add(self.interval).unwrap_or(self.last)
    }

    /// How long to wait at `now` for a key before the next sync is due
    /// (zero once it is due).
    pub fn wait(&self, now: Instant) -> Duration {
        self.next_due().saturating_duration_since(now)
    }

    /// Restarts the countdown at `now` after `command` ran: after any
    /// command that reloaded the data (every command does on success), and
    /// after any sync attempt, even a failed one, so an unreachable database
    /// is retried only once per interval instead of on every loop.
    pub fn after(&mut self, command: &Command, succeeded: bool, now: Instant) {
        if succeeded || matches!(command, Command::Reload | Command::Sync) {
            self.last = now;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: Duration = Duration::from_secs(60);

    /// A 5-minute timer started at the returned instant.
    fn five_minutes() -> (SyncTimer, Instant) {
        let start = Instant::now();
        (SyncTimer::new(5, start), start)
    }

    mod due {
        use super::*;

        #[test]
        fn not_due_when_just_loaded() {
            let (timer, start) = five_minutes();
            assert!(!timer.is_due(start));
        }

        #[test]
        fn not_due_before_the_interval() {
            let (timer, start) = five_minutes();
            assert!(!timer.is_due(start + 4 * MINUTE));
        }

        #[test]
        fn due_when_the_interval_has_passed() {
            let (timer, start) = five_minutes();
            assert!(timer.is_due(start + 5 * MINUTE));
        }

        #[test]
        fn due_long_after_the_interval() {
            let (timer, start) = five_minutes();
            assert!(timer.is_due(start + 90 * MINUTE));
        }

        #[test]
        fn next_due_is_one_interval_after_loading() {
            let (timer, start) = five_minutes();
            assert_eq!(timer.next_due(), start + 5 * MINUTE);
        }

        #[test]
        fn default_interval_is_an_hour() {
            let start = Instant::now();
            let timer = SyncTimer::new(sync::DEFAULT_MINUTES, start);
            assert_eq!(timer.next_due(), start + 60 * MINUTE);
        }
    }

    mod wait {
        use super::*;

        #[test]
        fn waits_the_whole_interval_when_just_loaded() {
            let (timer, start) = five_minutes();
            assert_eq!(timer.wait(start), 5 * MINUTE);
        }

        #[test]
        fn waits_the_rest_of_the_interval() {
            let (timer, start) = five_minutes();
            assert_eq!(timer.wait(start + 2 * MINUTE), 3 * MINUTE);
        }

        #[test]
        fn does_not_wait_once_due() {
            let (timer, start) = five_minutes();
            assert_eq!(timer.wait(start + 7 * MINUTE), Duration::ZERO);
        }
    }

    mod restarting {
        use super::*;

        #[test]
        fn successful_reload_restarts_the_countdown() {
            let (mut timer, start) = five_minutes();
            timer.after(&Command::Reload, true, start + 5 * MINUTE);
            assert_eq!(timer.next_due(), start + 10 * MINUTE);
        }

        #[test]
        fn manual_sync_restarts_the_countdown() {
            let (mut timer, start) = five_minutes();
            timer.after(&Command::Sync, true, start + 3 * MINUTE);
            assert!(!timer.is_due(start + 5 * MINUTE));
        }

        #[test]
        fn failed_sync_waits_another_interval() {
            let (mut timer, start) = five_minutes();
            timer.after(&Command::Reload, false, start + 5 * MINUTE);
            assert!(!timer.is_due(start + 6 * MINUTE));
        }

        #[test]
        fn saved_change_restarts_the_countdown() {
            let (mut timer, start) = five_minutes();
            timer.after(
                &Command::CreateCategory("x".into()),
                true,
                start + 4 * MINUTE,
            );
            assert_eq!(timer.next_due(), start + 9 * MINUTE);
        }

        #[test]
        fn failed_change_keeps_the_countdown() {
            let (mut timer, start) = five_minutes();
            timer.after(
                &Command::CreateCategory("x".into()),
                false,
                start + 4 * MINUTE,
            );
            assert_eq!(timer.next_due(), start + 5 * MINUTE);
        }
    }

    mod changing_the_interval {
        use super::*;

        #[test]
        fn longer_interval_moves_the_next_sync_later() {
            let (mut timer, start) = five_minutes();
            timer.set_minutes(30);
            assert_eq!(timer.next_due(), start + 30 * MINUTE);
        }

        #[test]
        fn shorter_interval_moves_the_next_sync_sooner() {
            let (mut timer, start) = five_minutes();
            timer.set_minutes(2);
            assert_eq!(timer.next_due(), start + 2 * MINUTE);
        }

        #[test]
        fn interval_already_passed_is_due_now() {
            let (mut timer, start) = five_minutes();
            timer.set_minutes(1);
            assert!(timer.is_due(start + 3 * MINUTE));
        }

        #[test]
        fn same_interval_changes_nothing() {
            let (mut timer, start) = five_minutes();
            timer.set_minutes(5);
            assert_eq!(timer.next_due(), start + 5 * MINUTE);
        }
    }
}
