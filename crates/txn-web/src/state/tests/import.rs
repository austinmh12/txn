use txn_core::bulk::AmountRule;
use txn_core::import::{Field, Filled, ImportDraft, Side};

use super::*;
use crate::state::api::Method;
use crate::state::tests::fixtures::data;

const BANK: &str = "Date,Description,Amount,Balance\n\
    11/3/2026,STARBUCKS,-5.40,100.00\n\
    11/4/2026,PAYROLL,1500.00,1600.00\n";

/// Line 3 has an unreadable date, line 4 an unreadable amount.
const MESSY: &str = "Date,Description,Amount\n\
    11/3/2026,STARBUCKS,-5.40\n\
    soon,LUNCH,-12.00\n\
    11/5/2026,BOOKS,abc\n";

fn apply(state: &mut ImportState, action: ImportAction) {
    state.apply(action).unwrap();
}

fn picked(text: &str) -> ImportState {
    let mut state = ImportState::default();
    apply(
        &mut state,
        ImportAction::Loaded {
            name: "bank.csv".into(),
            text: text.into(),
        },
    );
    state
}

fn load(state: &mut ImportState, text: &str) {
    apply(
        state,
        ImportAction::Loaded {
            name: "bank.csv".into(),
            text: text.into(),
        },
    );
    apply(state, ImportAction::LoadRows);
}

fn loaded() -> ImportState {
    let mut state = ImportState::default();
    load(&mut state, BANK);
    state
}

fn messy() -> ImportState {
    let mut state = ImportState::default();
    load(&mut state, MESSY);
    state
}

fn missing(state: &ImportState) -> Option<usize> {
    state.session.as_ref().map(ImportSession::missing_count)
}

fn bad_lines(state: &ImportState) -> Vec<usize> {
    state
        .session
        .as_ref()
        .map(|s| s.bad_rows().iter().map(|b| b.line).collect())
        .unwrap_or_default()
}

fn memos(state: &ImportState) -> Vec<String> {
    state
        .session
        .as_ref()
        .map(|s| s.rows().iter().map(|r| r.memo.clone()).collect())
        .unwrap_or_default()
}

mod choosing_a_file {
    use super::*;

    #[test]
    fn picking_a_file_shows_the_mapping_before_loading_rows() {
        let state = picked(BANK);
        assert_eq!(
            (
                state.file_name.as_deref(),
                state.table.is_some(),
                state.session.is_none()
            ),
            (Some("bank.csv"), true, true)
        );
    }

    #[test]
    fn picking_a_file_with_a_header_detects_columns() {
        let state = picked(BANK);
        assert_eq!(state.columns.get(Field::Amount), Some(2));
    }

    #[test]
    fn unreadable_csv_is_shown_as_a_file_error() {
        let state = picked("");
        assert_eq!(
            (state.file_error.as_deref(), state.table.is_none()),
            (Some("The file is empty"), true)
        );
    }

    #[test]
    fn a_file_that_could_not_be_read_is_reported() {
        let mut state = ImportState::default();
        apply(
            &mut state,
            ImportAction::ReadFailed {
                name: "x.csv".into(),
                error: "denied".into(),
            },
        );
        assert_eq!(state.problems, ["Could not read \"x.csv\": denied"]);
    }

    #[test]
    fn a_failed_read_keeps_the_current_import() {
        let mut state = loaded();
        apply(
            &mut state,
            ImportAction::ReadFailed {
                name: "x.csv".into(),
                error: "denied".into(),
            },
        );
        assert_eq!(
            (state.file_name.as_deref(), state.session.is_some()),
            (Some("bank.csv"), true)
        );
    }

    #[test]
    fn picking_another_file_asks_first() {
        assert!(loaded().replace_prompt().is_some());
    }

    #[test]
    fn picking_the_first_file_does_not_ask() {
        assert_eq!(ImportState::default().replace_prompt(), None);
    }
}

mod options {
    use super::*;

    #[test]
    fn header_is_on_by_default() {
        assert!(ImportState::default().options.has_header);
    }

    #[test]
    fn turning_the_header_off_keeps_the_mapping() {
        let mut state = picked(BANK);
        apply(&mut state, ImportAction::SetHeader(false));
        assert_eq!(
            (state.columns.get(Field::Date), state.options.has_header),
            (Some(0), false)
        );
    }

    #[test]
    fn turning_the_header_off_names_columns_by_number() {
        let mut state = picked(BANK);
        apply(&mut state, ImportAction::SetHeader(false));
        assert_eq!(
            state.table.map(|t| t.column_names()[0].clone()),
            Some("Column 1".into())
        );
    }

