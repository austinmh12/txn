//! Spreadsheet-like styling shared by every page: grey header cells, thin
//! borders, bold labels and red/green money cells.
//!
//! The light "Google Sheet" colours are used as-is in light mode. In dark
//! mode header cells and title bars switch to the theme's secondary colours;
//! the pastel money/tint cells keep their light backgrounds and dark
//! [`SHEET_TEXT`], so they stay readable on either background.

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
/// Dark green of success messages on a light background.
const SUCCESS_TEXT: u32 = 0x0018_7a3d;

/// `color` at `alpha` opacity laid over white, as an opaque colour, so a
/// faint tint looks the same (and keeps [`SHEET_TEXT`] readable) on light
/// and dark windows.
pub fn tint(color: u32, alpha: f32) -> Hsla {
    let alpha = alpha.clamp(0.0, 1.0);
    let base = rgb(color);
    let over_white = |channel: f32| 1.0 - alpha * (1.0 - channel);
    Hsla::from(Rgba {
        r: over_white(base.r),
        g: over_white(base.g),
        b: over_white(base.b),
        a: 1.0,
    })
}

/// Background and text colour of header cells and panel title bars: the
/// sheet grey in light mode, the theme's secondary colour in dark mode.
pub fn header_colors(cx: &App) -> (Hsla, Hsla) {
    let theme = cx.theme();
    if theme.is_dark() {
        (theme.secondary, theme.foreground)
    } else {
        (rgb(HEADER_BG).into(), rgb(SHEET_TEXT).into())
    }
}

/// Colour of success text such as the status bar after a save.
pub fn success_color(cx: &App) -> Hsla {
    let theme = cx.theme();
    if theme.is_dark() {
        theme.success
    } else {
        rgb(SUCCESS_TEXT).into()
    }
}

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
pub fn header_cell(
    text: impl Into<SharedString>,
    width: Option<f32>,
    align: Align,
    cx: &App,
) -> Div {
    let (background, foreground) = header_colors(cx);
    cell_base(width, align)
        .bg(background)
        .text_color(foreground)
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
    cx: &App,
) -> gpui_kit::Stateful<Div> {
    let text = match arrow {
        Some(arrow) => format!("{label} {arrow}"),
        None => label.to_owned(),
    };
    gpui_kit::InteractiveElement::id(header_cell(text, width, align, cx), id.into())
        .cursor_pointer()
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
    let (background, foreground) = header_colors(cx);
    v_flex()
        .border_1()
        .border_color(border_color(cx))
        .bg(cx.theme().background)
        .child(
            h_flex()
                .justify_between()
                .px_2()
                .py_1()
                .bg(background)
                .text_color(foreground)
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

    mod tint {
        use super::*;

        #[test]
        fn zero_alpha_is_white() {
            assert_eq!(Rgba::from(tint(0x00ff_0000, 0.0)), rgb(0x00ff_ffff));
        }

        #[test]
        fn full_alpha_is_the_colour() {
            assert_eq!(Rgba::from(tint(0x0000_00ff, 1.0)), rgb(0x0000_00ff));
        }

        #[test]
        fn is_opaque() {
            assert!((tint(0x0012_3456, 0.3).a - 1.0).abs() < f32::EPSILON);
        }
    }

    mod theme_colours {
        use gpui_kit::TestAppContext;
        use gpui_kit::component::{Theme, ThemeMode};

        use super::*;

        fn in_mode<R>(cx: &mut TestAppContext, mode: ThemeMode, f: impl Fn(&App) -> R) -> R {
            cx.update(|cx| {
                gpui_kit::init(cx);
                Theme::change(mode, None, cx);
                f(cx)
            })
        }

        #[gpui_kit::test]
        fn light_header_keeps_sheet_grey(cx: &mut TestAppContext) {
            let (bg, _) = in_mode(cx, ThemeMode::Light, header_colors);
            assert_eq!(bg, Hsla::from(rgb(HEADER_BG)));
        }

        #[gpui_kit::test]
        fn dark_header_follows_theme(cx: &mut TestAppContext) {
            let colours = in_mode(cx, ThemeMode::Dark, |cx| {
                (
                    header_colors(cx),
                    (cx.theme().secondary, cx.theme().foreground),
                )
            });
            assert_eq!(colours.0, colours.1);
        }

        #[gpui_kit::test]
        fn dark_success_text_follows_theme(cx: &mut TestAppContext) {
            let colours = in_mode(cx, ThemeMode::Dark, |cx| {
                (success_color(cx), cx.theme().success)
            });
            assert_eq!(colours.0, colours.1);
        }

        #[gpui_kit::test]
        fn light_success_text_is_sheet_green(cx: &mut TestAppContext) {
            let colour = in_mode(cx, ThemeMode::Light, success_color);
            assert_eq!(colour, Hsla::from(rgb(SUCCESS_TEXT)));
        }
    }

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
