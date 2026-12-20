//! Geometry of the Summary page's SVG balance chart, in `viewBox` units.
//!
//! The SVG scales to its container, so positions here are fixed numbers and
//! the tooltip is placed by percentage of the width.

use chrono::{Days, NaiveDate};
use txn_core::Money;
use txn_core::chart::{Axis, compact_dollars};

/// `viewBox` width.
pub const WIDTH: f64 = 640.0;
/// `viewBox` height.
pub const HEIGHT: f64 = 280.0;
/// Room left of the plot for y labels.
pub const LEFT: f64 = 52.0;
/// Room right of the plot.
pub const RIGHT: f64 = 12.0;
/// Room above the plot.
pub const TOP: f64 = 10.0;
/// Room below the plot for x labels.
pub const BOTTOM: f64 = 26.0;

/// Maps days (or, for the Net worth chart, months) and balances to chart
/// coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChartGeometry {
    axis: Axis,
    days: usize,
}

impl ChartGeometry {
    /// A chart of `days` days on `axis`.
    pub fn new(axis: Axis, days: usize) -> Self {
        Self { axis, days }
    }

    /// Horizontal position of day index `day` (0 = the 1st).
    #[expect(clippy::cast_precision_loss, reason = "a month has at most 31 days")]
    pub fn x(&self, day: usize) -> f64 {
        let plot = WIDTH - LEFT - RIGHT;
        if self.days < 2 {
            return LEFT + plot / 2.0;
        }
        LEFT + plot * day as f64 / (self.days - 1) as f64
    }

    /// Vertical position of `value`.
    pub fn y(&self, value: Money) -> f64 {
        TOP + (HEIGHT - TOP - BOTTOM) * (1.0 - self.axis.fraction(value))
    }

    /// SVG path data drawing straight lines through one point per day.
    pub fn path(&self, points: &[Money]) -> String {
        points
            .iter()
            .enumerate()
            .map(|(day, value)| {
                let command = if day == 0 { 'M' } else { 'L' };
                format!("{command}{:.1},{:.1}", self.x(day), self.y(*value))
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Gridline positions and labels, bottom to top.
    pub fn y_ticks(&self) -> Vec<(f64, String)> {
        self.axis
            .ticks()
            .into_iter()
            .map(|tick| (self.y(tick), compact_dollars(tick)))
            .collect()
    }

    /// Weekly x labels from `first` (the 1st): "Nov 1", "Nov 8", …
    pub fn x_ticks(&self, first: NaiveDate) -> Vec<(f64, String)> {
        (0..self.days)
            .step_by(7)
            .filter_map(|day| {
                let date = first.checked_add_days(Days::new(u64::try_from(day).ok()?))?;
                Some((self.x(day), date.format("%b %-d").to_string()))
            })
            .collect()
    }

    /// X positions of labels given by point index (the Net worth chart's
    /// `NetWorth::x_labels`); indices past the end are dropped.
    pub fn index_ticks(&self, labels: Vec<(usize, String)>) -> Vec<(f64, String)> {
        labels
            .into_iter()
            .filter(|(index, _)| *index < self.days)
            .map(|(index, label)| (self.x(index), label))
            .collect()
    }

    /// The hover target for `day`: `(left, width)` of a full-height column
    /// reaching halfway to its neighbours, so columns tile the plot.
    pub fn column(&self, day: usize) -> (f64, f64) {
        let left = if day == 0 {
            LEFT
        } else {
            f64::midpoint(self.x(day - 1), self.x(day))
        };
        let right = if day + 1 >= self.days {
            WIDTH - RIGHT
        } else {
            f64::midpoint(self.x(day), self.x(day + 1))
        };
        (left, right - left)
    }

    /// `x(day)` as a percentage of the chart width, for placing HTML over it.
    pub fn percent_x(&self, day: usize) -> f64 {
        self.x(day) / WIDTH * 100.0
    }
}

#[cfg(test)]
#[path = "tests/chart.rs"]
mod tests;
