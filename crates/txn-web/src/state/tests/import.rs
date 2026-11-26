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

mod editing_rows {
    use super::*;

    fn editing_first() -> ImportState {
        let mut state = loaded();
        state
            .apply(ImportAction::SetDefault("Checking".into()))
            .unwrap();
        state.apply(ImportAction::EditRow(0)).unwrap();
        state
    }

    #[test]
    fn edit_row_loads_its_values() {
        let state = editing_first();
        assert_eq!(
            state.editing_row.map(|(i, form)| (i, form.from)),
            Some((0, "Checking".into()))
        );
    }

    #[test]
    fn saving_a_typed_account_fills_the_row() {
        let mut state = editing_first();
        state
            .apply(ImportAction::RowField(RowField::To, "Starbucks".into()))
            .unwrap();
        state.apply(ImportAction::SaveRow).unwrap();
        assert_eq!(
            (
                state.editing_row.is_none(),
                state.session.map(|s| s.account(0, Side::To))
            ),
            (true, Some(Filled::File("Starbucks".into())))
        );
    }

    #[test]
    fn bad_date_is_an_error_and_editing_continues() {
        let mut state = editing_first();
        state
            .apply(ImportAction::RowField(RowField::Date, "soon".into()))
            .unwrap();
        assert_eq!(
            (
                state.apply(ImportAction::SaveRow),
                state.editing_row.is_some()
            ),
            (Err("Row 2: \"soon\" is not a date".into()), true)
        );
    }

    #[test]
    fn cancel_keeps_the_row() {
        let mut state = editing_first();
        state
            .apply(ImportAction::RowField(RowField::Memo, "Changed".into()))
            .unwrap();
        state.apply(ImportAction::CancelRow).unwrap();
        assert_eq!(
            state.session.map(|s| s.rows()[0].memo.clone()),
            Some("STARBUCKS".into())
        );
    }
}

mod renaming_rows {
    use super::*;

    const SHOPS: &str = "Date,Description,Amount\n\
        11/3/2026,AMAZON MKTP US,-5\n\
        11/4/2026,Amazon.com,-6\n\
        11/5/2026,Coffee,-7\n";

    fn typed(pattern: &str) -> ImportState {
        let mut state = ImportState::default();
        load(&mut state, SHOPS);
        for action in [
            ImportAction::ToggleRename,
            ImportAction::RenamePattern(pattern.into()),
            ImportAction::RenameDescription("Amazon".into()),
        ] {
            state.apply(action).unwrap();
        }
        state
    }

    #[test]
    fn note_previews_matching_rows() {
        assert_eq!(
            typed("amazon.*").rename_note(),
            Some(Ok(
                "Matches 2 rows: \"AMAZON MKTP US\", \"Amazon.com\"".into()
            ))
        );
    }

    #[test]
    fn renaming_changes_rows_and_closes_the_panel() {
        let mut state = typed("amazon.*");
        let message = state.rename_rows();
        let memos: Vec<String> = state
            .session
            .as_ref()
            .map(|s| s.rows().iter().map(|r| r.memo.clone()).collect())
            .unwrap_or_default();
        assert_eq!(
            (message, memos, state.renaming),
            (
                Ok("Changed the description of 2 rows to \"Amazon\"".into()),
                vec!["Amazon".into(), "Amazon".into(), "Coffee".into()],
                None
            )
        );
    }

    #[test]
    fn no_match_keeps_the_panel_open() {
        let mut state = typed("netflix");
        assert_eq!(
            (state.rename_rows(), state.renaming.is_some()),
            (Err("No description matches the pattern".into()), true)
        );
    }
}
