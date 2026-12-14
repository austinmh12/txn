use txn_core::{EntryForm, FormError, TransactionId};

use super::*;
use crate::state::api::Method;
use crate::state::tests::fixtures::{body_json, checking, date, grid, spotify, txn};

fn today() -> chrono::NaiveDate {
    date(2026, 11, 24)
}

fn filled() -> EntryState {
    let mut state = EntryState::new(today());
    for action in [
        EntryAction::Memo("Nat Grid".into()),
        EntryAction::Amount("200.817".into()),
        EntryAction::From("Empower Checking".into()),
        EntryAction::To("Nat Grid".into()),
    ] {
        state.apply(action, &[]);
    }
    state
}

mod entry_state {
    use super::*;

    #[test]
    fn new_form_is_titled_new_transaction() {
        assert_eq!(EntryState::new(today()).title(), "New Transaction");
    }

    #[test]
    fn editing_form_is_titled_edit_transaction() {
        let t = txn(9, today(), "Gas", 4000, &checking(), &grid());
        assert_eq!(EntryState::editing(&t).title(), "Edit Transaction");
    }

    #[test]
    fn editing_prefills_from_transaction() {
        let t = txn(9, today(), "Gas", 4000, &checking(), &grid());
        assert_eq!(
            EntryState::editing(&t).form,
            EntryForm::from_transaction(&t)
        );
    }

    #[test]
    fn editing_remembers_transaction_id() {
        let t = txn(9, today(), "Gas", 4000, &checking(), &grid());
        assert_eq!(EntryState::editing(&t).editing, Some(TransactionId(9)));
    }
}

mod apply {
    use super::*;

    #[test]
    fn memo_matching_bill_auto_fills_amount() {
        let mut state = EntryState::new(today());
        state.apply(EntryAction::Memo("spotify".into()), &[spotify()]);
        assert_eq!(state.form.amount, "21.99");
    }

    #[test]
    fn memo_matching_bill_auto_fills_from_account() {
        let mut state = EntryState::new(today());
        state.apply(EntryAction::Memo("Spotify".into()), &[spotify()]);
        assert_eq!(state.form.from_account, "Empower Checking");
    }

    #[test]
    fn valid_date_replaces_date() {
        let mut state = EntryState::new(today());
        state.apply(EntryAction::Date("2026-12-01".into()), &[]);
        assert_eq!(state.form.date, date(2026, 12, 1));
    }

    #[test]
    fn invalid_date_keeps_previous_date() {
        let mut state = EntryState::new(today());
        state.apply(EntryAction::Date(String::new()), &[]);
        assert_eq!(state.form.date, today());
    }

    #[test]
    fn round_amount_rounds_to_two_decimals() {
        let mut state = filled();
        state.apply(EntryAction::RoundAmount, &[]);
        assert_eq!(state.form.amount, "200.82");
    }

    #[test]
    fn category_sets_text_as_typed() {
        let mut state = filled();
        state.apply(EntryAction::Category("Groc".into()), &[]);
        assert_eq!(state.form.category, "Groc");
    }

    #[test]
    fn memo_matching_bill_auto_fills_category_name() {
        let mut state = EntryState::new(today());
        state.apply(EntryAction::Memo("Spotify".into()), &[spotify()]);
        assert_eq!(state.form.category, spotify().category.name);
    }

    #[test]
    fn from_sets_account_text() {
        assert_eq!(filled().form.from_account, "Empower Checking");
    }

    #[test]
    fn to_sets_account_text() {
        assert_eq!(filled().form.to_account, "Nat Grid");
    }
}

mod save_request {
    use super::*;

    #[test]
    fn new_entry_posts_to_transactions() {
        let request = filled().save_request().unwrap();
        assert_eq!(
            (request.method, request.path.as_str()),
            (Method::Post, "/api/transactions")
        );
    }

    #[test]
    fn blank_category_is_sent_blank_for_the_server_to_save_as_other() {
        let request = filled().save_request().unwrap();
        assert_eq!(
            body_json(request.body.as_deref())["category"],
            serde_json::json!("")
        );
    }

    #[test]
    fn sends_new_category_name_trimmed() {
        let mut state = filled();
        state.apply(EntryAction::Category("  Groceries ".into()), &[]);
        let request = state.save_request().unwrap();
        assert_eq!(
            body_json(request.body.as_deref())["category"],
            serde_json::json!("Groceries")
        );
    }

    #[test]
    fn editing_sends_existing_category_name() {
        let t = txn(9, today(), "Gas", 4000, &checking(), &grid());
        let request = EntryState::editing(&t).save_request().unwrap();
        assert_eq!(
            body_json(request.body.as_deref())["category"],
            serde_json::json!(t.category.name)
        );
    }

    #[test]
    fn new_entry_sends_rounded_amount() {
        let request = filled().save_request().unwrap();
        assert_eq!(
            body_json(request.body.as_deref())["amount"],
            serde_json::json!(20_082)
        );
    }

    #[test]
    fn editing_puts_to_transaction() {
        let t = txn(9, today(), "Gas", 4000, &checking(), &grid());
        let request = EntryState::editing(&t).save_request().unwrap();
        assert_eq!(
            (request.method, request.path.as_str()),
            (Method::Put, "/api/transactions/9")
        );
    }

    #[test]
    fn invalid_form_is_form_error() {
        let mut state = filled();
        state.apply(EntryAction::To("empower checking".into()), &[]);
        assert!(matches!(
            state.save_request(),
            Err(UiError::Form(FormError::Validation(_)))
        ));
    }
}

