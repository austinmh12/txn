use chrono::{FixedOffset, TimeZone, Utc};
use txn_core::api::SignedInDevice;
use txn_core::messages::{self, NO_OTHER_DEVICES};

use super::*;
use crate::state::api::Method;
use crate::state::status::Status;

fn device(label: &str, current: bool) -> SignedInDevice {
    // 23:30 UTC on Dec 17: already Dec 18 east of UTC.
    let at = Utc.with_ymd_and_hms(2026, 12, 17, 23, 30, 0).unwrap();
    SignedInDevice {
        label: label.into(),
        created_at: at,
        last_used_at: at,
        current,
    }
}

fn utc() -> FixedOffset {
    FixedOffset::east_opt(0).unwrap()
}

mod rows {
    use super::*;

    #[test]
    fn keep_the_servers_order() {
        let devices = [device("A", true), device("B", false)];
        let lines: Vec<_> = device_rows(&devices, utc())
            .into_iter()
            .map(|row| row.current)
            .collect();
        assert_eq!(lines, [true, false]);
    }

    #[test]
    fn use_the_core_line() {
        let rows = device_rows(&[device("Firefox on Windows", true)], utc());
        assert_eq!(
            rows[0].line,
            "Firefox on Windows (this device) · signed in 12/17/2026 · last used 12/17/2026"
        );
    }

    #[test]
    fn dates_follow_the_users_offset() {
        let east = FixedOffset::east_opt(2 * 3600).unwrap();
        let rows = device_rows(&[device("A", false)], east);
        assert_eq!(
            rows[0].line,
            "A · signed in 12/18/2026 · last used 12/18/2026"
        );
    }
}

mod sign_out_others {
    use super::*;

    #[test]
    fn list_request_gets_the_sessions() {
        let request = list_request();
        assert_eq!(
            (request.method, request.path.as_str()),
            (Method::Get, "/api/sessions")
        );
    }

    #[test]
    fn request_deletes_the_other_sessions() {
        let request = sign_out_others_request();
        assert_eq!(
            (request.method, request.path.as_str()),
            (Method::Delete, "/api/sessions")
        );
    }

    #[test]
    fn nothing_to_sign_out_when_alone() {
        assert_eq!(confirm_text(&[device("A", true)]), None);
    }

    #[test]
    fn confirmation_counts_the_others() {
        let devices = [device("A", true), device("B", false), device("C", false)];
        assert_eq!(
            confirm_text(&devices),
            Some(messages::confirm_sign_out_others(2))
        );
    }

    #[test]
    fn can_sign_out_only_with_others() {
        assert_eq!(
            (
                can_sign_out_others(&[device("A", true)]),
                can_sign_out_others(&[device("A", true), device("B", false)])
            ),
            (false, true)
        );
    }

    #[test]
    fn status_counts_the_signed_out() {
        assert_eq!(
            signed_out_status(2),
            Status::success(messages::signed_out_others(2))
        );
    }

    #[test]
    fn status_when_none_were_signed_out() {
        assert_eq!(signed_out_status(0), Status::success(NO_OTHER_DEVICES));
    }
}
