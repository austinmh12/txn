//! Display formatting and parsing of form control values.

use chrono::NaiveDate;
use txn_core::chart::MAX_SERIES;
use txn_core::colors::ColorRole;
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

/// CSS class colouring a cell with a theme `role` (the user's colour):
/// `"pos"` for good, `"neg"` for bad, `"flat"` for neutral, `"accent"`.
pub const fn role_class(role: ColorRole) -> &'static str {
    match role {
        ColorRole::Good => "pos",
        ColorRole::Bad => "neg",
        ColorRole::Neutral => "flat",
        ColorRole::Accent => "accent",
    }
}

/// CSS class colouring the **text** of a cell with a theme `role`, no fill:
/// `"text-good"`, `"text-bad"`, `"text-accent"`, or none (normal text) for
/// neutral.
pub const fn text_class(role: ColorRole) -> &'static str {
    match role {
        ColorRole::Good => "text-good",
        ColorRole::Bad => "text-bad",
        ColorRole::Neutral => "",
        ColorRole::Accent => "text-accent",
    }
}

/// CSS colour of chart series `slot`: a custom property set for the current
/// theme by [`super::theme::series_palette_css`], e.g. `var(--series-0)`.
pub fn series_color(slot: usize) -> String {
    format!("var(--series-{})", slot % MAX_SERIES)
}

/// CSS colour of a pie slice or legend swatch: the neutral `--pie-rest`
/// for the combined "Everything else" slice, otherwise [`series_color`].
pub fn slice_color(slot: usize, rest: bool) -> String {
    if rest {
        "var(--pie-rest)".to_owned()
    } else {
        series_color(slot)
    }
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
