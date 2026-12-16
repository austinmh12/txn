use txn_core::bulk::AmountRule;
use txn_core::{AccountId, CategoryId, SortColumn, TransactionView};

use super::*;
use crate::state::tests::fixtures::date;

fn filtered(actions: Vec<FilterAction>) -> TransactionView {
    let mut view = TransactionView::default();
    for action in actions {
        apply_filter(&mut view, action);
    }
    view
}

mod apply_filter {
    use super::*;

    #[test]
    fn text_sets_search_text() {
        let view = filtered(vec![FilterAction::Text("grid".into())]);
        assert_eq!(view.filter.text, "grid");
    }

    #[test]
    fn category_selects_id() {
        let view = filtered(vec![FilterAction::Category("5".into())]);
        assert_eq!(view.filter.category_id, Some(CategoryId(5)));
    }

    #[test]
    fn empty_category_clears_it() {
        let view = filtered(vec![
            FilterAction::Category("5".into()),
            FilterAction::Category(String::new()),
        ]);
        assert_eq!(view.filter.category_id, None);
    }

    #[test]
    fn account_selects_id() {
        let view = filtered(vec![FilterAction::Account("3".into())]);
        assert_eq!(view.filter.account_id, Some(AccountId(3)));
    }

    #[test]
    fn date_from_parses_input() {
        let view = filtered(vec![FilterAction::DateFrom("2026-11-01".into())]);
        assert_eq!(view.filter.date_from, Some(date(2026, 11, 1)));
    }

    #[test]
    fn blank_date_to_clears_it() {
        let view = filtered(vec![
            FilterAction::DateTo("2026-11-30".into()),
            FilterAction::DateTo(String::new()),
        ]);
        assert_eq!(view.filter.date_to, None);
    }

    #[test]
    fn sort_toggles_column() {
        let view = filtered(vec![FilterAction::Sort(SortColumn::Amount)]);
        assert_eq!(view.sort, SortColumn::Amount);
    }

    #[test]
    fn clear_resets_filter_but_keeps_sort() {
        let view = filtered(vec![
            FilterAction::Sort(SortColumn::Amount),
            FilterAction::Text("grid".into()),
            FilterAction::Clear,
        ]);
        assert_eq!(
            (view.sort, view.filter.text.as_str()),
            (SortColumn::Amount, "")
        );
    }
}

mod sort_by_select {
    use txn_core::SortDirection;

    use super::*;

    #[test]
    fn picking_a_column_uses_its_default_direction() {
        let view = filtered(vec![FilterAction::SortBy(sort_value(SortColumn::Amount))]);
        assert_eq!(
            (view.sort, view.direction),
            (SortColumn::Amount, SortDirection::Ascending)
        );
    }

    #[test]
    fn picking_the_current_column_keeps_the_direction() {
        let view = filtered(vec![
            FilterAction::FlipSort,
            FilterAction::SortBy(sort_value(SortColumn::Date)),
        ]);
        assert_eq!(view.direction, SortDirection::Ascending);
    }

    #[test]
    fn unknown_value_changes_nothing() {
        let view = filtered(vec![FilterAction::SortBy("nope".into())]);
        assert_eq!(view, TransactionView::default());
    }

    #[test]
    fn flip_reverses_the_direction() {
        let view = filtered(vec![FilterAction::FlipSort]);
        assert_eq!(view.direction, SortDirection::Ascending);
    }

    #[test]
    fn every_column_value_round_trips() {
        for column in SortColumn::ALL {
            assert_eq!(parse_sort(&sort_value(column)), Some(column));
        }
    }

    #[test]
    fn flip_label_names_the_next_direction_of_the_order() {
        assert_eq!(
            direction_label(&TransactionView::default()),
            "Newest first \u{25bc}"
        );
    }

    #[test]
    fn flip_label_follows_the_direction() {
        let view = filtered(vec![FilterAction::FlipSort]);
        assert_eq!(direction_label(&view), "Oldest first \u{25b2}");
    }

    #[test]
    fn non_date_columns_say_ascending_or_descending() {
        let view = filtered(vec![FilterAction::Sort(SortColumn::Amount)]);
        assert_eq!(direction_label(&view), "Ascending \u{25b2}");
    }
}

mod header_label {
    use super::*;

    #[test]
    fn sorted_column_shows_indicator() {
        assert_eq!(
            header_label(&TransactionView::default(), SortColumn::Date),
            "Date ▼"
        );
    }

