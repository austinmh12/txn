//! Display formatting and parsing of form control values.

use chrono::NaiveDate;
use txn_core::chart::SERIES_COLORS_LIGHT;
use txn_core::{Money, Tone};

/// CSS class colouring an amount by its [`Tone`]: `"neg"` (red), `"pos"`
/// (green) or none for zero.
pub fn money_class(amount: Money) -> &'static str {
    match amount.tone() {
        Tone::Negative => "neg",
        Tone::Positive => "pos",
        Tone::Zero => "",
    }
}

/// CSS class colouring a month-end balance by how it moved: `"pos"` (green,
/// up), `"neg"` (red, down) or `"flat"` (yellow, unchanged).
pub fn change_class(tone: Tone) -> &'static str {
    match tone {
        Tone::Positive => "pos",
        Tone::Negative => "neg",
        Tone::Zero => "flat",
    }
}

/// CSS colour of chart series `slot` on the light page, e.g. `#2a78d6`.
pub fn series_hex(slot: usize) -> String {
    rgb_hex(SERIES_COLORS_LIGHT[slot % SERIES_COLORS_LIGHT.len()])
}

/// A `0xRRGGBB` colour as CSS, e.g. `#57bb8a`.
pub fn rgb_hex(color: u32) -> String {
    format!("#{color:06x}")
}

/// A date as the value of an `<input type="date">`, e.g. `2026-11-24`.
pub fn date_input_value(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

/// Reads an id from a `<select>` value; the empty "any"/"none" option is `None`.
pub fn parse_id(value: &str) -> Option<i64> {
    value.trim().parse().ok()
}

#[cfg(test)]
#[path = "tests/format.rs"]
mod tests;
