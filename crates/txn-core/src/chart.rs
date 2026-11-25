//! The Summary page's balance chart: which accounts are plotted and in which
//! colour, the y axis, and compact axis labels.
//!
//! At most [`MAX_SERIES`] accounts are plotted at once so every line keeps a
//! colour that stays distinguishable, including for colour-blind readers.
//! Until the user picks, the largest accounts are shown. An account keeps its
//! colour slot for as long as it is plotted, so toggling one account never
//! repaints the others.

use crate::model::{Account, AccountId};
use crate::money::Money;
use crate::summary::MonthSummary;

/// Most accounts plotted at once (one per palette colour).
pub const MAX_SERIES: usize = 8;

/// Series colours for light backgrounds, by slot (`0xRRGGBB`): blue, orange,
/// aqua, yellow, magenta, green, violet, red.
pub const SERIES_COLORS_LIGHT: [u32; MAX_SERIES] = [
    0x002a_78d6,
    0x00eb_6834,
    0x001b_af7a,
    0x00ed_a100,
    0x00e8_7ba4,
    0x0000_8300,
    0x0062_50d6,
    0x00e3_4948,
];

/// The same hues stepped for dark backgrounds (terminals), by slot.
pub const SERIES_COLORS_DARK: [u32; MAX_SERIES] = [
    0x0039_87e5,
    0x00d9_5926,
    0x0019_9e70,
    0x00c9_8500,
    0x00d5_5181,
    0x0000_8300,
    0x0090_85e9,
    0x00e6_6767,
];

/// Returned when turning on an account while [`MAX_SERIES`] are plotted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("at most {MAX_SERIES} accounts can be charted at once; hide one first")]
pub struct ChartFull;

/// One plotted account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChartSeries<'a> {
    /// Index of the account in [`MonthSummary::lines`].
    pub line: usize,
    /// The account.
    pub account: &'a Account,
    /// Colour slot, `0..MAX_SERIES`; index into the `SERIES_COLORS_*` arrays.
    pub slot: usize,
    /// End-of-day balance for each day of the month, oldest first.
    pub points: Vec<Money>,
}

/// Which accounts the chart plots.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChartSelection {
    /// `(account, colour slot)` pairs once the user has toggled something;
    /// `None` while the largest accounts are picked automatically.
    chosen: Option<Vec<(AccountId, usize)>>,
}

impl ChartSelection {
    /// Whether the plotted accounts are still picked automatically.
    #[must_use]
    pub fn is_automatic(&self) -> bool {
        self.chosen.is_none()
    }

    /// Goes back to plotting the largest accounts.
    pub fn reset(&mut self) {
        self.chosen = None;
    }

    /// The colour slot of `id` if it is plotted.
    #[must_use]
    pub fn slot_of(&self, id: AccountId, summary: &MonthSummary) -> Option<usize> {
        self.resolved(summary)
            .into_iter()
            .find_map(|(chosen, slot)| (chosen == id).then_some(slot))
    }

    /// Plots `id` if it is hidden, or hides it if it is plotted.
    ///
    /// # Errors
    ///
    /// [`ChartFull`] when `id` is hidden and [`MAX_SERIES`] accounts are
    /// already plotted.
    pub fn toggle(&mut self, id: AccountId, summary: &MonthSummary) -> Result<(), ChartFull> {
        let chosen = self.chosen.get_or_insert_with(|| automatic(summary));
        if let Some(position) = chosen.iter().position(|(chosen, _)| *chosen == id) {
            chosen.remove(position);
            return Ok(());
        }
        if chosen.len() >= MAX_SERIES {
            return Err(ChartFull);
        }
        let slot = (0..MAX_SERIES)
            .find(|slot| chosen.iter().all(|(_, used)| used != slot))
            .ok_or(ChartFull)?;
        chosen.push((id, slot));
        Ok(())
    }