    #[test]
    fn other_columns_show_plain_label() {
        assert_eq!(
            header_label(&TransactionView::default(), SortColumn::Memo),
            "Description"
        );
    }

    #[test]
    fn indicator_flips_after_toggle() {
        let view = filtered(vec![FilterAction::Sort(SortColumn::Date)]);
        assert_eq!(header_label(&view, SortColumn::Date), "Date ▲");
    }
}

mod apply_to_matching {
    use txn_core::Snapshot;
    use txn_core::bulk::{BulkEdit, BulkScope, UpdateWithMatching};

    use super::*;
    use crate::state::api::Method;
    use crate::state::entry::{EntryAction, EntryState};
    use crate::state::tests::fixtures::{checking, data, grid, txn};

    /// The fixture data plus a second "Nat Grid" transaction (id 9).
    fn twin_data() -> Snapshot {
        let mut data = data();
        data.transactions.push(txn(
            9,
            date(2026, 10, 24),
            "Nat Grid",
            19_000,
            &checking(),
            &grid(),
        ));
        data
    }

    /// Editing the 11/24 "Nat Grid" transaction (id 2).
    fn editing_grid(data: &Snapshot) -> EntryState {
        let original = data.transactions.iter().find(|t| t.id.0 == 2).unwrap();
        EntryState::editing(original)
    }

    #[test]
    fn label_counts_matching_transactions() {
        let data = twin_data();
        assert_eq!(
            apply_label(
                &editing_grid(&data),
                &data,
                BulkScope::All,
                &AmountRule::default()
            ),
            Some("Also apply to 1 other transaction with this description".into())
        );
    }

    #[test]
    fn no_label_without_matches() {
        let data = data();
        assert_eq!(
            apply_label(
                &editing_grid(&data),
                &data,
                BulkScope::All,
                &AmountRule::default()
            ),
            None
        );
    }

    #[test]
    fn label_counts_only_later_matches_under_this_and_later() {
        // The twin is dated before the edited transaction.
        let data = twin_data();
        let label = apply_label(
            &editing_grid(&data),
            &data,
            BulkScope::ThisAndLater,
            &AmountRule::default(),
        )
        .unwrap();
        assert!(
            label.starts_with("Also apply to 0 other transactions"),
            "{label}"
        );
    }

    #[test]
    fn label_follows_the_edited_date_under_this_and_later() {
        let data = twin_data();
        let mut state = editing_grid(&data);
        state.apply(EntryAction::Date("2026-10-01".into()));
        let label = apply_label(
            &state,
            &data,
            BulkScope::ThisAndLater,
            &AmountRule::default(),
        )
        .unwrap();
        assert!(
            label.starts_with("Also apply to 1 other transaction "),
            "{label}"
        );
    }

    #[test]
    fn request_puts_the_edit_and_the_copied_fields() {
        let data = twin_data();
        let mut state = editing_grid(&data);
        state.apply(EntryAction::To("National Grid".into()));
        let request =
            save_with_matching_request(&state, &data, BulkScope::All, &AmountRule::default())
                .unwrap()
                .unwrap();
        let body: UpdateWithMatching =
            serde_json::from_str(request.body.as_deref().unwrap()).unwrap();
        assert_eq!(
            (request.method, request.path.as_str(), body.bulk, body.scope),
            (
                Method::Put,
                "/api/transactions/2/matching",
                BulkEdit {
                    ids: vec![txn_core::TransactionId(9)],
                    to_account: Some("National Grid".into()),
                    ..BulkEdit::default()
                },
                BulkScope::All
            )
        );
    }

    #[test]
    fn request_sends_the_scope_and_the_changed_amount() {
        let data = twin_data();
        let mut state = editing_grid(&data);
        state.apply(EntryAction::Date("2026-10-01".into()));
        state.apply(EntryAction::Amount("123.45".into()));
        let request = save_with_matching_request(
            &state,
            &data,
            BulkScope::ThisAndLater,
            &AmountRule::default(),
        )
        .unwrap()
        .unwrap();
        let body: UpdateWithMatching =
            serde_json::from_str(request.body.as_deref().unwrap()).unwrap();
        assert_eq!(
            (body.scope, body.bulk.amount, body.bulk.ids),
            (
                BulkScope::ThisAndLater,
                Some(txn_core::Money::from_cents(12_345)),
                vec![txn_core::TransactionId(9)]
            )
        );
    }

