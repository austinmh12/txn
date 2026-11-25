use super::*;
use crate::state::tests::fixtures::date;

fn month(year: i32, number: u32) -> Month {
    Month::new(year, number).unwrap()
}

fn after(action: MonthAction) -> Month {
    action.apply(month(2026, 11))
}

#[test]
fn previous_shows_month_before() {
    assert_eq!(after(MonthAction::Previous), month(2026, 10));
}

#[test]
fn next_shows_month_after() {
    assert_eq!(after(MonthAction::Next), month(2026, 12));
}

#[test]
fn picked_month_input_value_is_shown() {
    assert_eq!(after(MonthAction::Pick("2024-02".into())), month(2024, 2));
}

#[test]
fn unreadable_pick_keeps_month() {
    assert_eq!(after(MonthAction::Pick(String::new())), month(2026, 11));
}

#[test]
fn this_month_returns_to_today() {
    let shown = MonthAction::ThisMonth(date(2026, 11, 25)).apply(month(2020, 1));
    assert_eq!(shown, month(2026, 11));
}
