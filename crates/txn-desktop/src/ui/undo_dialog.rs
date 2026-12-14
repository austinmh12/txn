//! Content of the Undo dialog on the Settings page (Your data → Undo…).
//!
//! Lists the restore points newest first (label, time, "N changes since")
//! with an Undo button each, or [`NO_UNDO`] when there are none. Choosing
//! one swaps the list for the confirmation text with Undo / Cancel. The
//! dialog only reports [`UndoEvent`]s; the Settings page and the app talk to
//! the server and answer with [`UndoDialog::rejected`] or by closing it.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, EventEmitter, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Window, div, px,
};
use txn_core::messages::{NO_UNDO, UNDO};
use txn_core::undo::{UndoId, UndoPoint};

use crate::ui::row_id;
use crate::undo_flow::{confirmation, now, rows};

/// What the dialog reports to the page that opened it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UndoEvent {
    /// The user confirmed undoing this restore point.
    Confirm(UndoPoint),
}

/// The dialog's content.
pub struct UndoDialog {
    points: Vec<UndoPoint>,
    /// The point whose confirmation is showing.
    confirming: Option<UndoId>,
    /// A confirmed undo is with the server.
    busy: bool,
    /// Why the last attempt failed.
    error: Option<String>,
}

impl EventEmitter<UndoEvent> for UndoDialog {}

impl UndoDialog {
    /// Creates the dialog listing `points` (newest first).
    pub fn new(points: Vec<UndoPoint>) -> Self {
        Self {
            points,
            confirming: None,
            busy: false,
            error: None,
        }
    }

    /// The point being confirmed, if any.
    #[cfg(test)]
    pub fn confirming(&self) -> Option<UndoId> {
        self.confirming
    }

    /// The error shown, if any.
    #[cfg(test)]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Shows the confirmation for `id` (ignored if the list has no such point).
    pub fn choose(&mut self, id: UndoId, cx: &mut Context<Self>) {
        if self.busy || !self.points.iter().any(|point| point.id == id) {
            return;
        }
        self.confirming = Some(id);
        self.error = None;
        cx.notify();
    }

    /// Back from the confirmation to the list.
    pub fn back(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.confirming = None;
        self.error = None;
        cx.notify();
    }

    /// Reports the confirmed point, unless nothing is being confirmed or an
    /// attempt is already on its way.
    pub fn confirm(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(point) = self
            .confirming
            .and_then(|id| self.points.iter().find(|point| point.id == id))
            .cloned()
        else {
            return;
        };
        self.busy = true;
        self.error = None;
        cx.emit(UndoEvent::Confirm(point));
        cx.notify();
    }

    /// The attempt failed: show why and allow another try.
    pub fn rejected(&mut self, message: String, cx: &mut Context<Self>) {
        self.busy = false;
        self.error = Some(message);
        cx.notify();
    }

    fn render_list(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.points.is_empty() {
            return div()
                .id("no-undo")
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(NO_UNDO)
                .into_any_element();
        }
        let list = rows(&self.points, now()).into_iter().map(|row| {
            let id = row.id;
            h_flex()
                .id(row_id("undo-row", id))
                .gap_3()
                .py_1()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::BOLD)
                                .child(row.label),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(match row.changes_since {
                                    Some(since) => format!("{} · {since}", row.time),
                                    None => row.time,
                                }),
                        ),
                )
                .child(
                    Button::new(row_id("undo", id))
                        .label(UNDO)
                        .small()
                        .on_click(cx.listener(move |this, _, _, cx| this.choose(id, cx))),
                )
        });
        div()
            .max_h(px(360.))
            .child(v_flex().children(list))
            .overflow_y_scrollbar()
            .into_any_element()
    }

    fn render_confirmation(&self, id: UndoId, cx: &mut Context<Self>) -> gpui_kit::Div {
        let text = confirmation(&self.points, id, now()).unwrap_or_default();
        v_flex()
            .gap_3()
            .child(div().text_sm().child(text))
            .children(self.error.clone().map(|error| {
                div()
                    .id("undo-error")
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(error)
            }))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("undo-back")
                            .label("Cancel")
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.back(cx))),
                    )
                    .child(
                        Button::new("undo-confirm")
                            .label(UNDO)
                            .danger()
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
                    ),
            )
    }
}

