use txn_core::sync::{DEFAULT_MINUTES, SYNCED};

use super::*;
use crate::state::api::ApiError;
use crate::state::status::Status;

fn offline() -> ApiError {
    ApiError::Network("offline".into())
}

fn typed(text: &str) -> SyncSetting {
    let mut setting = SyncSetting::loaded(Some("15"));
    setting.set_text(text.to_owned());
    setting
}

#[test]
fn storage_key_is_namespaced() {
    assert_eq!(SYNC_MINUTES_STORAGE_KEY, "txn-web.sync-minutes");
}

mod setting {
    use super::*;

    #[test]
    fn loads_a_saved_value() {
        assert_eq!(SyncSetting::loaded(Some("15")).minutes, 15);
    }

    #[test]
    fn loaded_text_matches_the_value() {
        assert_eq!(SyncSetting::loaded(Some(" 15 ")).text, "15");
    }

    #[test]
    fn defaults_to_sixty_when_nothing_is_saved() {
        assert_eq!(SyncSetting::loaded(None).minutes, DEFAULT_MINUTES);
    }

    #[test]
    fn defaults_to_sixty_when_the_saved_value_is_invalid() {
        assert_eq!(SyncSetting::loaded(Some("soon")).minutes, DEFAULT_MINUTES);
    }

    #[test]
    fn no_error_when_loaded() {
        assert_eq!(SyncSetting::loaded(Some("soon")).error_text(), None);
    }

    #[test]
    fn valid_input_is_applied() {
        assert_eq!(typed("5").minutes, 5);
    }

    #[test]
    fn valid_input_is_returned_for_saving() {
        let mut setting = SyncSetting::loaded(None);
        assert_eq!(setting.set_text("5".into()), Some(5));
    }

    #[test]
    fn invalid_input_keeps_the_old_value() {
        assert_eq!(typed("0").minutes, 15);
    }

    #[test]
    fn invalid_input_is_not_saved() {
        let mut setting = SyncSetting::loaded(None);
        assert_eq!(setting.set_text("61".into()), None);
    }

    #[test]
    fn invalid_input_shows_the_error() {
        assert_eq!(
            typed("").error_text().as_deref(),
            Some("Sync every must be a whole number of minutes from 1 to 60")
        );
    }

    #[test]
    fn invalid_input_keeps_the_typed_text() {
        assert_eq!(typed("abc").text, "abc");
    }

    #[test]
    fn valid_input_clears_the_error() {
        let mut setting = typed("0");
        setting.set_text("30".into());
        assert_eq!(setting.error_text(), None);
    }
}

mod tracker {
    use super::*;

    #[test]
    fn idle_at_first() {
        assert!(!SyncTracker::default().is_syncing());
    }

    #[test]
    fn manual_sync_starts_when_idle() {
        assert!(SyncTracker::default().begin(SyncKind::Manual).is_some());
    }

    #[test]
    fn syncing_while_a_load_is_in_flight() {
        let mut tracker = SyncTracker::default();
        let _ = tracker.begin(SyncKind::Manual);
        assert!(tracker.is_syncing());
    }

    #[test]
    fn manual_sync_is_ignored_while_one_is_in_flight() {
        let mut tracker = SyncTracker::default();
        let _ = tracker.begin(SyncKind::Manual);
        assert_eq!(tracker.begin(SyncKind::Manual), None);
    }

    #[test]
    fn auto_sync_is_skipped_while_one_is_in_flight() {
        let mut tracker = SyncTracker::default();
        let _ = tracker.begin(SyncKind::Manual);
        assert_eq!(tracker.begin(SyncKind::Auto), None);
    }

    #[test]
    fn reload_after_a_save_always_runs() {
        // The in-flight load may have started before the save was stored.
        let mut tracker = SyncTracker::default();
        let _ = tracker.begin(SyncKind::Manual);
        assert!(tracker.begin(SyncKind::AfterSave).is_some());
    }

    #[test]
    fn idle_again_when_every_load_has_finished() {
        let mut tracker = SyncTracker::default();
        let first = tracker.begin(SyncKind::Manual).unwrap();
        let second = tracker.begin(SyncKind::AfterSave).unwrap();
        tracker.finish(first);
        tracker.finish(second);
        assert!(!tracker.is_syncing());
    }

    #[test]
    fn still_syncing_while_one_load_is_left() {
        let mut tracker = SyncTracker::default();
        let first = tracker.begin(SyncKind::Manual).unwrap();
        let _ = tracker.begin(SyncKind::AfterSave);
        tracker.finish(first);
        assert!(tracker.is_syncing());
    }

    #[test]
    fn a_finished_load_is_applied() {
        let mut tracker = SyncTracker::default();
        let ticket = tracker.begin(SyncKind::Manual).unwrap();
        assert!(tracker.finish(ticket));
    }

    #[test]
    fn an_older_load_finishing_last_is_not_applied() {
        let mut tracker = SyncTracker::default();
        let older = tracker.begin(SyncKind::Manual).unwrap();
        let newer = tracker.begin(SyncKind::AfterSave).unwrap();
        tracker.finish(newer);
        assert!(!tracker.finish(older));
    }

    #[test]
    fn finishing_counts_completed_loads() {
        let mut tracker = SyncTracker::default();
        let ticket = tracker.begin(SyncKind::Auto).unwrap();
        tracker.finish(ticket);
        assert_eq!(tracker.completed(), 1);
    }

    #[test]
    fn ignored_sync_does_not_count() {
        let mut tracker = SyncTracker::default();
        let _ = tracker.begin(SyncKind::Manual);
        let _ = tracker.begin(SyncKind::Manual);
        assert_eq!(tracker.completed(), 0);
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
