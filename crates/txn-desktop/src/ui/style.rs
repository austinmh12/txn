//! Spreadsheet-like styling shared by every page: grey header cells, thin
//! borders, bold labels and red/green money cells.
//!
//! The light "Google Sheet" colours are used as-is in light mode. In dark
//! mode header cells and title bars switch to the theme's secondary colours;
//! the pastel money/tint cells keep their light backgrounds and dark
//! [`SHEET_TEXT`], so they stay readable on either background. Money and
//! balance cells use the user's Good/Neutral/Bad colours (see
//! [`crate::ui::palette`]) with text chosen to read on them.

use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    App, Context, Div, EventEmitter, FontWeight, Hsla, IntoElement, ParentElement, Rgba,
    SharedString, Styled, div, prelude::FluentBuilder as _, px, rgb,
};
use txn_core::chart::{SERIES_COLORS_DARK, SERIES_COLORS_LIGHT};
use txn_core::colors::ColorRole;
use txn_core::colors::Palette;
use txn_core::details::{Flow, REST_COLOR_DARK, REST_COLOR_LIGHT};
use txn_core::empty::EmptyState;
use txn_core::messages::{LOW_BALANCE_TITLE, go_to_page};
use txn_core::{Money, Tone};

use crate::grid::Align;
use crate::ui::palette::{
    CellColors, active_palette, cell_colors, change_role, from_hsla, role_text, text_on, to_hsla,
    tone_role,
};
use crate::ui::{PageEvent, row_id};

/// Grey of header cells.
const HEADER_BG: u32 = 0x00ef_efef;
/// Text drawn on the light red/green/grey sheet backgrounds.
pub const SHEET_TEXT: u32 = 0x0020_2124;
/// Dark green of success messages on a light background.
const SUCCESS_TEXT: u32 = 0x0018_7a3d;

/// `color` at `alpha` opacity laid over the opaque colour `base`, as an
/// opaque colour.
pub fn tint_over(color: u32, alpha: f32, base: Hsla) -> Hsla {
    let alpha = alpha.clamp(0.0, 1.0);
    let color = rgb(color);
    let base = Rgba::from(base);
    let mix = |over: f32, under: f32| under + alpha * (over - under);
    Hsla::from(Rgba {
        r: mix(color.r, base.r),
        g: mix(color.g, base.g),
        b: mix(color.b, base.b),
        a: 1.0,
    })
}

/// Background and text of a Jan–Dec grid cell shaded `strength` (0 to 1,
/// relative to the section's biggest month) in the section's own shade
/// colour (`Flow::shade_color`, never red). `window` is the window's
/// background, which the shade fades into; the text is picked to read on it.
pub fn shade_colors(flow: Flow, strength: f32, dark: bool, window: Hsla) -> (Hsla, Hsla) {
    let color = if dark {
        flow.shade_color_dark()
    } else {
        flow.shade_color()
    };
    let background = tint_over(color, 0.12 + 0.68 * strength.clamp(0.0, 1.0), window);
    (background, to_hsla(text_on(from_hsla(background))))
}

/// The colour of chart series `slot` (Summary chart lines, Details pie
/// slices) on a light or `dark` window background.
pub fn series_color(slot: usize, dark: bool) -> Hsla {
    let palette = if dark {
        &SERIES_COLORS_DARK
    } else {
        &SERIES_COLORS_LIGHT
    };
    rgb(palette[slot % palette.len()]).into()
}

/// The grey of a pie's combined "Everything else" slice on a light or
/// `dark` window background.
pub fn rest_color(dark: bool) -> Hsla {
    rgb(if dark {
        REST_COLOR_DARK
    } else {
        REST_COLOR_LIGHT
    })
    .into()
}

/// The colour of a pie slice or legend entry: the rest grey when `rest`,
/// otherwise its series `slot` colour.
pub fn pie_color(slot: usize, rest: bool, dark: bool) -> Hsla {
    if rest {
        rest_color(dark)
    } else {
        series_color(slot, dark)
    }
}

