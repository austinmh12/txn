use txn_core::Money;
use txn_core::chart::Axis;

use super::*;
use crate::state::tests::fixtures::date;

/// $0–$1,000 over a 30-day month.
fn geometry() -> ChartGeometry {
    let axis = Axis::fit([Money::ZERO, Money::from_cents(100_000)]);
    ChartGeometry::new(axis, 30)
}

#[test]
fn first_day_is_at_plot_left() {
    assert!((geometry().x(0) - LEFT).abs() < 1e-9);
}

#[test]
fn last_day_is_at_plot_right() {
    assert!((geometry().x(29) - (WIDTH - RIGHT)).abs() < 1e-9);
}

#[test]
fn axis_max_is_at_plot_top() {
    assert!((geometry().y(Money::from_cents(100_000)) - TOP).abs() < 1e-9);
}

#[test]
fn axis_min_is_at_plot_bottom() {
    assert!((geometry().y(Money::ZERO) - (HEIGHT - BOTTOM)).abs() < 1e-9);
}

#[test]
fn path_moves_then_draws_lines() {
    let path = geometry().path(&[Money::ZERO, Money::from_cents(100_000)]);
    assert_eq!(
        path,
        format!(
            "M{LEFT:.1},{:.1} L{:.1},{TOP:.1}",
            HEIGHT - BOTTOM,
            geometry().x(1)
        )
    );
}

#[test]
fn y_ticks_are_labelled_compactly() {
    let labels: Vec<String> = geometry().y_ticks().into_iter().map(|(_, l)| l).collect();
    assert_eq!(labels, ["$0", "$500", "$1k"]);
}

#[test]
fn x_ticks_fall_weekly_from_the_first() {
    let labels: Vec<String> = geometry()
        .x_ticks(date(2026, 11, 1))
        .into_iter()
        .map(|(_, l)| l)
        .collect();
    assert_eq!(labels, ["Nov 1", "Nov 8", "Nov 15", "Nov 22", "Nov 29"]);
}

#[test]
fn hover_columns_tile_the_plot_without_gaps() {
    let g = geometry();
    let (first_x, _) = g.column(0);
    let (last_x, last_w) = g.column(29);
    let total: f64 = (0..30).map(|d| g.column(d).1).sum();
    assert!(
        (first_x - LEFT).abs() < 1e-9
            && (last_x + last_w - (WIDTH - RIGHT)).abs() < 1e-9
            && (total - (WIDTH - LEFT - RIGHT)).abs() < 1e-9
    );
}

#[test]
fn tooltip_position_is_a_percentage_of_width() {
    assert!((geometry().percent_x(29) - (WIDTH - RIGHT) / WIDTH * 100.0).abs() < 1e-9);
}

#[test]
fn single_day_sits_in_the_middle() {
    let g = ChartGeometry::new(Axis::fit([]), 1);
    assert!((g.x(0) - (LEFT + (WIDTH - LEFT - RIGHT) / 2.0)).abs() < 1e-9);
}

#[test]
fn index_ticks_place_labels_at_their_points() {
    let ticks = geometry().index_ticks(vec![
        (0, "Jan 2026".to_owned()),
        (29, "Dec 2026".to_owned()),
    ]);
    assert_eq!(
        ticks
            .iter()
            .map(|(_, label)| label.as_str())
            .collect::<Vec<_>>(),
        ["Jan 2026", "Dec 2026"]
    );
    assert!((ticks[0].0 - LEFT).abs() < 1e-9 && (ticks[1].0 - (WIDTH - RIGHT)).abs() < 1e-9);
}

#[test]
fn index_ticks_drop_labels_past_the_end() {
    assert!(
        geometry()
            .index_ticks(vec![(30, "Later".to_owned())])
            .is_empty()
    );
}
