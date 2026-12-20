use txn_core::Month;
use txn_core::details::{Details, DetailsView, RowScope};

use super::*;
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
        Some(
            "--shade-light: 120, 144, 156; --shade-dark: 144, 164, 174; --shade-alpha: 0.80".into()
        )
    );
}

#[test]
fn shade_is_never_the_red_pie_colour() {
    // Debit's pie colour is red; the grid uses its own blue-grey.
    let style = shade_style(&debit(), Money::from_cents(1)).unwrap();
    assert!(!style.contains("224, 102, 102"));
}

mod tips {
    use super::*;
    use crate::state::tests::fixtures::{budget, data};

    fn november() -> Month {
        Month::new(2026, 11).unwrap()
    }

    /// The Debit total's budget with $1,000 for "Subscription" from January.
    fn budgeted() -> Option<txn_core::budgets::LineBudget> {
        let mut data = data();
        let category = data.categories[0].clone();
        data.budgets = vec![budget(1, &category, date(2026, 1, 1), 100_000)];
        let details = data.details(november(), date(2026, 11, 25), DetailsView::Category);
        details.total_budget(&details.debit, &data.budgets)
    }

    #[test]
    fn month_tip_is_cores_month_explanation() {
        let budget = budgeted().unwrap();
        assert_eq!(
            budget_tip(Some(&budget), BudgetPeriod::Month, november()),
            budget.explain_month(november())
        );
    }

    #[test]
    fn year_to_date_tip_is_cores_year_explanation() {
        let budget = budgeted().unwrap();
        assert_eq!(
            budget_tip(Some(&budget), BudgetPeriod::YearToDate, november()),
            budget.explain_year_to_date(november())
        );
    }

    #[test]
    fn no_budget_has_no_tip() {
        assert_eq!(budget_tip(None, BudgetPeriod::Month, november()), None);
    }

    #[test]
    fn tip_sits_above_the_cell_when_there_is_room() {
        let place = tip_place(Rect::new(200.0, 300.0, 60.0, 20.0), 800.0);
        assert_eq!((place.left, place.top, place.below), (230.0, 300.0, false));
    }

    #[test]
    fn tip_drops_below_a_cell_near_the_top() {
        let place = tip_place(Rect::new(200.0, 30.0, 60.0, 20.0), 800.0);
        assert_eq!((place.top, place.below), (50.0, true));
    }

    #[test]
    fn tip_stays_inside_the_screen_edges() {
        let narrow = tip_place(Rect::new(0.0, 300.0, 20.0, 20.0), 360.0);
        let wide = tip_place(Rect::new(340.0, 300.0, 20.0, 20.0), 360.0);
        assert_eq!(
            (narrow.left, wide.left),
            (TIP_HALF_WIDTH, 360.0 - TIP_HALF_WIDTH)
        );
    }
}

mod state {
    use super::*;

    fn november() -> Month {
        Month::new(2026, 11).unwrap()
    }

    fn state() -> DetailsState {
        DetailsState::new()
    }

    fn after(actions: Vec<DetailsAction>) -> DetailsState {
        let mut state = state();
        for action in actions {
            state.apply(action);
        }
        state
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
    fn scope_survives_view_changes() {
        let state = after(vec![
            DetailsAction::ShowAll(true),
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
        let details = state.details(&data, date(2026, 11, 25), november());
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
        let details = state.details(&data, date(2026, 11, 25), november());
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
    fn details_use_chosen_view() {
        let state = after(vec![DetailsAction::View(DetailsView::Account)]);
        let details = state.details(&data(), date(2026, 11, 25), november());
        assert_eq!(details.view, DetailsView::Account);
    }

    #[test]
    fn view_survives_a_new_snapshot() {
        // A sync replaces the snapshot but not the page state.
        let state = after(vec![DetailsAction::View(DetailsView::Account)]);
        let mut reloaded = data();
        reloaded.transactions.clear();
        assert_eq!(
            state
                .details(&reloaded, date(2026, 11, 25), november())
                .view,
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

mod groups {
    use super::*;
    use txn_core::{CategoryGroup, CategoryGroupId};

    fn with_group() -> Snapshot {
        let mut data = data();
        let ids = data.categories.iter().map(|c| c.id).collect();
        data.category_groups = vec![CategoryGroup {
            id: CategoryGroupId(9),
            name: "Everything".into(),
            categories: ids,
        }];
        data
    }

    fn labels(state: &DetailsState) -> Vec<String> {
        let data = with_group();
        let details = state.details(&data, date(2026, 11, 25), Month::new(2026, 11).unwrap());
        state
            .rows(&details, &details.debit, &data)
            .iter()
            .map(Line::label)
            .collect()
    }

    #[test]
    fn rows_start_with_the_group_closed() {
        assert_eq!(labels(&DetailsState::new()), ["▸ Everything"]);
    }

    #[test]
    fn toggling_lists_the_groups_categories() {
        let mut state = DetailsState::new();
        state.apply(DetailsAction::ToggleGroup(CategoryGroupId(9)));
        let open = labels(&state);
        assert_eq!(
            (open.first().map(String::as_str), open.len() > 1),
            (Some("▾ Everything"), true)
        );
    }
}