    /// The plotted accounts, in the order of [`MonthSummary::lines`].
    #[must_use]
    pub fn series<'a>(&self, summary: &'a MonthSummary) -> Vec<ChartSeries<'a>> {
        let chosen = self.resolved(summary);
        summary
            .lines
            .iter()
            .enumerate()
            .filter_map(|(line, summary_line)| {
                let slot = chosen
                    .iter()
                    .find_map(|(id, slot)| (*id == summary_line.account.id).then_some(*slot))?;
                Some(ChartSeries {
                    line,
                    account: &summary_line.account,
                    slot,
                    points: summary
                        .days
                        .iter()
                        .map(|day| day.balances.get(line).copied().unwrap_or_default())
                        .collect(),
                })
            })
            .collect()
    }

    fn resolved(&self, summary: &MonthSummary) -> Vec<(AccountId, usize)> {
        self.chosen.clone().unwrap_or_else(|| automatic(summary))
    }
}

/// The [`MAX_SERIES`] accounts with the largest month-end balances (either
/// sign), given slots in table order.
fn automatic(summary: &MonthSummary) -> Vec<(AccountId, usize)> {
    let mut by_size: Vec<usize> = (0..summary.lines.len()).collect();
    by_size
        .sort_by_key(|&i| std::cmp::Reverse(summary.lines[i].movement.end.cents().unsigned_abs()));
    by_size.truncate(MAX_SERIES);
    by_size.sort_unstable();
    by_size
        .into_iter()
        .enumerate()
        .map(|(slot, i)| (summary.lines[i].account.id, slot))
        .collect()
}

/// A y axis with round-number ticks covering some balances.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Axis {
    /// Bottom of the axis (a tick).
    pub min: Money,
    /// Top of the axis (a tick).
    pub max: Money,
    /// Distance between ticks; at least one dollar.
    pub step: Money,
}

impl Axis {
    /// The smallest axis with 1/2/5×10ⁿ dollar ticks, about four intervals,
    /// covering every value. With no values, `$0` to `$100`.
    #[must_use]
    pub fn fit(values: impl IntoIterator<Item = Money>) -> Self {
        let (low, high) = values
            .into_iter()
            .map(Money::cents)
            .fold(None, |range: Option<(i64, i64)>, v| {
                Some(range.map_or((v, v), |(lo, hi)| (lo.min(v), hi.max(v))))
            })
            .unwrap_or((0, 10_000));
        let (low, high) = if low == high {
            (low - 100, high + 100)
        } else {
            (low, high)
        };
        let raw = ((high - low) / 4).max(100);
        let mut magnitude = 1_i64;
        while magnitude.saturating_mul(10) <= raw {
            magnitude *= 10;
        }
        let step = [1, 2, 5, 10]
            .iter()
            .map(|m| m * magnitude)
            .find(|step| *step >= raw)
            .unwrap_or(10 * magnitude);
        Self {
            min: Money::from_cents(low.div_euclid(step) * step),
            max: Money::from_cents(-((-high).div_euclid(step)) * step),
            step: Money::from_cents(step),
        }
    }

    /// Tick values from `min` to `max`, ascending.
    #[must_use]
    pub fn ticks(&self) -> Vec<Money> {
        let step = self.step.cents().max(1);
        let count = (self.max - self.min).cents() / step;
        (0..=count)
            .map(|i| Money::from_cents(self.min.cents() + i * step))
            .collect()
    }

    /// Where `value` sits on the axis: 0.0 at `min`, 1.0 at `max`.
    #[must_use]
    #[expect(
        clippy::cast_precision_loss,
        reason = "screen positions do not need cent precision"
    )]
    pub fn fraction(&self, value: Money) -> f64 {
        let span = (self.max - self.min).cents();
        if span == 0 {
            return 0.5;
        }
        (value - self.min).cents() as f64 / span as f64
    }
}

