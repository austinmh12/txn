use txn_core::AccountId;
use txn_core::chart::ChartFull;

use super::*;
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
fn previous_shows_month_before() {
    assert_eq!(after(SummaryAction::Previous), month(2026, 10));
}

#[test]
fn next_shows_month_after() {
    assert_eq!(after(SummaryAction::Next), month(2026, 12));
}

#[test]
fn picked_month_input_value_is_shown() {
    assert_eq!(after(SummaryAction::Pick("2024-02".into())), month(2024, 2));
}

#[test]
fn unreadable_pick_keeps_month() {
    assert_eq!(after(SummaryAction::Pick(String::new())), month(2026, 11));
}

#[test]
fn this_month_returns_to_today() {
    let mut state = SummaryState::new(date(2026, 11, 25));
    let _ = state.apply(SummaryAction::Previous, &data());
    let _ = state.apply(SummaryAction::ThisMonth(date(2026, 11, 25)), &data());
    assert_eq!(state.month, month(2026, 11));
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