    #[test]
    fn turning_the_header_on_detects_columns_again() {
        let mut state = picked(BANK);
        apply(&mut state, ImportAction::SetColumn(Field::Date, Some(3)));
        apply(&mut state, ImportAction::SetHeader(false));
        apply(&mut state, ImportAction::SetHeader(true));
        assert_eq!(state.columns.get(Field::Date), Some(0));
    }

    #[test]
    fn skip_rows_skips_records_after_the_header() {
        let mut state = picked(BANK);
        apply(&mut state, ImportAction::SetSkip("1".into()));
        assert_eq!(state.table.map(|t| t.records().len()), Some(1));
    }

    #[test]
    fn blank_skip_rows_means_zero() {
        let mut state = picked(BANK);
        apply(&mut state, ImportAction::SetSkip("1".into()));
        apply(&mut state, ImportAction::SetSkip(" ".into()));
        assert_eq!((state.options.skip_rows, state.skip_error()), (0, None));
    }

    #[test]
    fn invalid_skip_rows_shows_an_error() {
        let mut state = picked(BANK);
        apply(&mut state, ImportAction::SetSkip("-1".into()));
        assert_eq!(
            state.skip_error(),
            Some("Skip rows must be a whole number (0 or more)".into())
        );
    }

    #[test]
    fn invalid_skip_rows_keeps_the_last_valid_count() {
        let mut state = picked(BANK);
        apply(&mut state, ImportAction::SetSkip("1".into()));
        apply(&mut state, ImportAction::SetSkip("x".into()));
        assert_eq!(state.options.skip_rows, 1);
    }

    #[test]
    fn mapping_a_column_moves_it_from_another_field() {
        let mut state = picked(BANK);
        apply(
            &mut state,
            ImportAction::SetColumn(Field::Category, Some(1)),
        );
        assert_eq!(
            (
                state.columns.get(Field::Category),
                state.columns.get(Field::Description)
            ),
            (Some(1), None)
        );
    }
}

mod loading_rows {
    use super::*;

    #[test]
    fn load_rows_starts_a_session() {
        let state = loaded();
        assert_eq!(missing(&state), Some(4));
    }

    #[test]
    fn missing_required_columns_are_shown_inline() {
        let mut state = picked(BANK);
        apply(&mut state, ImportAction::SetColumn(Field::Amount, None));
        apply(&mut state, ImportAction::LoadRows);
        assert_eq!(
            (state.mapping_error.is_some(), state.session.is_none()),
            (true, true)
        );
    }

    #[test]
    fn a_file_without_rows_is_shown_inline() {
        let mut state = picked("Date,Description,Amount\n");
        apply(&mut state, ImportAction::LoadRows);
        assert_eq!(
            state.mapping_error.as_deref(),
            Some("The file has no transactions")
        );
    }

    #[test]
    fn unreadable_rows_become_bad_rows() {
        assert_eq!(bad_lines(&messy()), [3, 4]);
    }

    #[test]
    fn default_account_typed_before_loading_still_applies() {
        let mut state = ImportState::default();
        apply(&mut state, ImportAction::SetDefault("Checking".into()));
        load(&mut state, BANK);
        assert_eq!(missing(&state), Some(2));
    }

    #[test]
    fn rows_loaded_is_false_before_load_rows() {
        assert!(!picked(BANK).rows_loaded());
    }

    #[test]
    fn changing_options_after_loading_reloads_the_rows() {
        let mut state = loaded();
        apply(&mut state, ImportAction::SkipAll);
        apply(&mut state, ImportAction::SetSkip("1".into()));
        assert_eq!(
            (memos(&state), missing(&state)),
            (vec!["PAYROLL".to_owned()], Some(2))
        );
    }

    #[test]
    fn unmapping_a_required_column_after_loading_drops_the_rows() {
        let mut state = loaded();
        apply(&mut state, ImportAction::SetColumn(Field::Date, None));
        assert_eq!(
            (state.session.is_none(), state.mapping_error.is_some()),
            (true, true)
        );
    }

    #[test]
    fn changing_options_before_loading_does_not_load() {
        let mut state = picked(BANK);
        apply(&mut state, ImportAction::SetSkip("1".into()));
        assert!(state.session.is_none());
    }
}

mod bad_rows {
    use super::*;

    fn editing_first_bad() -> ImportState {
        let mut state = messy();
        apply(&mut state, ImportAction::EditBadRow(0));
        state
    }