impl Render for UndoDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.confirming {
            Some(id) => self.render_confirmation(id, cx),
            None => {
                v_flex().gap_3().child(self.render_list(cx)).child(
                    h_flex().justify_end().child(
                        Button::new("undo-close")
                            .label("Close")
                            .on_click(|_, window, cx| {
                                use gpui_kit::component::WindowExt as _;
                                window.close_dialog(cx);
                            }),
                    ),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use chrono::{TimeZone, Utc};
    use gpui_kit::{Entity, TestAppContext, VisualTestContext};
    use txn_core::undo::UndoKind;

    use super::*;

    fn point(id: i64, changes_since: u64) -> UndoPoint {
        UndoPoint {
            id: UndoId(id),
            kind: UndoKind::MergeAccounts,
            label: format!("Change {id}"),
            created_at: Utc.with_ymd_and_hms(2026, 12, 12, 14, 5, 0).unwrap(),
            changes_since,
        }
    }

    fn mount(
        cx: &mut TestAppContext,
        points: Vec<UndoPoint>,
    ) -> (
        Entity<UndoDialog>,
        Rc<RefCell<Vec<UndoEvent>>>,
        &mut VisualTestContext,
    ) {
        cx.update(gpui_kit::init);
        let (dialog, cx) = cx.add_window_view(|_, _| UndoDialog::new(points));
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        cx.update(|_, cx| {
            cx.subscribe(&dialog, move |_, event: &UndoEvent, _| {
                sink.borrow_mut().push(event.clone());
            })
            .detach();
        });
        (dialog, events, cx)
    }

    #[gpui_kit::test]
    fn choosing_a_point_shows_its_confirmation(cx: &mut TestAppContext) {
        let (dialog, _, cx) = mount(cx, vec![point(2, 0), point(1, 1)]);
        dialog.update(cx, |dialog, cx| dialog.choose(UndoId(1), cx));
        assert_eq!(
            dialog.read_with(cx, |dialog, _| dialog.confirming()),
            Some(UndoId(1))
        );
    }

    #[gpui_kit::test]
    fn choosing_an_unknown_point_does_nothing(cx: &mut TestAppContext) {
        let (dialog, _, cx) = mount(cx, vec![point(1, 0)]);
        dialog.update(cx, |dialog, cx| dialog.choose(UndoId(9), cx));
        assert_eq!(dialog.read_with(cx, |dialog, _| dialog.confirming()), None);
    }

    #[gpui_kit::test]
    fn cancel_goes_back_to_the_list(cx: &mut TestAppContext) {
        let (dialog, _, cx) = mount(cx, vec![point(1, 0)]);
        dialog.update(cx, |dialog, cx| {
            dialog.choose(UndoId(1), cx);
            dialog.back(cx);
        });
        assert_eq!(dialog.read_with(cx, |dialog, _| dialog.confirming()), None);
    }

    #[gpui_kit::test]
    fn confirming_reports_the_chosen_point(cx: &mut TestAppContext) {
        let (dialog, events, cx) = mount(cx, vec![point(2, 0), point(1, 1)]);
        dialog.update(cx, |dialog, cx| {
            dialog.choose(UndoId(1), cx);
            dialog.confirm(cx);
        });
        assert_eq!(
            events.borrow().as_slice(),
            [UndoEvent::Confirm(point(1, 1))]
        );
    }

    #[gpui_kit::test]
    fn confirming_without_a_choice_does_nothing(cx: &mut TestAppContext) {
        let (dialog, events, cx) = mount(cx, vec![point(1, 0)]);
        dialog.update(cx, UndoDialog::confirm);
        assert!(events.borrow().is_empty());
    }

    #[gpui_kit::test]
    fn a_second_confirm_waits_for_the_answer(cx: &mut TestAppContext) {
        let (dialog, events, cx) = mount(cx, vec![point(1, 0)]);
        dialog.update(cx, |dialog, cx| {
            dialog.choose(UndoId(1), cx);
            dialog.confirm(cx);
            dialog.confirm(cx);
        });
        assert_eq!(events.borrow().len(), 1);
    }

    #[gpui_kit::test]
    fn a_rejected_undo_shows_the_message_and_allows_another_try(cx: &mut TestAppContext) {
        let (dialog, events, cx) = mount(cx, vec![point(1, 0)]);
        dialog.update(cx, |dialog, cx| {
            dialog.choose(UndoId(1), cx);
            dialog.confirm(cx);
            dialog.rejected("Not found".into(), cx);
        });
        let error = dialog.read_with(cx, |dialog, _| dialog.error().map(str::to_owned));
        dialog.update(cx, UndoDialog::confirm);
        assert_eq!(
            (error.as_deref(), events.borrow().len()),
            (Some("Not found"), 2)
        );
    }
}
