//! Spreadsheet-like styling shared by every page: grey header cells, thin
//! borders, bold labels and red/green money cells.

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::{
    App, Div, FontWeight, Hsla, IntoElement, ParentElement, Rgba, SharedString, Styled, div,
    prelude::FluentBuilder as _, px, rgb,
};
use txn_core::{Money, Tone};

use crate::grid::Align;

/// Background of positive amounts, matching the Google Sheet.
const POSITIVE_BG: u32 = 0x00b7_e1cd;
/// Background of negative amounts, matching the Google Sheet.
const NEGATIVE_BG: u32 = 0x00e9_9a9a;
/// Background of a month-end balance that did not change, matching the Google Sheet.
const UNCHANGED_BG: u32 = 0x00fc_e8b2;
/// Grey of header cells.
const HEADER_BG: u32 = 0x00ef_efef;
/// Text drawn on the light red/green/grey sheet backgrounds.
pub const SHEET_TEXT: u32 = 0x0020_2124;

/// Background colour for a money cell, `None` for zero.
pub fn tone_background(tone: Tone) -> Option<Rgba> {
    match tone {
        Tone::Positive => Some(rgb(POSITIVE_BG)),
        Tone::Negative => Some(rgb(NEGATIVE_BG)),
        Tone::Zero => None,
    }
}

/// Background of a month-end balance by how it moved: green up, red down,
/// yellow unchanged.
pub fn change_background(tone: Tone) -> Rgba {
    match tone {
        Tone::Positive => rgb(POSITIVE_BG),
        Tone::Negative => rgb(NEGATIVE_BG),
        Tone::Zero => rgb(UNCHANGED_BG),
    }
}

/// A money cell coloured by [`change_background`] of `tone`.
pub fn change_cell(amount: Money, tone: Tone, width: Option<f32>) -> Div {
    cell_base(width, Align::Right)
        .bg(change_background(tone))
        .text_color(rgb(SHEET_TEXT))
        .child(amount.to_string())
}

/// Thin cell border colour from the theme.
pub fn border_color(cx: &App) -> Hsla {
    cx.theme().border
}

/// A grey, bold header cell `width` pixels wide (`None` grows to fill).
pub fn header_cell(text: impl Into<SharedString>, width: Option<f32>, align: Align) -> Div {
    cell_base(width, align)
        .bg(rgb(HEADER_BG))
        .text_color(rgb(SHEET_TEXT))
        .font_weight(FontWeight::BOLD)
        .child(text.into())
}

/// A [`header_cell`] that sorts by its column when clicked: shows `arrow`
/// (e.g. `"▲"`) when it is the sorted column.
pub fn sort_header(
    id: impl Into<SharedString>,
    label: &str,
    arrow: Option<&str>,
    width: Option<f32>,
    align: Align,
) -> gpui_kit::Stateful<Div> {
    let text = match arrow {
        Some(arrow) => format!("{label} {arrow}"),
        None => label.to_owned(),
    };
    gpui_kit::InteractiveElement::id(header_cell(text, width, align), id.into()).cursor_pointer()
}

/// A plain text cell.
pub fn text_cell(text: impl Into<SharedString>, width: Option<f32>, align: Align) -> Div {
    cell_base(width, align).child(text.into())
}

/// A money cell, coloured red/green when `toned`.
pub fn money_cell(amount: Money, width: Option<f32>, toned: bool) -> Div {
    let background = if toned {
        tone_background(amount.tone())
    } else {
        None
    };
    cell_base(width, Align::Right)
        .when_some(background, |cell, bg| {
            cell.bg(bg).text_color(rgb(SHEET_TEXT))
        })
        .child(amount.to_string())
}

fn cell_base(width: Option<f32>, align: Align) -> Div {
    h_flex()
        .h(px(28.))
        .px_2()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .map(|cell| match width {
            Some(w) => cell.w(px(w)).flex_shrink_0(),
            None => cell.flex_1().min_w(px(80.)),
        })
        .when(align == Align::Right, gpui_kit::Styled::justify_end)
}

/// A table row: cells side by side with a bottom border.
pub fn sheet_row(cx: &App) -> Div {
    h_flex()
        .w_full()
        .border_b_1()
        .border_color(border_color(cx))
        .text_sm()
}

/// A bordered panel with a grey title bar, as used for each sheet area.
pub fn panel(title: impl Into<SharedString>, cx: &App) -> Div {
    panel_with_total(title, None, cx)
}

/// A [`panel`] whose title bar also shows `total` on the right.
pub fn panel_with_total(title: impl Into<SharedString>, total: Option<Money>, cx: &App) -> Div {
    v_flex()
        .border_1()
        .border_color(border_color(cx))
        .bg(cx.theme().background)
        .child(
            h_flex()
                .justify_between()
                .px_2()
                .py_1()
                .bg(rgb(HEADER_BG))
                .text_color(rgb(SHEET_TEXT))
                .border_b_1()
                .border_color(border_color(cx))
                .font_weight(FontWeight::BOLD)
                .child(title.into())
                .children(total.map(|t| t.to_string())),
        )
}

/// A labelled form field: bold label above the control.
pub fn field(label: &'static str, control: impl IntoElement) -> Div {
    v_flex()
        .gap_1()
        .child(div().text_sm().font_weight(FontWeight::BOLD).child(label))
        .child(control)
}

/// Muted note beside a disabled Save button saying what is still missing,
/// e.g. "Fill in amount and to account to save". `None` when nothing is.
pub fn save_hint(hint: Option<String>, cx: &App) -> Option<Div> {
    hint.map(|hint| {
        div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(hint)
    })
}

/// Muted placeholder text for empty tables.
pub fn empty_note(text: &'static str, cx: &App) -> Div {
    div()
        .p_2()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    mod change_background {
        use super::*;

        #[test]
        fn unchanged_is_yellow() {
            assert_eq!(change_background(Tone::Zero), rgb(UNCHANGED_BG));
        }

        #[test]
        fn rise_matches_positive_money_colour() {
            assert_eq!(
                Some(change_background(Tone::Positive)),
                tone_background(Tone::Positive)
            );
        }

        #[test]
        fn fall_matches_negative_money_colour() {
            assert_eq!(
                Some(change_background(Tone::Negative)),
                tone_background(Tone::Negative)
            );
        }
    }
}
