//! Geometry and text of the Details page's tiered pies, in `viewBox` units.
//!
//! The SVG is 200 by 200 with the centre at (100, 100); angles are fractions
//! of a turn, clockwise from 12 o'clock, as in `txn_core::details::Slice`.

use std::f64::consts::TAU;
use std::fmt::Write as _;

/// `viewBox` side.
pub const SIZE: f64 = 200.0;
/// Centre of the pie on both axes.
pub const CENTER: f64 = 100.0;
/// Radius of the outermost ring.
pub const RADIUS: f64 = 96.0;
/// Below this much of a turn missing, a slice is drawn as a whole ring.
const FULL_TURN: f64 = 0.999_999;

/// The point at `turn` (fraction of a turn clockwise from 12 o'clock) and
/// `radius`.
fn point(turn: f64, radius: f64) -> (f64, f64) {
    let angle = turn * TAU;
    (CENTER + radius * angle.sin(), CENTER - radius * angle.cos())
}

/// A full circle of `radius` as two half arcs.
fn circle(radius: f64) -> String {
    let (top, bottom) = (CENTER - radius, CENTER + radius);
    format!(
        "M{CENTER:.2},{top:.2} A{radius:.2},{radius:.2} 0 1 1 {CENTER:.2},{bottom:.2} \
         A{radius:.2},{radius:.2} 0 1 1 {CENTER:.2},{top:.2} Z"
    )
}

/// SVG path data (use `fill-rule="evenodd"`) of the annular sector from
/// turn `start` to `end` between `radii` (fractions of [`RADIUS`], as from
/// `Period::radii`). An inner radius of 0 gives a wedge; a slice of a whole
/// turn gives a full ring (or disc) so the arcs don't collapse.
pub fn slice_path(start: f64, end: f64, radii: (f64, f64)) -> String {
    let (inner, outer) = (radii.0 * RADIUS, radii.1 * RADIUS);
    if end - start >= FULL_TURN {
        return if inner > 0.0 {
            format!("{} {}", circle(outer), circle(inner))
        } else {
            circle(outer)
        };
    }
    let large = u8::from(end - start > 0.5);
    let (ox0, oy0) = point(start, outer);
    let (ox1, oy1) = point(end, outer);
    let mut path =
        format!("M{ox0:.2},{oy0:.2} A{outer:.2},{outer:.2} 0 {large} 1 {ox1:.2},{oy1:.2} ");
    if inner > 0.0 {
        let (ix0, iy0) = point(start, inner);
        let (ix1, iy1) = point(end, inner);
        let _ = write!(
            path,
            "L{ix1:.2},{iy1:.2} A{inner:.2},{inner:.2} 0 {large} 0 {ix0:.2},{iy0:.2} Z"
        );
    } else {
        let _ = write!(path, "L{CENTER:.2},{CENTER:.2} Z");
    }
    path
}

/// The pie coordinates (`Pie::slice_at`: centre 0,0, outer radius 1, y
/// down) of a pointer at (`x`, `y`) CSS pixels inside the SVG as drawn,
/// `width` by `height` pixels. An empty box maps outside the pie.
#[must_use]
pub fn pie_point(x: f64, y: f64, width: f64, height: f64) -> (f64, f64) {
    if width <= 0.0 || height <= 0.0 {
        return (f64::INFINITY, f64::INFINITY);
    }
    let to_pie = |offset: f64, size: f64| (offset / size * SIZE - CENTER) / RADIUS;
    (to_pie(x, width), to_pie(y, height))
}

/// Accessible name of a pie: "Debit by category: month, year to date and all time".
pub fn aria_label(heading: &str, rows: &str) -> String {
    format!(
        "{heading} by {}: month, year to date and all time",
        rows.to_lowercase()
    )
}

#[cfg(test)]
#[path = "tests/pie.rs"]
mod tests;