/// A small filled circle in the series colour, for chart legends.
pub fn swatch(slot: usize, dark: bool) -> Div {
    swatch_of(series_color(slot, dark))
}

/// A small filled circle in `color`, for chart legends.
pub fn swatch_of(color: Hsla) -> Div {
    div().size(px(10.)).flex_shrink_0().rounded_full().bg(color)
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

/// Colours of a money cell in `palette`: Good when positive, Bad when
/// negative, `None` for zero.
pub fn tone_background(tone: Tone, palette: &Palette) -> Option<CellColors> {
    tone_role(tone).map(|role| cell_colors(palette, role))
}

/// Colours of a month-end balance by how it moved: Good up, Bad down,
/// Neutral unchanged.
pub fn change_background(tone: Tone, palette: &Palette) -> CellColors {
    cell_colors(palette, change_role(tone))
}

/// `cell` with the background and text of `colors`.
pub fn paint_cell<E: Styled>(cell: E, colors: CellColors) -> E {
    cell.bg(to_hsla(colors.background))
        .text_color(to_hsla(colors.text))
}

/// A money cell coloured by [`change_background`] of `tone` in the active
/// palette.
pub fn change_cell(amount: Money, tone: Tone, width: Option<f32>, cx: &App) -> Div {
    let colors = change_background(tone, &active_palette(cx));
    paint_cell(cell_base(width, Align::Right), colors).child(amount.to_string())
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

/// A money cell, coloured Good/Bad from the active palette when `toned`.
pub fn money_cell(amount: Money, width: Option<f32>, toned: bool, cx: &App) -> Div {
    let colors = if toned {
        tone_background(amount.tone(), &active_palette(cx))
    } else {
        None
    };
    cell_base(width, Align::Right)
        .when_some(colors, paint_cell)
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

/// The low-balance warnings panel (Summary and Lookahead): a
/// [`LOW_BALANCE_TITLE`] panel with one line per warning in the Bad text
/// colour. `None` when there are none, so the panel is hidden.
pub fn low_balance_panel(lines: &[String], cx: &App) -> Option<Div> {
    if lines.is_empty() {
        return None;
    }
    let color = role_text(&active_palette(cx), ColorRole::Bad, cx.theme().is_dark())
        .map_or(cx.theme().danger, to_hsla);
    Some(
        panel(LOW_BALANCE_TITLE, cx).child(
            v_flex()
                .p_2()
                .gap_1()
                .text_sm()
                .text_color(color)
                .children(lines.iter().map(|line| div().child(line.clone()))),
        ),
    )
}

/// Muted placeholder text for empty tables.
pub fn empty_note(text: &'static str, cx: &App) -> Div {
    div()
        .p_2()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

/// An empty table's [`EmptyState`]: its muted text, then a button per page
/// that fixes it (`messages::go_to_page`), each asking the app to show that
/// page. `id` keeps the button ids unique when a page has several.
pub fn empty_state<T: EventEmitter<PageEvent>>(
    state: EmptyState,
    id: &'static str,
    cx: &mut Context<T>,
) -> Div {
    let buttons = state.pages.iter().map(|&page| {
        Button::new(row_id(id, format!("{page:?}")))
            .label(go_to_page(page))
            .xsmall()
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(PageEvent::GoToPage(page))))
    });
    empty_note(state.text, cx).child(h_flex().gap_2().pt_1().children(buttons))
}

#[cfg(test)]
mod tests {
    use super::*;

    mod series_color {
        use super::*;

        #[test]
        fn light_mode_uses_light_palette() {
            assert_eq!(
                series_color(1, false),
                Hsla::from(rgb(SERIES_COLORS_LIGHT[1]))
            );
        }

        #[test]
        fn dark_mode_uses_dark_palette() {
            assert_eq!(
                series_color(1, true),
                Hsla::from(rgb(SERIES_COLORS_DARK[1]))
            );
        }
    }

    mod pie_color {
        use super::*;

        #[test]
        fn rest_is_grey_in_light_mode() {
            assert_eq!(pie_color(3, true, false), Hsla::from(rgb(REST_COLOR_LIGHT)));
        }

        #[test]
        fn rest_is_grey_in_dark_mode() {
            assert_eq!(pie_color(3, true, true), Hsla::from(rgb(REST_COLOR_DARK)));
        }

        #[test]
        fn shown_lines_use_their_slot() {
            assert_eq!(pie_color(2, false, true), series_color(2, true));
        }
    }

    mod tint {
        use super::*;

        #[test]
        fn zero_alpha_is_white() {
            assert_eq!(
                Rgba::from(tint_over(0x00ff_0000, 0.0, rgb(0x00ff_ffff).into())),
                rgb(0x00ff_ffff)
            );
        }

        #[test]
        fn full_alpha_is_the_colour() {
            assert_eq!(
                Rgba::from(tint_over(0x0000_00ff, 1.0, rgb(0x00ff_ffff).into())),
                rgb(0x0000_00ff)
            );
        }

        #[test]
        fn is_opaque() {
            assert!(
                (tint_over(0x0012_3456, 0.3, rgb(0x00ff_ffff).into()).a - 1.0).abs() < f32::EPSILON
            );
        }
    }

    mod shade_colors {
        use txn_core::colors::Rgb;

        use super::*;

        fn white() -> Hsla {
            rgb(0x00ff_ffff).into()
        }

        fn black() -> Hsla {
            rgb(0x0010_1010).into()
        }

        #[test]
        fn light_shade_fades_into_a_white_window() {
            let (bg, _) = shade_colors(Flow::Income, 0.0, false, white());
            assert_eq!(bg, tint_over(Flow::Income.shade_color(), 0.12, white()));
        }

        #[test]
        fn dark_shade_uses_the_dark_colour_over_the_window() {
            let (bg, _) = shade_colors(Flow::Debit, 1.0, true, black());
            assert_eq!(bg, tint_over(Flow::Debit.shade_color_dark(), 0.8, black()));
        }

        #[test]
        fn a_faint_shade_on_a_dark_window_has_light_text() {
            let (_, text) = shade_colors(Flow::Transfer, 0.0, true, black());
            assert_eq!(text, to_hsla(Rgb::from_u32(crate::ui::palette::LIGHT_TEXT)));
        }

        #[test]
        fn a_strong_light_shade_has_dark_text() {
            let (_, text) = shade_colors(Flow::Debit, 1.0, true, black());
            assert_eq!(text, rgb(SHEET_TEXT).into());
        }

        #[test]
        fn the_shade_is_never_red_dominant() {
            for flow in [Flow::Income, Flow::Debit, Flow::Transfer] {
                let (bg, _) = shade_colors(flow, 1.0, false, white());
                let c = Rgba::from(bg);
                assert!(c.r <= c.b || c.r <= c.g, "{flow:?} looks red");
            }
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
        use txn_core::colors::{ColorRole, Palette, Rgb};

        use super::*;

        #[test]
        fn unchanged_keeps_sheet_yellow() {
            assert_eq!(
                change_background(Tone::Zero, &Palette::default()).background,
                Rgb::from_u32(0x00fc_e8b2)
            );
        }

        #[test]
        fn rise_matches_positive_money_colour() {
            let palette = Palette::default();
            assert_eq!(
                Some(change_background(Tone::Positive, &palette)),
                tone_background(Tone::Positive, &palette)
            );
        }

        #[test]
        fn fall_matches_negative_money_colour() {
            let palette = Palette::default();
            assert_eq!(
                Some(change_background(Tone::Negative, &palette)),
                tone_background(Tone::Negative, &palette)
            );
        }

        #[test]
        fn custom_neutral_replaces_yellow() {
            let maroon = Rgb::from_u32(0x006e_2b2b);
            let mut palette = Palette::default();
            palette.set(ColorRole::Neutral, Some(maroon));
            assert_eq!(change_background(Tone::Zero, &palette).background, maroon);
        }

        #[test]
        fn zero_money_is_not_toned() {
            assert_eq!(tone_background(Tone::Zero, &Palette::default()), None);
        }
    }
}
