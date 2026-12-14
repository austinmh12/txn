use serde_json::json;

use super::*;
use crate::state::api::Method;
use crate::state::tests::fixtures::{body_json, data, date};

fn filled(account: &str, balance: &str) -> ReconcileDialog {
    let mut dialog = ReconcileDialog::open(date(2026, 11, 24));
    let snap = data();
    dialog.apply(ReconcileAction::Account(account.into()), &snap);
    dialog.apply(ReconcileAction::Balance(balance.into()), &snap);
    dialog
}

#[test]
fn opens_dated_today_on_step_one() {
    let dialog = ReconcileDialog::open(date(2026, 11, 24));
    assert_eq!(
        (dialog.form.statement_date.as_str(), dialog.step),
        ("11/24/2026", Step::Setup)
    );
}

#[test]
fn continue_with_unknown_account_shows_the_error() {
    let mut dialog = filled("Nowhere", "1");
    dialog.apply(ReconcileAction::Continue, &data());
    assert_eq!(
        dialog.error.as_deref(),
        Some("No account called \"Nowhere\"")
    );
}

#[test]
fn continue_with_bad_balance_stays_on_step_one() {
    let mut dialog = filled("Empower Checking", "lots");
    dialog.apply(ReconcileAction::Continue, &data());
    assert_eq!(dialog.step, Step::Setup);
}

#[test]
fn continue_moves_to_ticking() {
    let mut dialog = filled("Empower Checking", "0");
    dialog.apply(ReconcileAction::Continue, &data());
    assert!(matches!(dialog.step, Step::Ticking(_)));
}

#[test]
fn back_keeps_the_typed_fields() {
    let mut dialog = filled("Empower Checking", "12");
    dialog.apply(ReconcileAction::Continue, &data());
    dialog.apply(ReconcileAction::Back, &data());
    assert_eq!(
        (dialog.step.clone(), dialog.form.statement_balance.as_str()),
        (Step::Setup, "12")
    );
}

#[test]
fn finish_is_unavailable_on_step_one() {
    assert!(filled("Empower Checking", "0").finish_request().is_none());
}

#[test]
fn finish_is_unavailable_while_unbalanced() {
    let mut dialog = filled("Empower Checking", "123456");
    dialog.apply(ReconcileAction::Continue, &data());
    assert!(dialog.finish_request().is_none());
}

#[test]
fn finish_posts_the_ticked_transactions_when_balanced() {
    let mut dialog = filled("Empower Checking", "799.18");
    dialog.apply(ReconcileAction::Continue, &data());
    dialog.apply(ReconcileAction::TickAll, &data());
    let request = dialog.finish_request().unwrap().unwrap();
    assert_eq!(
        (
            request.method,
            request.path,
            body_json(request.body.as_deref())["transactions"].clone()
        ),
        (
            Method::Post,
            "/api/accounts/1/reconcile".to_owned(),
            json!([1, 2])
        )
    );
}

#[test]
fn finished_message_is_none_on_step_one() {
    assert_eq!(filled("Empower Checking", "0").finished(1), None);
}
