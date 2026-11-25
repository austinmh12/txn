use super::*;
use crate::state::tests::fixtures::date;

fn month(year: i32, number: u32) -> Month {
    Month::new(year, number).unwrap()
}

fn after(action: SummaryAction) -> Month {
    let mut state = SummaryState::new(date(2026, 11, 25));
    state.apply(action);
    state.month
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
    state.apply(SummaryAction::Previous);
    state.apply(SummaryAction::ThisMonth(date(2026, 11, 25)));
    assert_eq!(state.month, month(2026, 11));
}
