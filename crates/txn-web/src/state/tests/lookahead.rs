use txn_core::lookahead::{DEFAULT_DAYS, MAX_DAYS};

use super::*;
use crate::state::tests::fixtures::{data, date};

fn typed(text: &str) -> LookaheadState {
    let mut state = LookaheadState::default();
    state.set_text(text.to_owned());
    state
}

mod defaults {
    use super::*;

    #[test]
    fn days_start_at_fourteen() {
        assert_eq!(LookaheadState::default().days, DEFAULT_DAYS);
    }

    #[test]
    fn text_starts_as_fourteen() {
        assert_eq!(LookaheadState::default().text, "14");
    }

    #[test]
    fn no_error_at_first() {
        assert_eq!(LookaheadState::default().error_text(), None);
    }
}

mod typing {
    use super::*;

    #[test]
    fn valid_value_is_applied() {
        assert_eq!(typed("30").days, 30);
    }

    #[test]
    fn surrounding_spaces_are_ignored() {
        assert_eq!(typed(" 7 ").days, 7);
    }

    #[test]
    fn maximum_is_accepted() {
        assert_eq!(typed("365").days, MAX_DAYS);
    }

    #[test]
    fn typed_text_is_kept() {
        assert_eq!(typed("abc").text, "abc");
    }

    #[test]
    fn invalid_value_keeps_previous_days() {
        let mut state = typed("30");
        state.set_text("0".to_owned());
        assert_eq!(state.days, 30);
    }

    #[test]
    fn invalid_value_reports_error() {
        assert_eq!(
            typed("366").error_text().as_deref(),
            Some("Days must be a whole number from 1 to 365")
        );
    }

    #[test]
    fn blank_value_reports_error() {
        assert!(typed("").error_text().is_some());
    }

    #[test]
    fn valid_value_clears_error() {
        let mut state = typed("x");
        state.set_text("5".to_owned());
        assert_eq!(state.error_text(), None);
    }
}

mod table {
    use super::*;

    #[test]
    fn has_a_row_per_day_including_today() {
        let table = typed("3").table(&data(), date(2026, 11, 25));
        assert_eq!(table.rows.len(), 4);
    }

    #[test]
    fn starts_today() {
        let table = LookaheadState::default().table(&data(), date(2026, 11, 25));
        assert_eq!(
            table.rows.first().map(|row| row.date),
            Some(date(2026, 11, 25))
        );
    }

    #[test]
    fn uses_previous_days_while_input_is_invalid() {
        let table = typed("nope").table(&data(), date(2026, 11, 25));
        assert_eq!(table.rows.len(), 15);
    }

    #[test]
    fn shows_only_tracked_accounts() {
        let table = LookaheadState::default().table(&data(), date(2026, 11, 25));
        assert!(table.accounts.iter().all(|account| account.tracked));
    }
}

mod reload {
    use super::*;
    use crate::state::tests::fixtures::account;

    #[test]
    fn typed_days_are_kept_for_a_reloaded_snapshot() {
        let state = typed("3");
        let mut reloaded = data();
        reloaded.accounts.push(account(9, "Savings", true));
        assert_eq!(state.table(&reloaded, date(2026, 11, 25)).rows.len(), 4);
    }

    #[test]
    fn reloaded_snapshot_shows_new_accounts() {
        let state = typed("3");
        let mut reloaded = data();
        reloaded.accounts.push(account(9, "Savings", true));
        let table = state.table(&reloaded, date(2026, 11, 25));
        assert!(table.accounts.iter().any(|a| a.name == "Savings"));
    }
}