    #[test]
    fn editing_a_bad_row_loads_its_text() {
        assert_eq!(
            editing_first_bad()
                .editing_bad
                .map(|(i, form)| (i, form.date)),
            Some((0, "soon".into()))
        );
    }

    #[test]
    fn a_fixed_row_joins_the_rows_in_file_order() {
        let mut state = editing_first_bad();
        apply(
            &mut state,
            ImportAction::BadRowField(RowField::Date, "11/4/2026".into()),
        );
        apply(&mut state, ImportAction::SaveBadRow);
        assert_eq!(
            (
                memos(&state),
                bad_lines(&state),
                state.editing_bad.is_none()
            ),
            (vec!["STARBUCKS".into(), "LUNCH".into()], vec![4], true)
        );
    }

    #[test]
    fn a_still_bad_row_stays_in_edit_with_its_problems() {
        let mut state = editing_first_bad();
        apply(
            &mut state,
            ImportAction::BadRowField(RowField::Amount, "lots".into()),
        );
        let result = state.apply(ImportAction::SaveBadRow);
        let problems = state.session.as_ref().map(|s| {
            let bad = &s.bad_rows()[0];
            (bad.has_problem(Field::Date), bad.has_problem(Field::Amount))
        });
        assert_eq!(
            (result, state.editing_bad.is_some(), problems),
            (
                Err("Row 3: \"soon\" is not a date; \"lots\" is not an amount".into()),
                true,
                Some((true, true))
            )
        );
    }

    #[test]
    fn removing_a_bad_row_drops_it() {
        let mut state = messy();
        apply(&mut state, ImportAction::RemoveBadRow(0));
        assert_eq!(bad_lines(&state), [4]);
    }

    #[test]
    fn removing_an_earlier_bad_row_keeps_editing_the_same_row() {
        let mut state = messy();
        apply(&mut state, ImportAction::EditBadRow(1));
        apply(&mut state, ImportAction::RemoveBadRow(0));
        assert_eq!(state.editing_bad.map(|(i, _)| i), Some(0));
    }

    #[test]
    fn removing_the_bad_row_being_edited_stops_editing() {
        let mut state = editing_first_bad();
        apply(&mut state, ImportAction::RemoveBadRow(0));
        assert_eq!(state.editing_bad, None);
    }

    #[test]
    fn cancel_keeps_the_bad_row_as_it_was() {
        let mut state = editing_first_bad();
        apply(
            &mut state,
            ImportAction::BadRowField(RowField::Date, "11/4/2026".into()),
        );
        apply(&mut state, ImportAction::CancelBadRow);
        assert_eq!(bad_lines(&state), [3, 4]);
    }

    #[test]
    fn fixing_a_row_before_the_edited_row_keeps_editing_it() {
        // Row 0 is STARBUCKS on line 2; the fixed line 3 lands after it.
        let mut state = messy();
        apply(&mut state, ImportAction::EditRow(0));
        apply(&mut state, ImportAction::EditBadRow(0));
        apply(
            &mut state,
            ImportAction::BadRowField(RowField::Date, "11/4/2026".into()),
        );
        apply(&mut state, ImportAction::SaveBadRow);
        assert_eq!(state.editing_row.map(|(i, _)| i), Some(0));
    }

    #[test]
    fn fixing_a_row_that_lands_before_the_edited_row_shifts_it() {
        let mut state = ImportState::default();
        load(
            &mut state,
            "Date,Description,Amount\nsoon,LUNCH,-1\n11/3/2026,STARBUCKS,-5\n",
        );
        apply(&mut state, ImportAction::EditRow(0));
        apply(&mut state, ImportAction::EditBadRow(0));
        apply(
            &mut state,
            ImportAction::BadRowField(RowField::Date, "11/2/2026".into()),
        );
        apply(&mut state, ImportAction::SaveBadRow);
        assert_eq!(state.editing_row.map(|(i, _)| i), Some(1));
    }

    #[test]
    fn the_page_says_how_many_rows_need_fixing() {
        assert_eq!(
            messy().bad_rows_note(),
            Some("2 rows need fixing before importing".into())
        );
    }

    #[test]
    fn one_bad_row_needs_fixing() {
        let mut state = messy();
        apply(&mut state, ImportAction::RemoveBadRow(0));
        assert_eq!(
            state.bad_rows_note(),
            Some("1 row needs fixing before importing".into())
        );
    }

    #[test]
    fn import_is_refused_while_bad_rows_remain() {
        let mut state = messy();
        apply(&mut state, ImportAction::SetDefault("Checking".into()));
        apply(&mut state, ImportAction::SkipAll);
        assert_eq!(
            state.import_request(&data()).map(|(_, d)| d),
            Err("2 rows can't be imported".into())
        );
    }
}

