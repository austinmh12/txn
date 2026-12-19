use serde_json::json;
use txn_core::{AccountId, LowBalanceLimit, Money};

use super::*;
use crate::state::api::Method;
use crate::state::tests::fixtures::{body_json, checking, data, date, grid};

fn today() -> NaiveDate {
    date(2026, 11, 20)
}

fn limited(cents: i64) -> Snapshot {
    let mut data = data();
    data.low_balance_limits = vec![LowBalanceLimit {
        account: AccountId(1),
        limit: Money::from_cents(cents),
    }];
    data
}

fn open() -> LowBalanceDialog {
    LowBalanceDialog::open(&checking(), &limited(50_000))
}

mod dialog {
    use super::*;

    #[test]
    fn prefills_the_current_limit() {
        assert_eq!(open().form.limit, "500.00");
    }

    #[test]
    fn starts_blank_without_a_limit() {
        assert_eq!(LowBalanceDialog::open(&checking(), &data()).form.limit, "");
    }

    #[test]
    fn title_names_the_account() {
        assert_eq!(open().title(), "Low balance: Empower Checking");
    }

    #[test]
    fn tracked_account_has_no_note() {
        assert_eq!(open().note(), None);
    }

    #[test]
    fn untracked_account_says_it_never_warns() {
        let dialog = LowBalanceDialog::open(&grid(), &data());
        assert_eq!(dialog.note(), Some(messages::LOW_BALANCE_UNTRACKED));
    }

    #[test]
    fn save_puts_the_limit() {
        let mut dialog = open();
        dialog.set_limit("250".into());
        let call = dialog.save().unwrap();
        assert_eq!(
            (
                call.request.method,
                call.request.path.as_str(),
                body_json(call.request.body.as_deref())
            ),
            (
                Method::Put,
                "/api/accounts/1/low-balance",
                json!({ "limit": 25_000 })
            )
        );
    }

    #[test]
    fn save_reports_the_new_limit() {
        let mut dialog = open();
        dialog.set_limit("250".into());
        assert_eq!(
            dialog.save().unwrap().message,
            "Warns when \"Empower Checking\" drops below $250.00"
        );
    }

    #[test]
    fn blank_removes_the_limit() {
        let mut dialog = open();
        dialog.set_limit(" ".into());
        let call = dialog.save().unwrap();
        assert_eq!(
            (body_json(call.request.body.as_deref()), call.message),
            (
                json!({ "limit": null }),
                "No low-balance warning for \"Empower Checking\"".to_owned()
            )
        );
    }

    #[test]
    fn bad_amount_is_refused_with_the_message() {
        let mut dialog = open();
        dialog.set_limit("lots".into());
        let error = dialog.save().unwrap_err();
        dialog.refuse(&error);
        assert_eq!(
            dialog.error.as_deref(),
            Some(messages::LOW_BALANCE_BAD_AMOUNT)
        );
    }

    #[test]
    fn typing_clears_the_error() {
        let mut dialog = open();
        dialog.error = Some("x".into());
        dialog.set_limit("1".into());
        assert_eq!(dialog.error, None);
    }
}

mod warnings {
    use super::*;

    #[test]
    fn summary_lists_a_drop_inside_the_window() {
        assert_eq!(
            warning_lines(&limited(50_000), today(), 14),
            [
                "Empower Checking drops to $277.19 on 11/30/2026 (in 10 days), below its $500.00 limit"
            ]
        );
    }

    #[test]
    fn summary_ignores_a_drop_after_the_window() {
        assert_eq!(
            warning_lines(&limited(50_000), today(), 5),
            Vec::<String>::new()
        );
    }

    #[test]
    fn nothing_without_limits() {
        assert_eq!(warning_lines(&data(), today(), 14), Vec::<String>::new());
    }

    #[test]
    fn cell_below_the_limit_is_low() {
        let data = limited(50_000);
        let table = Lookahead::build(&data.accounts, &data.transactions, today(), 14);
        let column = table
            .accounts
            .iter()
            .position(|a| a.id == AccountId(1))
            .unwrap();
        assert_eq!(
            (
                cell_class(&table, 9, column, &data),
                cell_class(&table, 10, column, &data)
            ),
            (None, Some("low"))
        );
    }
}
