use txn_core::AccountId;
use txn_core::chart::ChartFull;

use super::*;
use crate::state::month::MonthAction;
use crate::state::tests::fixtures::{data, date};

fn month(year: i32, number: u32) -> Month {
    Month::new(year, number).unwrap()
}

fn after(action: SummaryAction) -> Month {
    let mut state = SummaryState::new(date(2026, 11, 25));
    let _ = state.apply(action, &data());
    state.month
}

fn charted(state: &SummaryState) -> Vec<AccountId> {
    let summary = data().month_summary(state.month);
    state
        .chart
        .series(&summary)
        .iter()
        .map(|s| s.account.id)
        .collect()
}

#[test]
fn starts_on_this_month() {
    assert_eq!(SummaryState::new(date(2026, 11, 25)).month, month(2026, 11));
}

#[test]
fn month_action_changes_month() {
    assert_eq!(
        after(SummaryAction::Month(MonthAction::Previous)),
        month(2026, 10)
    );
}

#[test]
fn charts_tracked_accounts_at_first() {
    let state = SummaryState::new(date(2026, 11, 25));
    assert_eq!(charted(&state), [AccountId(2), AccountId(1)]);
}

#[test]
fn toggle_hides_charted_account() {
    let mut state = SummaryState::new(date(2026, 11, 25));
    let _ = state.apply(SummaryAction::ToggleChart(AccountId(2)), &data());
    assert_eq!(charted(&state), [AccountId(1)]);
}

#[test]
fn reset_charts_largest_accounts_again() {
    let mut state = SummaryState::new(date(2026, 11, 25));
    let _ = state.apply(SummaryAction::ToggleChart(AccountId(2)), &data());
    let _ = state.apply(SummaryAction::ResetChart, &data());
    assert!(state.chart.is_automatic());
}

#[test]
fn toggle_past_the_limit_is_an_error() {
    let mut many = data();
    many.accounts = (1..=9)
        .map(|i| crate::state::tests::fixtures::account(i, &format!("A{i}"), true))
        .collect();
    let mut state = SummaryState::new(date(2026, 11, 25));
    assert_eq!(
        state.apply(SummaryAction::ToggleChart(AccountId(9)), &many),
        Err(ChartFull)
    );
}

mod reload {
    use super::*;

    #[test]
    fn chosen_month_is_kept_for_a_reloaded_snapshot() {
        let mut state = SummaryState::new(date(2026, 11, 25));
        let _ = state.apply(SummaryAction::Month(MonthAction::Previous), &data());
        let mut reloaded = data();
        reloaded.transactions.clear();
        let _ = state.apply(SummaryAction::ResetChart, &reloaded);
        assert_eq!(state.month, month(2026, 10));
    }
}

mod details_part {
    use txn_core::details::{DetailsView, RowScope};

    use super::*;
    use crate::state::details::DetailsAction;

    #[test]
    fn one_month_drives_the_details_figures() {
        let mut state = SummaryState::new(date(2026, 11, 25));
        let _ = state.apply(SummaryAction::Month(MonthAction::Previous), &data());
        let details = state
            .details
            .details(&data(), date(2026, 11, 25), state.month);
        assert_eq!(details.month, month(2026, 10));
    }

    #[test]
    fn toggle_and_scope_are_kept_across_month_changes_and_new_snapshots() {
        let mut state = SummaryState::new(date(2026, 11, 25));
        let _ = state.apply(
            SummaryAction::Details(DetailsAction::View(DetailsView::Account)),
            &data(),
        );
        let _ = state.apply(
            SummaryAction::Details(DetailsAction::ShowAll(true)),
            &data(),
        );
        let mut reloaded = data();
        reloaded.transactions.clear();
        let _ = state.apply(SummaryAction::Month(MonthAction::Next), &reloaded);
        assert_eq!(
            (state.details.view, state.details.scope),
            (DetailsView::Account, RowScope::All)
        );
    }
}
