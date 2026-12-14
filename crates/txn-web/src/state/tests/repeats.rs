use serde_json::json;
use txn_core::schedule::Interval;
use txn_core::{RepeatForm, SortDirection};

use super::*;
use crate::state::api::Method;
use crate::state::tests::fixtures::{body_json, data, date, rent_repeat};

#[test]
fn edit_prefills_form() {
    assert_eq!(
        RepeatEditor::edit(&rent_repeat()).form,
        RepeatForm::from_repeat(&rent_repeat())
    );
}

#[test]
fn title_is_edit_repeat() {
    assert_eq!(RepeatEditor::title(), "Edit Repeat");
}

#[test]
fn unit_label_changes_unit() {
    let mut editor = RepeatEditor::edit(&rent_repeat());
    editor.apply(RepeatAction::Unit("Week".into()));
    assert_eq!(editor.form.unit, Interval::Week);
}

#[test]
fn unknown_unit_is_ignored() {
    let mut editor = RepeatEditor::edit(&rent_repeat());
    editor.apply(RepeatAction::Unit("Fortnight".into()));
    assert_eq!(editor.form.unit, Interval::Month);
}

#[test]
fn save_puts_to_repeat() {
    let mut editor = RepeatEditor::edit(&rent_repeat());
    editor.apply(RepeatAction::Amount("1250".into()));
    let request = editor.save_request().unwrap();
    assert_eq!(
        (request.method, request.path.as_str()),
        (Method::Put, "/api/repeats/3")
    );
}

#[test]
fn save_sends_amount_and_rule() {
    let mut editor = RepeatEditor::edit(&rent_repeat());
    editor.apply(RepeatAction::Amount("1250".into()));
    editor.apply(RepeatAction::Until("12/31/2027".into()));
    let body = body_json(editor.save_request().unwrap().body.as_deref());
    assert_eq!(body["transaction"]["amount"], json!(125_000));
    assert_eq!(body["rule"]["until"], json!("2027-12-31"));
}

#[test]
fn save_without_from_is_a_form_error() {
    let mut editor = RepeatEditor::edit(&rent_repeat());
    editor.apply(RepeatAction::From(String::new()));
    assert!(matches!(editor.save_request(), Err(UiError::Form(_))));
}

#[test]
fn note_reports_bad_period() {
    let mut editor = RepeatEditor::edit(&rent_repeat());
    editor.apply(RepeatAction::Every("0".into()));
    assert!(editor.note(date(2026, 12, 14)).is_err());
}

#[test]
fn sorted_header_has_arrow() {
    assert_eq!(
        repeat_header(RepeatView::default(), RepeatColumn::Memo),
        "Memo ▲"
    );
}

#[test]
fn other_header_is_plain() {
    assert_eq!(
        repeat_header(RepeatView::default(), RepeatColumn::Next),
        "Next"
    );
}

#[test]
fn descending_header_has_down_arrow() {
    let view = RepeatView {
        sort: RepeatColumn::Amount,
        direction: SortDirection::Descending,
    };
    assert_eq!(repeat_header(view, RepeatColumn::Amount), "Amount ▼");
}

#[test]
fn delete_prompt_counts_upcoming() {
    let mut snapshot = data();
    let repeat = rent_repeat();
    snapshot.repeats = vec![repeat.clone()];
    for (id, day) in [(20, 5), (21, 6)] {
        let mut txn = snapshot.transactions[0].clone();
        txn.id = txn_core::TransactionId(id);
        txn.date = date(2027, 1, day);
        txn.repeat = Some(repeat.id);
        snapshot.transactions.push(txn);
    }
    assert_eq!(
        delete_prompt(&snapshot, &repeat, date(2026, 12, 14)),
        messages::confirm_delete_repeat(&repeat, 2)
    );
}
