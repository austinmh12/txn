use txn_core::Month;
use txn_core::details::{Details, DetailsView, RowScope};

use super::*;
use crate::state::month::MonthAction;
use crate::state::tests::fixtures::{data, date};

/// November 2026 of the fixture data: every transaction is Debit.
fn debit() -> Section {
    Details::build(
        &data().transactions,
        Month::new(2026, 11).unwrap(),
        date(2026, 11, 25),
        DetailsView::Category,
    )
    .debit
}

#[test]
fn zero_cell_is_not_shaded() {
    assert_eq!(shade_style(&debit(), Money::ZERO), None);
}

#[test]
fn largest_cell_is_shaded_deepest() {
    let section = debit();
    let largest = section
        .lines
        .iter()
        .flat_map(|l| l.totals.by_month)
        .max()
        .unwrap();
    assert_eq!(
        shade_style(&section, largest),
        Some("background: rgba(224, 102, 102, 0.80)".into())
    );
}

mod state {
    use super::*;

    fn november() -> Month {
        Month::new(2026, 11).unwrap()
    }

    fn state() -> DetailsState {
        DetailsState::new(date(2026, 11, 25))
    }

    fn after(actions: Vec<DetailsAction>) -> DetailsState {
        let mut state = state();
        for action in actions {
            state.apply(action);
        }
        state
    }

    #[test]
    fn starts_on_this_month() {
        assert_eq!(state().month, november());
    }

    #[test]
    fn starts_on_category_view() {
        assert_eq!(state().view, DetailsView::Category);
    }

    #[test]
    fn starts_with_active_rows() {
        assert_eq!(state().scope, RowScope::Active);
    }

    #[test]
    fn show_all_action_selects_all_rows() {
        assert_eq!(
            after(vec![DetailsAction::ShowAll(true)]).scope,
            RowScope::All
        );
    }

    #[test]
    fn show_all_off_returns_to_active_rows() {
        let state = after(vec![
            DetailsAction::ShowAll(true),
            DetailsAction::ShowAll(false),
        ]);
        assert_eq!(state.scope, RowScope::Active);
    }

    #[test]
    fn scope_survives_month_and_view_changes() {
        let state = after(vec![
            DetailsAction::ShowAll(true),
            DetailsAction::Month(MonthAction::Previous),
            DetailsAction::View(DetailsView::Account),
        ]);
        assert_eq!(state.scope, RowScope::All);
    }

    #[test]
    fn checkbox_label_follows_view() {
        let state = after(vec![DetailsAction::View(DetailsView::Account)]);
        assert_eq!(state.scope_label(), "Show all accounts");
    }

    #[test]
    fn checkbox_is_ticked_only_for_all() {
        assert_eq!(
            (
                state().show_all(),
                after(vec![DetailsAction::ShowAll(true)]).show_all()
            ),
            (false, true)
        );
    }

    #[test]
    fn all_scope_lists_categories_without_money() {
        // "Subscription" has no transaction in the fixture data.
        let mut state = state();
        state.apply(DetailsAction::ShowAll(true));
        let data = data();
        let details = state.details(&data, date(2026, 11, 25));
        let names: Vec<String> = state
            .rows(&details, &details.debit, &data)
            .into_iter()
            .map(|l| l.name)
            .collect();
        assert!(names.contains(&"Subscription".to_owned()));
    }

    #[test]
    fn active_scope_hides_categories_without_money() {
        let state = state();
        let data = data();
        let details = state.details(&data, date(2026, 11, 25));
        let names: Vec<String> = state
            .rows(&details, &details.debit, &data)
            .into_iter()
            .map(|l| l.name)
            .collect();
        assert!(!names.contains(&"Subscription".to_owned()));
    }

    #[test]
    fn view_action_switches_view() {
        let state = after(vec![DetailsAction::View(DetailsView::Account)]);
        assert_eq!(state.view, DetailsView::Account);
    }

    #[test]
    fn view_action_keeps_month() {
        let state = after(vec![
            DetailsAction::Month(MonthAction::Previous),
            DetailsAction::View(DetailsView::Account),
        ]);
        assert_eq!(state.month, november().previous());
    }

    #[test]
    fn month_action_keeps_view() {
        let state = after(vec![
            DetailsAction::View(DetailsView::Account),
            DetailsAction::Month(MonthAction::Next),
        ]);
        assert_eq!(state.view, DetailsView::Account);
    }

    #[test]
    fn details_use_chosen_view() {
        let state = after(vec![DetailsAction::View(DetailsView::Account)]);
        let details = state.details(&data(), date(2026, 11, 25));
        assert_eq!(details.view, DetailsView::Account);
    }

    #[test]
    fn details_use_chosen_month() {
        let state = after(vec![DetailsAction::Month(MonthAction::Previous)]);
        let details = state.details(&data(), date(2026, 11, 25));
        assert_eq!(details.month, november().previous());
    }

    #[test]
    fn view_survives_a_new_snapshot() {
        // A sync replaces the snapshot but not the page state.
        let state = after(vec![DetailsAction::View(DetailsView::Account)]);
        let mut reloaded = data();
        reloaded.transactions.clear();
        assert_eq!(
            state.details(&reloaded, date(2026, 11, 25)).view,
            DetailsView::Account
        );
    }

    #[test]
    fn toggle_buttons_mark_only_chosen_view_pressed() {
        let state = after(vec![DetailsAction::View(DetailsView::Account)]);
        assert_eq!(
            state.view_buttons(),
            [
                ("Category", DetailsView::Category, false),
                ("Account", DetailsView::Account, true)
            ]
        );
    }
}

mod headings {
    use super::*;

    fn details(view: DetailsView) -> Details {
        data().details(Month::new(2026, 11).unwrap(), date(2026, 11, 25), view)
    }

    #[test]
    fn category_view_names_section_and_rows() {
        let details = details(DetailsView::Category);
        assert_eq!(
            details.first_column_heading(&details.debit),
            "Debit · Category"
        );
    }

    #[test]
    fn account_view_names_transfers_out_and_accounts() {
        let details = details(DetailsView::Account);
        assert_eq!(
            details.first_column_heading(&details.transfers),
            "Transfers out · Account"
        );
    }
}