    #[test]
    fn no_request_when_nothing_copyable_changed() {
        let data = twin_data();
        let state = editing_grid(&data);
        assert!(
            save_with_matching_request(&state, &data, BulkScope::All, &AmountRule::default())
                .is_none()
        );
    }
}

mod rename_descriptions {
    use txn_core::bulk::DescriptionRename;

    use super::*;
    use crate::state::tests::fixtures::{body_json, data};

    fn rename(pattern: &str, description: &str) -> DescriptionRename {
        let mut rename = DescriptionRename::default();
        apply_rename(&mut rename, RenameAction::Pattern(pattern.into()));
        apply_rename(&mut rename, RenameAction::Description(description.into()));
        rename
    }

    #[test]
    fn note_lists_what_matches() {
        assert_eq!(
            rename_note(&rename("^(gas|rent)$", "x"), &data()),
            Some(Ok("Matches 2 transactions: \"Gas\", \"Rent\"".into()))
        );
    }

    #[test]
    fn no_note_without_a_pattern() {
        assert_eq!(rename_note(&rename(" ", "x"), &data()), None);
    }

    #[test]
    fn note_explains_a_bad_pattern() {
        assert!(matches!(
            rename_note(&rename("(", "x"), &data()),
            Some(Err(message)) if message.starts_with("The pattern is not valid")
        ));
    }

    #[test]
    fn request_puts_the_matching_ids_and_asks_first() {
        let (request, question) = rename_request(&rename("gas|rent", "Bills"), &data()).unwrap();
        let request = request.unwrap();
        assert_eq!(
            (body_json(request.body.as_deref()), question),
            (
                serde_json::json!({ "ids": [3, 4], "memo": "Bills" }),
                "Change the description of 2 transactions matching \"gas|rent\" to \"Bills\"?"
                    .to_owned()
            )
        );
    }

    #[test]
    fn request_without_matches_is_refused() {
        assert_eq!(
            rename_request(&rename("zzz", "x"), &data()).map(|(_, q)| q),
            Err("No description matches the pattern".into())
        );
    }
}

mod launch_scroll {
    use super::*;
    use crate::state::tests::fixtures::{checking, grid, txn};

    fn rows_on(days: &[u32]) -> Vec<Transaction> {
        days.iter()
            .enumerate()
            .map(|(i, d)| {
                txn(
                    i64::try_from(i).unwrap(),
                    date(2026, 12, *d),
                    "x",
                    100,
                    &checking(),
                    &grid(),
                )
            })
            .collect()
    }

    fn pick(done: bool, days: &[u32]) -> Option<usize> {
        let owned = rows_on(days);
        let rows: Vec<&Transaction> = owned.iter().collect();
        launch_scroll(done, &rows, date(2026, 12, 13))
    }

    #[test]
    fn first_show_with_rows_scrolls_to_today() {
        assert_eq!(pick(false, &[20, 13, 1]), Some(1));
    }

    #[test]
    fn after_it_fired_never_scrolls_again() {
        assert_eq!(pick(true, &[20, 13, 1]), None);
    }

    #[test]
    fn no_rows_does_not_scroll() {
        assert_eq!(pick(false, &[]), None);
    }

    #[test]
    fn only_future_rows_do_not_scroll() {
        assert_eq!(pick(false, &[20, 25]), None);
    }
}

mod repeat_note {
    use super::*;
    use crate::state::tests::fixtures::{data, rent_repeat};

    fn with_repeat() -> Snapshot {
        let mut snapshot = data();
        snapshot.repeats = vec![rent_repeat()];
        snapshot.transactions[3].repeat = Some(rent_repeat().id);
        snapshot
    }

    #[test]
    fn occurrence_shows_part_of_repeat() {
        let snapshot = with_repeat();
        let state = EntryState::editing(&snapshot.transactions[3]);
        assert_eq!(
            repeat_note(&state, &snapshot),
            Some(txn_core::messages::part_of_repeat(&rent_repeat()))
        );
    }

    #[test]
    fn plain_transaction_has_no_note() {
        let snapshot = with_repeat();
        let state = EntryState::editing(&snapshot.transactions[0]);
        assert_eq!(repeat_note(&state, &snapshot), None);
    }

    #[test]
    fn new_transaction_has_no_note() {
        let state = EntryState::new(date(2026, 12, 1));
        assert_eq!(repeat_note(&state, &with_repeat()), None);
    }
}
