use txn_core::import::{Filled, Side};

use super::*;
use crate::state::api::Method;
use crate::state::tests::fixtures::data;

const BANK: &str = "Date,Description,Amount,Balance\n\
    11/3/2026,STARBUCKS,-5.40,100.00\n\
    11/4/2026,PAYROLL,1500.00,1600.00\n";

fn load(state: &mut ImportState, text: &str) {
    state
        .apply(ImportAction::Loaded {
            name: "bank.csv".into(),
            text: text.into(),
        })
        .unwrap();
}

fn loaded() -> ImportState {
    let mut state = ImportState::default();
    load(&mut state, BANK);
    state
}

fn missing(state: &ImportState) -> Option<usize> {
    state.session.as_ref().map(ImportSession::missing_count)
}

#[test]
fn loading_a_file_starts_a_session() {
    let state = loaded();
    assert_eq!(
        (state.file_name.as_deref(), missing(&state)),
        (Some("bank.csv"), Some(4))
    );
}

#[test]
fn file_without_required_columns_lists_problems() {
    let mut state = ImportState::default();
    load(&mut state, "Date,Amount\n11/3/2026,1\n");
    assert_eq!((state.session.is_none(), state.problems.len()), (true, 1));
}

#[test]
fn unreadable_file_is_reported() {
    let mut state = ImportState::default();
    state
        .apply(ImportAction::ReadFailed {
            name: "x.csv".into(),
            error: "denied".into(),
        })
        .unwrap();
    assert_eq!(state.problems, ["Could not read \"x.csv\": denied"]);
}

#[test]
fn default_account_typed_before_loading_still_applies() {
    let mut state = ImportState::default();
    state
        .apply(ImportAction::SetDefault("Checking".into()))
        .unwrap();
    load(&mut state, BANK);
    assert_eq!(missing(&state), Some(2));
}

#[test]
fn use_answer_fills_the_current_question_and_clears_the_box() {
    let mut state = loaded();
    state
        .apply(ImportAction::SetAnswer("Checking".into()))
        .unwrap();
    state.apply(ImportAction::UseAnswer).unwrap();
    let filled = state.session.as_ref().unwrap().account(0, Side::From);
    assert_eq!(
        (filled, state.answer.as_str()),
        (Filled::Typed("Checking".into()), "")
    );
}

#[test]
fn blank_answer_is_an_error() {
    assert_eq!(
        loaded().apply(ImportAction::UseAnswer),
        Err("Account is required".into())
    );
}

#[test]
fn skip_uses_the_description() {
    let mut state = loaded();
    state.apply(ImportAction::Skip).unwrap();
    assert_eq!(
        state.session.unwrap().account(0, Side::From),
        Filled::Memo("STARBUCKS".into())
    );
}

#[test]
fn skip_all_answers_everything() {
    let mut state = loaded();
    state.apply(ImportAction::SkipAll).unwrap();
    assert_eq!(missing(&state), Some(0));
}

#[test]
fn import_request_posts_the_batch() {
    let mut state = loaded();
    state
        .apply(ImportAction::SetDefault("Checking".into()))
        .unwrap();
    state.apply(ImportAction::SkipAll).unwrap();
    let (request, duplicates) = state.import_request(&data()).unwrap();
    let request = request.unwrap();
    assert_eq!(
        (request.method, request.path.as_str(), duplicates),
        (Method::Post, "/api/transactions/import", 0)
    );
}

#[test]
fn import_request_with_missing_accounts_is_refused() {
    let mut state = loaded();
    assert_eq!(
        state.import_request(&data()).map(|(_, d)| d),
        Err("4 rows still need an account".into())
    );
}

#[test]
fn import_without_a_file_is_refused() {
    assert_eq!(
        ImportState::default()
            .import_request(&data())
            .map(|(_, d)| d),
        Err("Choose a CSV file first".into())
    );
}

#[test]
fn imported_clears_the_file() {
    let mut state = loaded();
    state.apply(ImportAction::Imported).unwrap();
    assert_eq!((state.session, state.file_name), (None, None));
}