mod saved {
    use super::*;

    #[test]
    fn clears_fields_but_keeps_date() {
        let mut state = filled();
        state.apply(EntryAction::Date("2026-12-01".into()), &[]);
        state.saved();
        assert_eq!(state, EntryState::new(date(2026, 12, 1)));
    }

    #[test]
    fn leaves_edit_mode() {
        let t = txn(9, today(), "Gas", 4000, &checking(), &grid());
        let mut state = EntryState::editing(&t);
        state.saved();
        assert_eq!(state.editing, None);
    }
}

mod clear {
    use super::*;

    #[test]
    fn resets_filled_form_to_new_state_dated_today() {
        let mut state = filled();
        state.apply(EntryAction::Date("2026-12-01".into()), &[]);
        state.clear(today());
        assert_eq!(state, EntryState::new(today()));
    }

    #[test]
    fn turns_repeat_off() {
        let mut state = filled();
        state.apply(EntryAction::Repeat("Week".into()), &[]);
        state.apply(EntryAction::Every("2".into()), &[]);
        state.apply(EntryAction::Until("2026-12-31".into()), &[]);
        state.clear(today());
        assert_eq!(state, EntryState::new(today()));
    }

    #[test]
    fn forgets_applied_bill() {
        let mut state = EntryState::new(today());
        state.apply(EntryAction::Memo("Spotify".into()), &[spotify()]);
        state.clear(today());
        assert_eq!(state, EntryState::new(today()));
    }

    #[test]
    fn memo_matching_bill_auto_fills_again_after_clear() {
        let mut state = EntryState::new(today());
        state.apply(EntryAction::Memo("Spotify".into()), &[spotify()]);
        state.clear(today());
        state.apply(EntryAction::Memo("Spotify".into()), &[spotify()]);
        assert_eq!(state.form.amount, "21.99");
    }

    #[test]
    fn leaves_edit_mode() {
        let t = txn(9, date(2026, 12, 1), "Gas", 4000, &checking(), &grid());
        let mut state = EntryState::editing(&t);
        state.clear(today());
        assert_eq!(state, EntryState::new(today()));
    }
}

mod saved_message {
    use super::*;

    #[test]
    fn new_entry_says_saved() {
        let t = txn(9, today(), "Nat Grid", 20_082, &checking(), &grid());
        assert_eq!(
            EntryState::new(today()).saved_message(&t),
            "Saved transaction \"Nat Grid\" ($200.82)"
        );
    }

    #[test]
    fn edit_says_updated() {
        let t = txn(9, today(), "Nat Grid", 20_082, &checking(), &grid());
        assert_eq!(
            EntryState::editing(&t).saved_message(&t),
            "Updated transaction \"Nat Grid\" ($200.82)"
        );
    }
}

mod repeating {
    use txn_core::schedule::Interval;

    use super::*;

    fn weekly() -> EntryState {
        let mut state = filled();
        state.apply(EntryAction::Date("2026-12-10".into()), &[]);
        state.apply(EntryAction::Repeat("Week".into()), &[]);
        state
    }

    #[test]
    fn repeat_select_sets_the_interval() {
        assert_eq!(weekly().form.repeat, Some(Interval::Week));
    }

    #[test]
    fn blank_repeat_turns_it_off() {
        let mut state = weekly();
        state.apply(EntryAction::Repeat(String::new()), &[]);
        assert_eq!(state.form.repeat, None);
    }

    #[test]
    fn repeating_save_posts_a_repeat() {
        let Ok(EntrySubmit::Repeat(request)) = weekly().submit_request() else {
            panic!("not a repeat");
        };
        assert_eq!(
            (request.method, request.path.as_str()),
            (Method::Post, "/api/repeats")
        );
    }

    #[test]
    fn until_limits_the_dates() {
        let mut state = weekly();
        state.apply(EntryAction::Until("2026-12-17".into()), &[]);
        let Ok(EntrySubmit::Repeat(request)) = state.submit_request() else {
            panic!("not a repeat");
        };
        assert_eq!(
            body_json(request.body.as_deref())["rule"]["until"],
            serde_json::json!("2026-12-17")
        );
    }

    #[test]
    fn single_save_posts_one_transaction() {
        assert!(matches!(
            filled().submit_request(),
            Ok(EntrySubmit::One(request)) if request.path == "/api/transactions"
        ));
    }

    #[test]
    fn bad_period_is_a_form_error() {
        let mut state = weekly();
        state.apply(EntryAction::Every("0".into()), &[]);
        assert!(matches!(
            state.submit_request(),
            Err(UiError::Form(FormError::Schedule(_)))
        ));
    }
}

mod balance_check {
    use txn_core::BalanceCheck;

    use super::*;

    #[test]
    fn actions_fill_and_round_the_check() {
        let mut check = BalanceCheck::default();
        apply_check(&mut check, CheckAction::Account("Checking".into()));
        apply_check(&mut check, CheckAction::Amount("12.345".into()));
        apply_check(&mut check, CheckAction::RoundAmount);
        assert_eq!(
            check,
            BalanceCheck {
                account: "Checking".into(),
                amount: "12.35".into()
            }
        );
    }
}

#[test]
fn cleared_actions_set_the_marks() {
    let mut state = EntryState::new(today());
    state.apply(EntryAction::FromCleared(true), &[]);
    state.apply(EntryAction::ToCleared(true), &[]);
    assert_eq!(
        (state.form.from_cleared, state.form.to_cleared),
        (true, true)
    );
}
