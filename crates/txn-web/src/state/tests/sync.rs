use chrono::NaiveDate;
use txn_core::api::Versions;
use txn_core::messages;
use txn_core::sync::SYNCED;

use super::*;
use crate::state::api::ApiError;
use crate::state::status::Status;

fn offline() -> ApiError {
    ApiError::Network("offline".into())
}

mod tracker {
    use super::*;

    #[test]
    fn idle_at_first() {
        assert!(!LoadTracker::default().is_syncing());
    }

    #[test]
    fn manual_sync_starts_when_idle() {
        assert!(LoadTracker::default().begin(SyncKind::Manual).is_some());
    }

    #[test]
    fn syncing_while_a_load_is_in_flight() {
        let mut tracker = LoadTracker::default();
        let _ = tracker.begin(SyncKind::Manual);
        assert!(tracker.is_syncing());
    }

    #[test]
    fn manual_sync_is_ignored_while_one_is_in_flight() {
        let mut tracker = LoadTracker::default();
        let _ = tracker.begin(SyncKind::Manual);
        assert_eq!(tracker.begin(SyncKind::Manual), None);
    }

    #[test]
    fn auto_sync_is_skipped_while_one_is_in_flight() {
        let mut tracker = LoadTracker::default();
        let _ = tracker.begin(SyncKind::Manual);
        assert_eq!(tracker.begin(SyncKind::Auto), None);
    }

    #[test]
    fn reload_after_a_save_always_runs() {
        // The in-flight load may have started before the save was stored.
        let mut tracker = LoadTracker::default();
        let _ = tracker.begin(SyncKind::Manual);
        assert!(tracker.begin(SyncKind::AfterSave).is_some());
    }

    #[test]
    fn idle_again_when_every_load_has_finished() {
        let mut tracker = LoadTracker::default();
        let first = tracker.begin(SyncKind::Manual).unwrap();
        let second = tracker.begin(SyncKind::AfterSave).unwrap();
        tracker.finish(first);
        tracker.finish(second);
        assert!(!tracker.is_syncing());
    }

    #[test]
    fn still_syncing_while_one_load_is_left() {
        let mut tracker = LoadTracker::default();
        let first = tracker.begin(SyncKind::Manual).unwrap();
        let _ = tracker.begin(SyncKind::AfterSave);
        tracker.finish(first);
        assert!(tracker.is_syncing());
    }

    #[test]
    fn a_finished_load_is_applied() {
        let mut tracker = LoadTracker::default();
        let ticket = tracker.begin(SyncKind::Manual).unwrap();
        assert!(tracker.finish(ticket));
    }

    #[test]
    fn an_older_load_finishing_last_is_not_applied() {
        let mut tracker = LoadTracker::default();
        let older = tracker.begin(SyncKind::Manual).unwrap();
        let newer = tracker.begin(SyncKind::AfterSave).unwrap();
        tracker.finish(newer);
        assert!(!tracker.finish(older));
    }
}

mod outcome {
    use super::*;

    #[test]
    fn manual_sync_reports_synced() {
        assert_eq!(
            sync_status::<ApiError>(SyncKind::Manual, Ok(())),
            Some(Status::success(SYNCED))
        );
    }

    #[test]
    fn auto_sync_is_silent_on_success() {
        assert_eq!(sync_status::<ApiError>(SyncKind::Auto, Ok(())), None);
    }

    #[test]
    fn reload_after_a_save_keeps_the_save_message() {
        assert_eq!(sync_status::<ApiError>(SyncKind::AfterSave, Ok(())), None);
    }

    #[test]
    fn manual_sync_failure_is_shown() {
        assert_eq!(
            sync_status(SyncKind::Manual, Err(&offline())),
            Some(Status::error(&offline()))
        );
    }

    #[test]
    fn auto_sync_failure_is_shown() {
        assert_eq!(
            sync_status(SyncKind::Auto, Err(&offline())),
            Some(Status::error(&offline()))
        );
    }

    #[test]
    fn reload_after_a_save_failure_is_shown() {
        assert_eq!(
            sync_status(SyncKind::AfterSave, Err(&offline())),
            Some(Status::error(&offline()))
        );
    }
}

mod poll {
    use super::*;

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
    }

    fn versions(data: u64, settings: u64) -> Versions {
        Versions { data, settings }
    }

    fn holding() -> VersionTracker {
        let mut tracker = VersionTracker::new();
        tracker.loaded_snapshot(3, day(16));
        tracker.loaded_settings(2);
        tracker
    }

    #[test]
    fn unchanged_versions_need_nothing() {
        let outcome = poll_outcome(&mut holding(), Ok(&versions(3, 2)), day(16));
        assert!(!outcome.needs.any());
    }

    #[test]
    fn a_new_data_version_reloads_only_the_snapshot() {
        let outcome = poll_outcome(&mut holding(), Ok(&versions(4, 2)), day(16));
        assert_eq!(
            outcome.needs,
            SyncNeeds {
                snapshot: true,
                settings: false
            }
        );
    }

    #[test]
    fn a_new_settings_version_reloads_only_the_settings() {
        let outcome = poll_outcome(&mut holding(), Ok(&versions(3, 5)), day(16));
        assert_eq!(
            outcome.needs,
            SyncNeeds {
                snapshot: false,
                settings: true
            }
        );
    }

    #[test]
    fn a_new_day_reloads_the_snapshot() {
        let outcome = poll_outcome(&mut holding(), Ok(&versions(3, 2)), day(17));
        assert!(outcome.needs.snapshot);
    }

    #[test]
    fn the_first_failure_is_shown() {
        let outcome = poll_outcome(&mut holding(), Err(&offline()), day(16));
        assert_eq!(
            outcome.show,
            Some(Status::error(&messages::sync_check_failed(
                &offline().to_string()
            )))
        );
    }

    #[test]
    fn a_second_failure_is_not_shown_again() {
        let mut tracker = holding();
        let _ = poll_outcome(&mut tracker, Err(&offline()), day(16));
        let outcome = poll_outcome(&mut tracker, Err(&offline()), day(16));
        assert_eq!(outcome.show, None);
    }

    #[test]
    fn success_after_failures_clears_the_error() {
        let mut tracker = holding();
        let _ = poll_outcome(&mut tracker, Err(&offline()), day(16));
        let outcome = poll_outcome(&mut tracker, Ok(&versions(3, 2)), day(16));
        assert!(outcome.clear_error);
    }

    #[test]
    fn success_without_failures_clears_nothing() {
        let outcome = poll_outcome(&mut holding(), Ok(&versions(3, 2)), day(16));
        assert!(!outcome.clear_error);
    }

    #[test]
    fn a_failure_streak_can_show_again_after_a_success() {
        let mut tracker = holding();
        let _ = poll_outcome(&mut tracker, Err(&offline()), day(16));
        let _ = poll_outcome(&mut tracker, Ok(&versions(3, 2)), day(16));
        let outcome = poll_outcome(&mut tracker, Err(&offline()), day(16));
        assert!(outcome.show.is_some());
    }

    #[test]
    fn a_lost_session_goes_to_sign_in_without_an_error() {
        let lost = ApiError::Server {
            status: 401,
            message: "Not signed in".into(),
        };
        let outcome = poll_outcome(&mut holding(), Err(&lost), day(16));
        assert!(outcome.session_lost && outcome.show.is_none());
    }
}
