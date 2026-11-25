//! Inline styles for the Details page's share bars and shaded year cells.

use txn_core::Money;
use txn_core::details::Section;

use super::format::rgb_hex;

/// Style of a share bar `share` (0.0 to 1.0) of its cell wide, in the
/// section's colour.
pub fn bar_style(section: &Section, share: f64) -> String {
    format!(
        "width: {:.1}%; background: {}",
        share.clamp(0.0, 1.0) * 100.0,
        rgb_hex(section.flow.color())
    )
}

/// Background of a year-grid cell: the section's colour, deeper for larger
/// amounts relative to the section's largest month; none for zero.
pub fn shade_style(section: &Section, amount: Money) -> Option<String> {
    if !amount.is_positive() {
        return None;
    }
    let [_, r, g, b] = section.flow.color().to_be_bytes();
    let alpha = 0.12 + 0.68 * section.intensity(amount);
    Some(format!("background: rgba({r}, {g}, {b}, {alpha:.2})"))
}

#[cfg(test)]
#[path = "tests/details.rs"]
mod tests;
