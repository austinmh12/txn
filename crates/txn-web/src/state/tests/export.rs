use txn_core::export::{ExportError, ExportField};

use super::*;
use crate::state::tests::fixtures::data;

fn typed(from: &str, until: &str) -> ExportState {
    let mut state = ExportState::default();
    state.set_from(from.to_owned());
    state.set_until(until.to_owned());
    state
}

mod export {
    use super::*;

    #[test]
    fn blank_boxes_export_every_transaction() {
        let mut state = ExportState::default();
        let export = state.export(&data().transactions).unwrap();
        assert_eq!(export.count, 5);
    }

    #[test]
    fn browser_date_inputs_limit_the_range() {
        let mut state = typed("2026-11-24", "2026-11-26");
        let export = state.export(&data().transactions).unwrap();
        assert_eq!(export.count, 3);
    }

    #[test]
    fn file_name_follows_the_range() {
        let mut state = typed("2026-11-24", "");
        let export = state.export(&data().transactions).unwrap();
        assert_eq!(export.file_name, "transactions-from-2026-11-24.csv");
    }

    #[test]
    fn success_clears_an_earlier_error() {
        let mut state = typed("nope", "");
        let _ = state.export(&data().transactions);
        state.set_from("2026-11-01".to_owned());
        let _ = state.export(&data().transactions);
        assert_eq!(state.error, None);
    }

    #[test]
    fn bad_date_is_kept_for_highlighting() {
        let mut state = typed("", "nope");
        let _ = state.export(&data().transactions);
        assert!(state.is_invalid(ExportField::Until));
    }

    #[test]
    fn bad_date_does_not_highlight_the_other_box() {
        let mut state = typed("", "nope");
        let _ = state.export(&data().transactions);
        assert!(!state.is_invalid(ExportField::From));
    }

    #[test]
    fn reversed_range_highlights_from() {
        let mut state = typed("2026-12-01", "2026-11-01");
        let _ = state.export(&data().transactions);
        assert!(state.is_invalid(ExportField::From));
    }

    #[test]
    fn empty_range_is_an_error() {
        let mut state = typed("2030-01-01", "");
        assert_eq!(state.export(&data().transactions), Err(ExportError::Empty));
    }

    #[test]
    fn error_message_is_the_core_message() {
        let mut state = typed("2030-01-01", "");
        let _ = state.export(&data().transactions);
        assert_eq!(
            state.error_message().as_deref(),
            Some("No transactions to export in that date range")
        );
    }
}

mod editing {
    use super::*;

    #[test]
    fn typing_keeps_the_text() {
        assert_eq!(typed("2026-11-01", "").form.from, "2026-11-01");
    }

    #[test]
    fn typing_in_the_highlighted_box_clears_the_error() {
        let mut state = typed("", "nope");
        let _ = state.export(&data().transactions);
        state.set_until("2026-11-30".to_owned());
        assert_eq!(state.error, None);
    }

    #[test]
    fn starts_without_an_error() {
        assert_eq!(ExportState::default().error_message(), None);
    }
}

mod message {
    use super::*;

    #[test]
    fn exported_message_counts_and_names_the_file() {
        let mut state = typed("2026-11-30", "2026-11-30");
        let export = state.export(&data().transactions).unwrap();
        assert_eq!(
            exported_message(&export),
            "Exported 1 transaction to \"transactions-2026-11-30-to-2026-11-30.csv\""
        );
    }
}
