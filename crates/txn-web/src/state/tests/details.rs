use txn_core::Month;
use txn_core::details::Details;

use super::*;
use crate::state::tests::fixtures::{data, date};

/// November 2026 of the fixture data: every transaction is Debit.
fn debit() -> Section {
    Details::build(
        &data().transactions,
        Month::new(2026, 11).unwrap(),
        date(2026, 11, 25),
    )
    .debit
}

#[test]
fn bar_width_is_share_as_percent() {
    assert_eq!(
        bar_style(&debit(), 0.25),
        "width: 25.0%; background: #e06666"
    );
}

#[test]
fn bar_width_is_clamped() {
    assert!(bar_style(&debit(), 1.5).starts_with("width: 100.0%"));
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