mod accounts {
    use super::*;

    #[test]
    fn use_answer_fills_the_current_question_and_clears_the_box() {
        let mut state = loaded();
        apply(&mut state, ImportAction::SetAnswer("Checking".into()));
        apply(&mut state, ImportAction::UseAnswer);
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
        apply(&mut state, ImportAction::Skip);
        assert_eq!(
            state.session.unwrap().account(0, Side::From),
            Filled::Memo("STARBUCKS".into())
        );
    }

    #[test]
    fn skip_all_fills_one_side_of_rows_without_accounts() {
        let mut state = loaded();
        apply(&mut state, ImportAction::SkipAll);
        // From and To can't both be the description, so To is still asked.
        assert_eq!(missing(&state), Some(2));
    }

    #[test]
    fn skip_all_with_a_default_answers_everything() {
        let mut state = loaded();
        apply(&mut state, ImportAction::SetDefault("Checking".into()));
        apply(&mut state, ImportAction::SkipAll);
        assert_eq!(missing(&state), Some(0));
    }
}

mod importing {
    use super::*;

    #[test]
    fn import_request_posts_the_batch() {
        let mut state = loaded();
        apply(&mut state, ImportAction::SetDefault("Checking".into()));
        apply(&mut state, ImportAction::SkipAll);
        let (request, duplicates) = state.import_request(&data()).unwrap();
        let request = request.unwrap();
        assert_eq!(
            (request.method, request.path.as_str(), duplicates),
            (Method::Post, "/api/transactions/import", 0)
        );
    }

    #[test]
    fn import_request_names_the_file_for_the_undo_label() {
        let mut state = loaded();
        apply(&mut state, ImportAction::SetDefault("Checking".into()));
        apply(&mut state, ImportAction::SkipAll);
        let expected = state.file_name.clone();
        assert!(expected.is_some());
        let request = state.import_request(&data()).unwrap().0.unwrap();
        let batch: txn_core::import::ImportBatch =
            serde_json::from_str(request.body.as_deref().unwrap()).unwrap();
        assert_eq!(batch.file_name, expected);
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
        apply(&mut state, ImportAction::Imported);
        assert_eq!(
            (state.session, state.file_name, state.source),
            (None, None, None)
        );
    }

    #[test]
    fn imported_keeps_the_default_account() {
        let mut state = loaded();
        apply(&mut state, ImportAction::SetDefault("Checking".into()));
        apply(&mut state, ImportAction::Imported);
        assert_eq!(state.default_account, "Checking");
    }
}

mod editing_rows {
    use super::*;

