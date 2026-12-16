//! Foldable Summary sections: the clickable heading bar with its ▾/▸ mark, and the
//! jump bar's scrolling.
//!
//! A section heading is a [`fold_panel`]: clicking it asks the page to fold or unfold the
//! section (the page asks the app, which saves the user's settings). The jump bar asks
//! [`SectionMarks::request`] to scroll to a section; the section's panel notices it while it
//! is laid out (it knows where it is on screen) and moves the page's scroll handle there.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::{
    App, Bounds, ClickEvent, Div, FontWeight, InteractiveElement as _, ParentElement as _, Pixels,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Window, canvas,
    point, prelude::FluentBuilder as _, px,
};
use txn_core::SummarySection;
use txn_core::messages::{FOLDED_MARK, UNFOLDED_MARK, fold_toggle};

use crate::ui::row_id;
use crate::ui::style::{border_color, header_colors};

/// The user clicked a section heading (or a jump to a folded section): the
/// section should be folded if open and unfolded if folded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoldToggled(pub SummarySection);

/// How many frames a jump keeps applying: an unfolded section changes the page's height
/// after the first frame, so the scroll limit is only right on the second.
const JUMP_FRAMES: u8 = 2;

#[derive(Default)]
struct MarksState {
    /// The section to scroll to and how many more frames to apply it.
    jump: Cell<Option<(SummarySection, u8)>>,
    /// The scroll handle of the page.
    scroll: RefCell<Option<ScrollHandle>>,
}

/// Shared between the page and its section panels so a jump can find its section.
#[derive(Clone, Default)]
pub struct SectionMarks(Rc<MarksState>);

impl SectionMarks {
    /// Uses `handle` (the page's scroll handle) for jumps.
    pub fn track(&self, handle: ScrollHandle) {
        *self.0.scroll.borrow_mut() = Some(handle);
    }

    /// Scrolls the page to the top of `section` while it is next drawn.
    pub fn request(&self, section: SummarySection) {
        self.0.jump.set(Some((section, JUMP_FRAMES)));
    }

    /// The section a jump is still waiting to reach.
    #[cfg(test)]
    pub fn pending(&self) -> Option<SummarySection> {
        self.0.jump.get().map(|(section, _)| section)
    }

    /// Called as `section`'s panel is laid out at `bounds`.
    fn laid_out(&self, section: SummarySection, bounds: Bounds<Pixels>, window: &mut Window) {
        let Some((target, frames)) = self.0.jump.get() else {
            return;
        };
        if target != section {
            return;
        }
        let Some(handle) = self.0.scroll.borrow().clone() else {
            return;
        };
        let offset = handle.offset();
        let y = scroll_target(
            offset.y,
            bounds.top(),
            handle.bounds().top(),
            handle.max_offset().y,
        );
        handle.set_offset(point(offset.x, y));
        self.0.jump.set(
            frames
                .checked_sub(1)
                .filter(|f| *f > 0)
                .map(|f| (section, f)),
        );
        window.refresh();
    }
}

/// The scroll offset that brings a section whose top is at `section_top` to the top of the
/// scroll area (`area_top`), given the current `offset` (zero or negative) and the largest
/// scroll distance `max` (positive).
pub fn scroll_target(offset: Pixels, section_top: Pixels, area_top: Pixels, max: Pixels) -> Pixels {
    (offset - (section_top - area_top)).max(-max).min(px(0.))
}

/// A bordered panel like `style::panel` whose title bar folds the section when clicked:
/// `▾ title` when open, `▸ title` when folded. The caller adds the body only when the
/// section is open.
pub fn fold_panel(
    section: SummarySection,
    title: impl Into<SharedString>,
    folded: bool,
    marks: &SectionMarks,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let (background, foreground) = header_colors(cx);
    let mark = if folded { FOLDED_MARK } else { UNFOLDED_MARK };
    let hint = SharedString::from(fold_toggle(folded));
    let marks = marks.clone();
    v_flex()
        .relative()
        .border_1()
        .border_color(border_color(cx))
        .bg(cx.theme().background)
        .child(
            canvas(
                move |bounds, window, _| marks.laid_out(section, bounds, window),
                |_, (), _, _| {},
            )
            .absolute()
            .size_full(),
        )
        .child(
            h_flex()
                .id(row_id("fold", section.key()))
                .cursor_pointer()
                .gap_2()
                .px_2()
                .py_1()
                .bg(background)
                .text_color(foreground)
                .font_weight(FontWeight::BOLD)
                .when(!folded, |bar| {
                    bar.border_b_1().border_color(border_color(cx))
                })
                .tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
                .on_click(on_toggle)
                .child(mark)
                .child(title.into()),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jumping_moves_the_section_to_the_top_of_the_area() {
        assert_eq!(
            scroll_target(px(0.), px(500.), px(50.), px(2000.)),
            px(-450.)
        );
    }

    #[test]
    fn jumping_adds_to_the_current_scroll() {
        assert_eq!(
            scroll_target(px(-100.), px(300.), px(50.), px(2000.)),
            px(-350.)
        );
    }

    #[test]
    fn jumping_stops_at_the_end_of_the_page() {
        assert_eq!(
            scroll_target(px(0.), px(5000.), px(0.), px(800.)),
            px(-800.)
        );
    }

    #[test]
    fn jumping_up_never_scrolls_past_the_top() {
        assert_eq!(
            scroll_target(px(-100.), px(-300.), px(0.), px(800.)),
            px(0.)
        );
    }

    #[test]
    fn a_request_waits_until_its_section_is_drawn() {
        let marks = SectionMarks::default();
        assert_eq!(marks.pending(), None);
        marks.request(SummarySection::Year);
        assert_eq!(marks.pending(), Some(SummarySection::Year));
    }
}