/// A short axis label: `$500`, `$2.5k`, `-$40k`, `$1.2M`.
#[must_use]
pub fn compact_dollars(amount: Money) -> String {
    let sign = if amount.is_negative() { "-" } else { "" };
    let dollars = amount.cents().unsigned_abs() / 100;
    let (scaled, suffix) = match dollars {
        0..1_000 => return format!("{sign}${dollars}"),
        1_000..1_000_000 => (dollars, "k"),
        _ => (dollars / 1_000, "M"),
    };
    // Tenths of a thousand, rounded half up.
    let tenths = (scaled * 10 + 500) / 1_000;
    if tenths % 10 == 0 {
        format!("{sign}${}{suffix}", tenths / 10)
    } else {
        format!("{sign}${}.{}{suffix}", tenths / 10, tenths % 10)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Transaction;
    use crate::model::fixtures::{account, date, transaction};
    use crate::summary::Month;

    fn cents(values: &[i64]) -> Vec<Money> {
        values.iter().copied().map(Money::from_cents).collect()
    }

    /// Ten tracked accounts; account `i` ends November with `i * $100`,
    /// except account 1 which ends with -$5,000.
    fn summary() -> MonthSummary {
        let payer = {
            let mut a = account(99, "Payer");
            a.tracked = false;
            a
        };
        let accounts: Vec<Account> = (1..=10).map(|i| account(i, &format!("A{i}"))).collect();
        let transactions: Vec<Transaction> = accounts
            .iter()
            .map(|a| {
                if a.id.0 == 1 {
                    transaction(a.id.0, date(2026, 11, 5), "x", 500_000, a, &payer)
                } else {
                    transaction(a.id.0, date(2026, 11, 5), "x", a.id.0 * 10_000, &payer, a)
                }
            })
            .collect();
        let mut all = accounts;
        all.push(payer);
        MonthSummary::build(&all, &transactions, Month::new(2026, 11).unwrap())
    }

    fn plotted(selection: &ChartSelection, summary: &MonthSummary) -> Vec<(i64, usize)> {
        selection
            .series(summary)
            .iter()
            .map(|s| (s.account.id.0, s.slot))
            .collect()
    }

    mod selection {
        use super::*;

        #[test]
        fn starts_automatic() {
            assert!(ChartSelection::default().is_automatic());
        }

        #[test]
        fn automatic_plots_largest_balances_of_either_sign_in_table_order() {
            let summary = summary();
            let ids: Vec<i64> = plotted(&ChartSelection::default(), &summary)
                .into_iter()
                .map(|(id, _)| id)
                .collect();
            assert_eq!(ids, [1, 4, 5, 6, 7, 8, 9, 10]);
        }

        #[test]
        fn automatic_slots_follow_table_order() {
            let summary = summary();
            let slots: Vec<usize> = plotted(&ChartSelection::default(), &summary)
                .into_iter()
                .map(|(_, slot)| slot)
                .collect();
            assert_eq!(slots, (0..8).collect::<Vec<_>>());
        }

        #[test]
        fn hiding_an_account_keeps_the_others_colours() {
            let summary = summary();
            let mut selection = ChartSelection::default();
            let before = plotted(&selection, &summary);
            selection.toggle(AccountId(5), &summary).unwrap();
            let expected: Vec<(i64, usize)> =
                before.into_iter().filter(|(id, _)| *id != 5).collect();
            assert_eq!(plotted(&selection, &summary), expected);
        }

        #[test]
        fn showing_an_account_takes_the_freed_slot() {
            let summary = summary();
            let mut selection = ChartSelection::default();
            selection.toggle(AccountId(5), &summary).unwrap();
            selection.toggle(AccountId(2), &summary).unwrap();
            assert_eq!(selection.slot_of(AccountId(2), &summary), Some(2));
        }

        #[test]
        fn showing_a_ninth_account_is_refused() {
            let summary = summary();
            let mut selection = ChartSelection::default();
            assert_eq!(selection.toggle(AccountId(2), &summary), Err(ChartFull));
        }

        #[test]
        fn refused_toggle_leaves_selection_unchanged() {
            let summary = summary();
            let mut selection = ChartSelection::default();
            let _ = selection.toggle(AccountId(2), &summary);
            assert_eq!(selection.slot_of(AccountId(2), &summary), None);
        }

        #[test]
        fn toggling_stops_automatic_choice() {
            let summary = summary();
            let mut selection = ChartSelection::default();
            selection.toggle(AccountId(5), &summary).unwrap();
            assert!(!selection.is_automatic());
        }

        #[test]
        fn hiding_every_account_plots_nothing() {
            let summary = summary();
            let mut selection = ChartSelection::default();
            for (id, _) in plotted(&ChartSelection::default(), &summary) {
                selection.toggle(AccountId(id), &summary).unwrap();
            }
            assert_eq!(selection.series(&summary), []);
        }

        #[test]
        fn reset_returns_to_automatic() {
            let summary = summary();
            let mut selection = ChartSelection::default();
            selection.toggle(AccountId(5), &summary).unwrap();
            selection.reset();
            assert_eq!(selection, ChartSelection::default());
        }

        #[test]
        fn series_points_are_daily_balances() {
            let summary = summary();
            let series = ChartSelection::default().series(&summary);
            let four = series
                .iter()
                .find(|s| s.account.id == AccountId(4))
                .unwrap();
            assert_eq!(
                (four.points.len(), four.points[3], four.points[4]),
                (30, Money::ZERO, Money::from_cents(40_000))
            );
        }

        #[test]
        fn series_line_indexes_summary_lines() {
            let summary = summary();
            let series = ChartSelection::default().series(&summary);
            assert!(
                series
                    .iter()
                    .all(|s| summary.lines[s.line].account == *s.account)
            );
        }
    }

    mod axis {
        use super::*;

        #[test]
        fn rounds_out_to_nice_ticks() {
            let axis = Axis::fit(cents(&[-1_472_355, 3_722_571]));
            assert_eq!(axis.ticks(), cents(&[-2_000_000, 0, 2_000_000, 4_000_000]));
        }

        #[test]
        fn hundreds_get_two_hundred_dollar_ticks() {
            let axis = Axis::fit(cents(&[0, 79_918]));
            assert_eq!(axis.ticks(), cents(&[0, 20_000, 40_000, 60_000, 80_000]));
        }

        #[test]
        fn small_range_uses_small_steps() {
            let axis = Axis::fit(cents(&[4_823, 22_123]));
            assert_eq!(axis.step, Money::from_cents(5_000));
        }

        #[test]
        fn covers_every_value() {
            let values = cents(&[-36_160, 199_947, 49_23]);
            let axis = Axis::fit(values.clone());
            assert!(values.iter().all(|v| axis.min <= *v && *v <= axis.max));
        }

        #[test]
        fn flat_values_get_a_band_around_them() {
            let axis = Axis::fit(cents(&[50_000, 50_000]));
            assert!(axis.min < Money::from_cents(50_000) && axis.max > Money::from_cents(50_000));
        }

        #[test]
        fn no_values_is_zero_to_one_hundred() {
            assert_eq!(
                Axis::fit([])
                    .ticks()
                    .first()
                    .zip(Axis::fit([]).ticks().last()),
                Some((&Money::ZERO, &Money::from_cents(10_000)))
            );
        }

        #[test]
        fn step_is_at_least_a_dollar() {
            assert_eq!(Axis::fit(cents(&[1, 3])).step, Money::from_cents(100));
        }

        #[test]
        fn fraction_maps_min_to_zero_and_max_to_one() {
            let axis = Axis::fit(cents(&[0, 10_000]));
            assert_eq!(
                (axis.fraction(axis.min), axis.fraction(axis.max)),
                (0.0, 1.0)
            );
        }
    }

    mod compact_dollars {
        use super::*;

        #[test]
        fn small_amounts_are_whole_dollars() {
            assert_eq!(compact_dollars(Money::from_cents(50_099)), "$500");
        }

        #[test]
        fn thousands_use_k() {
            assert_eq!(compact_dollars(Money::from_cents(4_000_000)), "$40k");
        }

        #[test]
        fn thousands_keep_one_decimal() {
            assert_eq!(compact_dollars(Money::from_cents(250_000)), "$2.5k");
        }

        #[test]
        fn negatives_lead_with_minus() {
            assert_eq!(compact_dollars(Money::from_cents(-1_500_000)), "-$15k");
        }

        #[test]
        fn millions_use_m() {
            assert_eq!(compact_dollars(Money::from_cents(120_000_000)), "$1.2M");
        }

        #[test]
        fn zero_is_zero_dollars() {
            assert_eq!(compact_dollars(Money::ZERO), "$0");
        }
    }
}