    fn editing_first() -> ImportState {
        let mut state = loaded();
        apply(&mut state, ImportAction::SetDefault("Checking".into()));
        apply(&mut state, ImportAction::EditRow(0));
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
        apply(
            &mut state,
            ImportAction::RowField(RowField::To, "Starbucks".into()),
        );
        apply(&mut state, ImportAction::SaveRow);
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
        apply(
            &mut state,
            ImportAction::RowField(RowField::Date, "soon".into()),
        );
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
        apply(
            &mut state,
            ImportAction::RowField(RowField::Memo, "Changed".into()),
        );
        apply(&mut state, ImportAction::CancelRow);
        assert_eq!(memos(&state)[0], "STARBUCKS");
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
            apply(&mut state, action);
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
        assert_eq!(
            (message, memos(&state), state.renaming),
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

mod drafts {
    use super::*;

    #[test]
    fn storage_key_is_namespaced_per_user() {
        assert_eq!(draft_storage_key("alice"), "txn-web.import-draft.alice");
    }

    #[test]
    fn storage_key_ignores_the_case_of_the_username() {
        assert_eq!(draft_storage_key("Alice"), draft_storage_key("aLICE"));
    }

    #[test]
    fn different_users_have_different_storage_keys() {
        assert_ne!(draft_storage_key("alice"), draft_storage_key("bob"));
    }

    #[test]
    fn no_file_means_no_draft() {
        assert_eq!(ImportState::default().draft(), None);
    }

    #[test]
    fn draft_before_loading_rows_has_no_session() {
        let draft = picked(BANK).draft();
        assert_eq!(
            draft.map(|d| (d.file_name, d.session.is_none())),
            Some(("bank.csv".into(), true))
        );
    }

    #[test]
    fn draft_keeps_the_options() {
        let mut state = picked(BANK);
        apply(&mut state, ImportAction::SetSkip("1".into()));
        assert_eq!(state.draft().map(|d| d.options.skip_rows), Some(1));
    }

    #[test]
    fn restoring_a_draft_gives_the_same_session() {
        let mut state = messy();
        apply(&mut state, ImportAction::SetDefault("Checking".into()));
        apply(&mut state, ImportAction::Skip);
        let json = state.draft().unwrap().to_json();
        let (restored, _) = ImportState::restore(&json).unwrap();
        assert_eq!(restored.session, state.session);
    }

    #[test]
    fn restoring_a_draft_brings_back_the_default_account() {
        let mut state = loaded();
        apply(&mut state, ImportAction::SetDefault("Checking".into()));
        let json = state.draft().unwrap().to_json();
        let (restored, _) = ImportState::restore(&json).unwrap();
        assert_eq!(restored.default_account, "Checking");
    }

    #[test]
    fn restoring_a_draft_before_loading_shows_the_mapping() {
        let mut state = picked(BANK);
        apply(&mut state, ImportAction::SetHeader(false));
        apply(&mut state, ImportAction::SetSkip("1".into()));
        let json = state.draft().unwrap().to_json();
        let (restored, _) = ImportState::restore(&json).unwrap();
        assert_eq!(
            (
                restored.table.map(|t| t.records().len()),
                restored.columns,
                restored.skip_text
            ),
            (Some(2), state.columns, "1".to_owned())
        );
    }

    #[test]
    fn restoring_says_what_was_restored() {
        let json = messy().draft().unwrap().to_json();
        assert_eq!(
            ImportState::restore(&json).map(|(_, message)| message),
            Ok("Restored unfinished import of \"bank.csv\" (3 rows, 2 need fixing)".into())
        );
    }

    #[test]
    fn a_damaged_draft_is_an_error() {
        assert!(ImportState::restore("{nope").is_err());
    }

    #[test]
    fn a_damaged_draft_error_is_capitalised() {
        let draft = ImportDraft::new(
            "bank.csv",
            BANK,
            CsvOptions::default(),
            ColumnMap::default(),
            None,
        );
        let newer = draft.to_json().replace("\"version\":1", "\"version\":99");
        assert_eq!(
            ImportState::restore(&newer).map(|(_, m)| m),
            Err("The unfinished import was saved by a newer version of the app (format 99)".into())
        );
    }

    #[test]
    fn storage_failure_warns_once() {
        let mut state = loaded();
        let first = state.storage_failed();
        let second = state.storage_failed();
        assert_eq!((first.is_some(), second), (true, None));
    }

    #[test]
    fn storage_failure_warns_again_for_a_new_import() {
        let mut state = loaded();
        let _ = state.storage_failed();
        apply(&mut state, ImportAction::Discard);
        load(&mut state, BANK);
        assert!(state.storage_failed().is_some());
    }

    #[test]
    fn choosing_a_file_saves_the_draft() {
        assert_eq!(
            ImportAction::Loaded {
                name: String::new(),
                text: String::new()
            }
            .draft_change(),
            DraftChange::Save
        );
    }

    #[test]
    fn fixing_a_row_saves_the_draft() {
        assert_eq!(ImportAction::SaveBadRow.draft_change(), DraftChange::Save);
    }

    #[test]
    fn typing_in_the_row_editor_does_not_save() {
        assert_eq!(
            ImportAction::RowField(RowField::Date, String::new()).draft_change(),
            DraftChange::Keep
        );
    }

    #[test]
    fn importing_removes_the_draft() {
        assert_eq!(ImportAction::Imported.draft_change(), DraftChange::Remove);
    }

    #[test]
    fn discarding_removes_the_draft() {
        assert_eq!(ImportAction::Discard.draft_change(), DraftChange::Remove);
    }
}

mod closing {
    use super::*;

    #[test]
    fn close_opens_the_choice() {
        let mut state = loaded();
        apply(&mut state, ImportAction::Close);
        assert!(state.closing);
    }

    #[test]
    fn cancel_keeps_the_import() {
        let mut state = loaded();
        apply(&mut state, ImportAction::Close);
        apply(&mut state, ImportAction::CancelClose);
        assert_eq!((state.closing, state.session.is_some()), (false, true));
    }

    #[test]
    fn discard_resets_the_page() {
        let mut state = loaded();
        apply(&mut state, ImportAction::Close);
        apply(&mut state, ImportAction::Discard);
        assert_eq!(
            (state.closing, state.file_name, state.table.is_none()),
            (false, None, true)
        );
    }

    #[test]
    fn saved_copy_resets_the_page() {
        let mut state = loaded();
        apply(&mut state, ImportAction::SavedCopy);
        assert_eq!(state.source, None);
    }

    #[test]
    fn copy_is_named_after_the_file() {
        assert_eq!(copy_file_name("bank.csv"), "bank (unfinished).csv");
    }

    #[test]
    fn copy_of_a_file_without_extension_gets_one() {
        assert_eq!(copy_file_name("export"), "export (unfinished).csv");
    }

    #[test]
    fn copy_of_a_hidden_file_keeps_its_name() {
        assert_eq!(copy_file_name(".csv"), ".csv (unfinished).csv");
    }

    #[test]
    fn copy_after_loading_rows_is_the_session_csv() {
        let state = messy();
        let copy = state.export_copy().unwrap();
        assert_eq!(copy.text, state.session.unwrap().to_csv());
    }

    #[test]
    fn copy_before_loading_rows_is_the_original_file() {
        assert_eq!(
            picked(BANK).export_copy().map(|c| c.text),
            Some(BANK.into())
        );
    }

    #[test]
    fn copy_message_counts_rows_and_bad_rows() {
        assert_eq!(
            messy().export_copy().map(|c| c.message),
            Some("Saved 3 rows of the unfinished import to \"bank (unfinished).csv\"".into())
        );
    }

    #[test]
    fn no_copy_without_a_file() {
        assert_eq!(ImportState::default().export_copy(), None);
    }
}

mod history {
    use txn_core::import::FilledCategory;

    use super::*;
    use crate::state::tests::fixtures::{card, date, grid, txn};

    fn earlier() -> Vec<txn_core::Transaction> {
        vec![txn(
            9,
            date(2026, 10, 3),
            "Starbucks",
            540,
            &card(),
            &grid(),
        )]
    }

    fn picked_bank() -> ImportState {
        picked(BANK)
    }

    #[test]
    fn load_rows_fills_accounts_from_history() {
        let mut state = picked_bank();
        state
            .apply_with_history(ImportAction::LoadRows, &earlier(), &AmountRule::default())
            .unwrap();
        let session = state.session.as_ref().unwrap();
        assert_eq!(
            session.account(0, Side::From),
            Filled::History("Chase Credit Card".into())
        );
    }

    #[test]
    fn load_rows_reports_how_many_were_filled() {
        let mut state = picked_bank();
        let message = state
            .apply_with_history(ImportAction::LoadRows, &earlier(), &AmountRule::default())
            .unwrap();
        assert_eq!(
            message,
            Some("Filled 2 accounts from earlier transactions".into())
        );
    }

    #[test]
    fn load_rows_without_a_match_says_nothing() {
        let mut state = picked_bank();
        let message = state
            .apply_with_history(ImportAction::LoadRows, &[], &AmountRule::default())
            .unwrap();
        assert_eq!(message, None);
    }

    #[test]
    fn other_actions_say_nothing() {
        let mut state = picked_bank();
        state
            .apply_with_history(ImportAction::LoadRows, &earlier(), &AmountRule::default())
            .unwrap();
        let message = state
            .apply_with_history(
                ImportAction::SetDefault("Checking".into()),
                &earlier(),
                &AmountRule::default(),
            )
            .unwrap();
        assert_eq!(message, None);
    }

    #[test]
    fn restored_draft_needs_history_again() {
        let mut state = picked_bank();
        state
            .apply_with_history(ImportAction::LoadRows, &earlier(), &AmountRule::default())
            .unwrap();
        let json = state.draft().unwrap().to_json();
        let (mut restored, _) = ImportState::restore(&json).unwrap();
        assert_eq!(missing(&restored), Some(4));
        restored.refresh_history(&earlier(), &AmountRule::default());
        assert_eq!(missing(&restored), Some(2));
    }

    #[test]
    fn refresh_gives_the_session_the_users_rule() {
        let mut state = picked_bank();
        state
            .apply_with_history(ImportAction::LoadRows, &earlier(), &AmountRule::default())
            .unwrap();
        let venmo = AmountRule::new(&["Venmo"]);
        state.refresh_history(&earlier(), &venmo);
        assert_eq!(state.session.as_ref().unwrap().amount_rule(), &venmo);
    }

    #[test]
    fn loading_rows_gives_the_session_the_users_rule() {
        let mut state = picked_bank();
        let venmo = AmountRule::new(&["Venmo"]);
        state
            .apply_with_history(ImportAction::LoadRows, &earlier(), &venmo)
            .unwrap();
        assert_eq!(state.session.as_ref().unwrap().amount_rule(), &venmo);
    }

    #[test]
    fn refresh_without_rows_is_quiet() {
        assert_eq!(
            ImportState::default().refresh_history(&earlier(), &AmountRule::default()),
            None
        );
    }

    #[test]
    fn category_defaults_to_blank_without_history() {
        let state = loaded();
        assert_eq!(state.session.unwrap().category(0), FilledCategory::Blank);
    }
}

mod profiles {
    use txn_core::ImportProfileId;
    use txn_core::import_profiles::{ImportProfile, ImportProfileDraft, ProfileSaved};
    use txn_core::messages;

    use super::*;

    /// Skips one preamble row, reads Date/Description/Amount from columns
    /// 0/1/2 and defaults to Checking.
    fn chase() -> ImportProfile {
        let mut columns = ColumnMap::default();
        columns.set(Field::Date, Some(0));
        columns.set(Field::Description, Some(1));
        columns.set(Field::Amount, Some(2));
        ImportProfile {
            id: ImportProfileId(3),
            name: "Chase".into(),
            options: CsvOptions {
                has_header: true,
                skip_rows: 1,
            },
            columns,
            default_account: "Checking".into(),
        }
    }

    const CHASE_FILE: &str = "When,What,How much\n\
        Account 1234,,\n\
        11/3/2026,STARBUCKS,-5.40\n";

    fn chosen(text: &str) -> ImportState {
        let mut state = ImportState::default();
        state.set_profiles(&[chase()]);
        apply(
            &mut state,
            ImportAction::Loaded {
                name: "bank.csv".into(),
                text: text.into(),
            },
        );
        state
    }

    fn use_chase(state: &mut ImportState) -> Option<String> {
        state
            .apply_with_history(
                ImportAction::UseProfile(Some("chase".into())),
                &[],
                &AmountRule::default(),
            )
            .unwrap()
    }

    #[test]
    fn using_a_profile_reads_the_file_its_way_and_loads_the_rows() {
        let mut state = chosen(CHASE_FILE);
        let status = use_chase(&mut state);
        let session = state.session.as_ref().unwrap();
        assert_eq!(
            (
                session.rows().len(),
                session.default_account(),
                state.skip_text.as_str(),
                state.picked.as_deref(),
                status
            ),
            (
                1,
                "Checking",
                "1",
                Some("Chase"),
                Some(messages::profile_applied("Chase", "bank.csv"))
            )
        );
    }

    #[test]
    fn the_profile_reads_the_next_file_too() {
        let mut state = chosen(CHASE_FILE);
        use_chase(&mut state);
        apply(&mut state, ImportAction::Imported);
        let status = state
            .apply_with_history(
                ImportAction::Loaded {
                    name: "december.csv".into(),
                    text: CHASE_FILE.into(),
                },
                &[],
                &AmountRule::default(),
            )
            .unwrap();
        assert_eq!(
            (state.session.as_ref().map(|s| s.rows().len()), status),
            (
                Some(1),
                Some(messages::profile_applied("Chase", "december.csv"))
            )
        );
    }

    #[test]
    fn no_profile_stops_using_it() {
        let mut state = chosen(CHASE_FILE);
        use_chase(&mut state);
        apply(&mut state, ImportAction::UseProfile(None));
        apply(&mut state, ImportAction::Discard);
        apply(
            &mut state,
            ImportAction::Loaded {
                name: "next.csv".into(),
                text: BANK.into(),
            },
        );
        assert_eq!(
            (state.picked.as_deref(), state.rows_loaded()),
            (None, false)
        );
    }

    #[test]
    fn columns_the_file_lacks_are_shown_inline() {
        let mut state = chosen("A,B\n1,2\n");
        use_chase(&mut state);
        assert_eq!(
            (state.mapping_error.clone(), state.rows_loaded()),
            (
                Some(messages::profile_columns_missing("Chase", "bank.csv")),
                false
            )
        );
    }

    #[test]
    fn a_deleted_profile_is_no_longer_used() {
        let mut state = chosen(CHASE_FILE);
        use_chase(&mut state);
        state.set_profiles(&[]);
        assert_eq!(state.picked, None);
    }

    #[test]
    fn saving_sends_the_current_settings() {
        let mut state = chosen(BANK);
        apply(&mut state, ImportAction::SetDefault("Savings".into()));
        apply(&mut state, ImportAction::OpenSaveProfile);
        apply(&mut state, ImportAction::ProfileName("Amex".into()));
        let call = state.save_profile_call().unwrap();
        let expected = ImportProfileDraft::new("Amex", state.options, state.columns, "Savings");
        assert_eq!(
            (call.request.unwrap(), call.confirm),
            (ApiRequest::save_import_profile(&expected).unwrap(), None)
        );
    }

    #[test]
    fn saving_over_a_name_in_use_asks_first() {
        let mut state = chosen(BANK);
        apply(&mut state, ImportAction::OpenSaveProfile);
        apply(&mut state, ImportAction::ProfileName("CHASE".into()));
        assert_eq!(
            state.save_profile_call().unwrap().confirm,
            Some(messages::confirm_replace_profile("Chase"))
        );
    }

    #[test]
    fn a_blank_name_is_refused() {
        let mut state = chosen(BANK);
        apply(&mut state, ImportAction::OpenSaveProfile);
        assert_eq!(
            state.save_profile_call().map(|_| ()),
            Err(messages::PROFILE_NAME_MISSING.to_owned())
        );
    }

    #[test]
    fn the_save_box_starts_with_the_profile_in_use() {
        let mut state = chosen(CHASE_FILE);
        use_chase(&mut state);
        apply(&mut state, ImportAction::OpenSaveProfile);
        assert_eq!(state.profile_name.as_deref(), Some("Chase"));
    }

    #[test]
    fn a_saved_profile_closes_the_box_and_is_used() {
        let mut state = chosen(BANK);
        apply(&mut state, ImportAction::OpenSaveProfile);
        let status = state.profile_saved(&ProfileSaved {
            profile: chase(),
            replaced: true,
        });
        assert_eq!(
            (state.profile_name, state.picked.as_deref(), status),
            (None, Some("Chase"), messages::profile_saved("Chase", true))
        );
    }

    #[test]
    fn delete_targets_the_profile_in_use() {
        let mut state = chosen(CHASE_FILE);
        use_chase(&mut state);
        let call = state.delete_profile_call().unwrap();
        assert_eq!(
            (
                call.request.method,
                call.request.path.as_str(),
                call.confirm
            ),
            (
                Method::Delete,
                "/api/import-profiles/3",
                messages::confirm_delete_profile("Chase")
            )
        );
    }
}

mod transfers {
    use txn_core::TransactionId;

    use super::*;
    use crate::state::tests::fixtures::{account, checking, date, txn};

    const CARD: &str = "Date,Description,Amount\n11/3/2026,PAYMENT THANK YOU,500.00\n";

    /// Checking paid $500 to an untracked payee two days earlier.
    fn saved() -> Vec<Transaction> {
        vec![txn(
            50,
            date(2026, 11, 1),
            "ONLINE PAYMENT",
            50_000,
            &checking(),
            &account(9, "CARD PAYMENT", false),
        )]
    }

    fn card_state() -> (ImportState, Option<String>) {
        let mut state = picked(CARD);
        apply(&mut state, ImportAction::SetDefault("Card".into()));
        let message = state
            .apply_with_history(ImportAction::LoadRows, &saved(), &AmountRule::default())
            .unwrap();
        (state, message)
    }

    fn key(state: &ImportState) -> txn_core::import::TransferKey {
        state.session.as_ref().unwrap().transfer_offers()[0].key
    }

    #[test]
    fn load_rows_reports_the_offer() {
        assert_eq!(
            card_state().1,
            Some(
                "Found 1 possible transfer: keep one transfer instead of two transactions?".into()
            )
        );
    }

    #[test]
    fn keep_one_says_so_and_saves_the_draft() {
        let (mut state, _) = card_state();
        let action = ImportAction::KeepOneTransfer(key(&state));
        assert_eq!(action.draft_change(), DraftChange::Save);
        let message = state
            .apply_with_history(action, &saved(), &AmountRule::default())
            .unwrap();
        assert_eq!(
            message,
            Some("Keeping one transfer from Empower Checking to Card".into())
        );
    }

    #[test]
    fn keep_both_drops_the_offer() {
        let (mut state, _) = card_state();
        let key = key(&state);
        apply(&mut state, ImportAction::KeepBoth(key));
        assert_eq!(
            state.session.as_ref().unwrap().transfer_offers(),
            Vec::new()
        );
    }

    #[test]
    fn kept_transfer_replaces_the_saved_half() {
        let (mut state, _) = card_state();
        apply(&mut state, ImportAction::KeepAllTransfers);
        let plan = state.session.as_ref().unwrap().plan(&saved()).unwrap();
        assert_eq!(plan.batch.replaces, vec![TransactionId(50)]);
    }
}
