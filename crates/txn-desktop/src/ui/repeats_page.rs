//! Repeats page: the table of repeating transactions (Edit in a dialog,
//! Delete with confirmation), and above it the suggested repeats found in the
//! history (Make repeat / Dismiss).

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AppContext as _, Context, Div, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
    div, px,
};
use txn_core::empty;
use txn_core::messages::{
    DISMISS_SUGGESTION_BUTTON, MAKE_REPEAT_BUTTON, SUGGESTIONS_HINT, SUGGESTIONS_TITLE,
    confirm_delete_repeat, describe_suggestion,
};
use txn_core::{Repeat, RepeatColumn, RepeatId, RepeatSuggestion, RepeatView, Snapshot};

use crate::command::Command;
use crate::dates::today;
use crate::grid::Align;
use crate::ui::repeat_editor::{RepeatEditor, RepeatEvent};
use crate::ui::style::{
    empty_state, header_cell, money_cell, panel, sheet_row, sort_header, text_cell,
};
use crate::ui::{PageEvent, row_id};

/// The Repeats page view.
pub struct RepeatsPage {
    data: Rc<Snapshot>,
    repeat_view: RepeatView,
    /// Monthly payments that could become repeats, worked out on each
    /// `set_data`.
    suggestions: Vec<RepeatSuggestion>,
    /// The repeat whose edit dialog is open.
    editing_repeat: Option<RepeatId>,
    repeat_editor: Option<Entity<RepeatEditor>>,
    editor_subscription: Option<Subscription>,
}

impl EventEmitter<PageEvent> for RepeatsPage {}

impl RepeatsPage {
    /// Creates the page.
    pub fn new(_: &mut Window, _: &mut Context<Self>) -> Self {
        Self {
            data: Rc::default(),
            repeat_view: RepeatView::default(),
            suggestions: Vec::new(),
            editing_repeat: None,
            repeat_editor: None,
            editor_subscription: None,
        }
    }

    /// Shows freshly loaded data.
    pub fn set_data(&mut self, data: Rc<Snapshot>, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &self.repeat_editor {
            editor.update(cx, |editor, cx| {
                editor.set_items(&data.categories, &data.accounts, cx);
            });
        }
        self.suggestions = data.repeat_suggestions(today());
        self.data = data;
        cx.notify();
    }

    /// Closes the edit dialog after the repeat was saved or deleted.
    pub fn command_succeeded(
        &mut self,
        command: &Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let repeat = match command {
            Command::UpdateRepeat(id, _) => Some(*id),
            Command::DeleteRepeat(repeat) => Some(repeat.id),
            _ => None,
        };
        if repeat.is_some() && self.editing_repeat == repeat {
            self.close_repeat_editor(window, cx);
        }
    }

    /// Sorts the repeats by `column`, or reverses the order when it already is.
    pub fn toggle_repeat_sort(&mut self, column: RepeatColumn, cx: &mut Context<Self>) {
        self.repeat_view.toggle_sort(column);
        cx.notify();
    }

    /// Memos of the repeats in display order.
    #[cfg(test)]
    pub fn repeat_memos(&self) -> Vec<String> {
        self.repeat_view
            .apply(&self.data.repeats, today())
            .iter()
            .map(|r| r.memo.clone())
            .collect()
    }

    /// The suggestion lines, as listed.
    #[cfg(test)]
    pub fn suggestion_lines(&self) -> Vec<String> {
        self.suggestions.iter().map(describe_suggestion).collect()
    }

    /// The repeat whose edit dialog is open.
    #[cfg(test)]
    pub const fn editing_repeat(&self) -> Option<RepeatId> {
        self.editing_repeat
    }

    /// The open repeat editor.
    #[cfg(test)]
    pub fn repeat_editor(&self) -> Option<Entity<RepeatEditor>> {
        self.repeat_editor.clone()
    }

    /// Opens the dialog that edits a repeat.
    pub fn edit_repeat(&mut self, id: RepeatId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repeat) = self.data.repeat(id) else {
            return;
        };
        let editor = cx.new(|cx| RepeatEditor::new(repeat, window, cx));
        editor.update(cx, |editor, cx| {
            editor.set_items(&self.data.categories, &self.data.accounts, cx);
        });
        self.editor_subscription =
            Some(cx.subscribe(&editor, move |_, _, event: &RepeatEvent, cx| {
                cx.emit(match event {
                    RepeatEvent::Submit(draft) => {
                        PageEvent::Run(Command::UpdateRepeat(id, draft.clone()))
                    }
                    RepeatEvent::Invalid(message) => PageEvent::Error(message.clone()),
                });
            }));
        self.editing_repeat = Some(id);
        self.repeat_editor = Some(editor.clone());
        let page = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, _| {
            let page = page.clone();
            dialog
                .title("Edit Repeat")
                .w(px(420.))
                .child(editor.clone())
                .on_close(move |_, _, cx| {
                    let _ = page.update(cx, |page, _| page.forget_repeat_editor());
                })
        });
    }

    fn forget_repeat_editor(&mut self) {
        self.editing_repeat = None;
        self.repeat_editor = None;
        self.editor_subscription = None;
    }

    fn close_repeat_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_repeat_editor();
        window.close_dialog(cx);
    }

    /// Asks for confirmation before deleting a repeat and its upcoming
    /// transactions.
    pub fn request_delete_repeat(
        &mut self,
        id: RepeatId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repeat) = self.data.repeat(id) else {
            return;
        };
        let repeat = repeat.clone();
        let description = confirm_delete_repeat(&repeat, self.data.repeat_upcoming(id, today()));
        let page = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let page = page.clone();
            let repeat = repeat.clone();
            alert
                .title("Delete repeat")
                .description(description.clone())
                .show_cancel(true)
                .ok_text("Delete")
                .on_ok(move |_, _, cx| {
                    let repeat = repeat.clone();
                    page.update(cx, |_, cx| Self::confirm_delete_repeat(repeat, cx))
                        .is_ok()
                })
        });
    }

    /// Asks the app to delete the repeat (after the user confirmed).
    pub fn confirm_delete_repeat(repeat: Repeat, cx: &mut Context<Self>) {
        cx.emit(PageEvent::Run(Command::DeleteRepeat(repeat)));
    }

    /// Asks the app to make the suggestion at `index` a repeat.
    pub fn make_repeat(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(suggestion) = self.suggestions.get(index) {
            cx.emit(PageEvent::Run(Command::AcceptSuggestion(Box::new(
                suggestion.clone(),
            ))));
        }
    }

    /// Asks the app to stop suggesting the suggestion at `index`.
    pub fn dismiss_suggestion(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(suggestion) = self.suggestions.get(index) {
            cx.emit(PageEvent::Run(Command::DismissSuggestion(Box::new(
                suggestion.clone(),
            ))));
        }
    }

    /// The "Suggested repeats" panel, or `None` when there are none.
    fn render_suggestions(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.suggestions.is_empty() {
            return None;
        }
        let muted = cx.theme().muted_foreground;
        let rows: Vec<Div> = self
            .suggestions
            .iter()
            .enumerate()
            .map(|(index, suggestion)| {
                sheet_row(cx)
                    .gap_2()
                    .px_2()
                    .py_1()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(describe_suggestion(suggestion)),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .gap_1()
                            .child(
                                Button::new(row_id("make-repeat", index))
                                    .label(MAKE_REPEAT_BUTTON)
                                    .xsmall()
                                    .primary()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.make_repeat(index, cx);
                                    })),
                            )
                            .child(
                                Button::new(row_id("dismiss-suggestion", index))
                                    .label(DISMISS_SUGGESTION_BUTTON)
                                    .xsmall()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.dismiss_suggestion(index, cx);
                                    })),
                            ),
                    )
            })
            .collect();
        Some(
            panel(SUGGESTIONS_TITLE, cx)
                .flex_shrink_0()
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .text_sm()
                        .text_color(muted)
                        .child(SUGGESTIONS_HINT),
                )
                .children(rows),
        )
    }

    fn render_repeats(&self, cx: &mut Context<Self>) -> Div {
        let today = today();
        let widths = [
            None,
            Some(100.),
            Some(120.),
            Some(150.),
            Some(150.),
            Some(120.),
            Some(95.),
            Some(95.),
        ];
        let mut header = sheet_row(cx);
        for (column, width) in RepeatColumn::ALL.into_iter().zip(widths) {
            let arrow =
                (self.repeat_view.sort == column).then(|| self.repeat_view.direction.indicator());
            let align = if column == RepeatColumn::Amount {
                Align::Right
            } else {
                Align::Left
            };
            header = header.child(
                sort_header(
                    row_id("sort-repeats", column.label()),
                    column.label(),
                    arrow,
                    width,
                    align,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_repeat_sort(column, cx))),
            );
        }
        let header = header.child(header_cell("", Some(130.), Align::Left, cx));
        let rows: Vec<Div> = self
            .repeat_view
            .apply(&self.data.repeats, today)
            .into_iter()
            .map(|repeat| {
                let id = repeat.id;
                let mut row = sheet_row(cx);
                for (column, width) in RepeatColumn::ALL.into_iter().zip(widths) {
                    row = row.child(if column == RepeatColumn::Amount {
                        money_cell(repeat.amount, width, false, cx)
                    } else {
                        text_cell(column.cell(repeat, today), width, Align::Left)
                    });
                }
                row.child(
                    h_flex()
                        .w(px(130.))
                        .gap_1()
                        .px_1()
                        .child(
                            Button::new(row_id("edit-repeat", id))
                                .label("Edit")
                                .xsmall()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.edit_repeat(id, window, cx);
                                })),
                        )
                        .child(
                            Button::new(row_id("delete-repeat", id))
                                .label("Delete")
                                .xsmall()
                                .danger()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.request_delete_repeat(id, window, cx);
                                })),
                        ),
                )
            })
            .collect();
        let body = if rows.is_empty() {
            v_flex().child(empty_state(empty::repeats(), "empty-repeats", cx))
        } else {
            v_flex().children(rows)
        };
        panel("Repeats", cx).flex_1().min_h_0().child(header).child(
            div()
                .id("repeats-rows")
                .flex_1()
                .min_h_0()
                .child(body)
                .overflow_y_scrollbar(),
        )
    }
}

impl Render for RepeatsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .gap_3()
            .p_3()
            .children(self.render_suggestions(cx))
            .child(self.render_repeats(cx))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui_kit::{TestAppContext, VisualTestContext};
    use txn_core::Money;

    use super::*;
    use crate::fixtures::{account, category, rent_repeat, txn};
    use gpui_kit::WindowOptions;
    use txn_core::RepeatDraft;
    use txn_core::schedule::Interval;

    fn data_with_repeats() -> Rc<Snapshot> {
        let mut gym = rent_repeat();
        gym.id = RepeatId(4);
        gym.memo = "gym".into();
        gym.amount = Money::from_cents(3_000);
        Rc::new(Snapshot {
            categories: vec![category(1, "Other")],
            accounts: vec![
                account(1, "Empower Checking", true),
                account(4, "Landlord", false),
            ],
            repeats: vec![rent_repeat(), gym],
            ..Snapshot::default()
        })
    }
    /// The repeats plus a "Gym" payment on the 1st of this month and the two
    /// before, so it is suggested.
    fn data_with_a_suggestion() -> Rc<Snapshot> {
        use chrono::{Datelike as _, Months};
        let this_month = today().with_day(1).unwrap();
        let checking = account(1, "Empower Checking", true);
        let club = account(5, "Gym Club", false);
        let transactions = (0..3)
            .map(|back| {
                let mut paid = txn(
                    10 + i64::from(back),
                    this_month - Months::new(back),
                    4_500,
                    &checking,
                    &club,
                );
                paid.memo = "Gym Club".into();
                paid
            })
            .collect();
        let base = data_with_repeats();
        Rc::new(Snapshot {
            transactions,
            ..(*base).clone()
        })
    }

    fn mount_with_a_suggestion(
        cx: &mut TestAppContext,
    ) -> (
        Entity<RepeatsPage>,
        Rc<RefCell<Vec<PageEvent>>>,
        &mut VisualTestContext,
    ) {
        let (page, events, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.set_data(data_with_a_suggestion(), window, cx);
        });
        (page, events, cx)
    }

    fn the_suggestion() -> RepeatSuggestion {
        data_with_a_suggestion()
            .repeat_suggestions(today())
            .remove(0)
    }

    /// The page in a window with a Root (dialogs need one), with repeats.
    fn mount(
        cx: &mut TestAppContext,
    ) -> (
        Entity<RepeatsPage>,
        Rc<RefCell<Vec<PageEvent>>>,
        &mut VisualTestContext,
    ) {
        cx.update(gpui_kit::init);
        let (window, page) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| RepeatsPage::new(window, cx))
            })
            .unwrap()
        });
        let cx = VisualTestContext::from_window(window, cx).into_mut();
        page.update_in(cx, |page, window, cx| {
            page.set_data(data_with_repeats(), window, cx);
        });
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        cx.update(|_, cx| {
            cx.subscribe(&page, move |_, event: &PageEvent, _| {
                sink.borrow_mut().push(event.clone());
            })
            .detach();
        });
        (page, events, cx)
    }

    fn editor(page: &Entity<RepeatsPage>, cx: &mut VisualTestContext) -> Entity<RepeatEditor> {
        page.read_with(cx, |page, _| page.repeat_editor().unwrap())
    }

    #[gpui_kit::test]
    fn no_suggestions_without_a_monthly_payment(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        assert_eq!(
            page.read_with(cx, |page, _| page.suggestion_lines()),
            [] as [std::string::String; 0]
        );
    }

    #[gpui_kit::test]
    fn a_monthly_payment_is_suggested(cx: &mut TestAppContext) {
        let (page, _, cx) = mount_with_a_suggestion(cx);
        assert_eq!(
            page.read_with(cx, |page, _| page.suggestion_lines()),
            [describe_suggestion(&the_suggestion())]
        );
    }

    #[gpui_kit::test]
    fn make_repeat_emits_accept_suggestion(cx: &mut TestAppContext) {
        let (page, events, cx) = mount_with_a_suggestion(cx);
        page.update_in(cx, |page, _, cx| page.make_repeat(0, cx));
        cx.run_until_parked();
        assert_eq!(
            events.borrow().as_slice(),
            [PageEvent::Run(Command::AcceptSuggestion(Box::new(
                the_suggestion()
            )))]
        );
    }

    #[gpui_kit::test]
    fn dismiss_emits_dismiss_suggestion(cx: &mut TestAppContext) {
        let (page, events, cx) = mount_with_a_suggestion(cx);
        page.update_in(cx, |page, _, cx| page.dismiss_suggestion(0, cx));
        cx.run_until_parked();
        assert_eq!(
            events.borrow().as_slice(),
            [PageEvent::Run(Command::DismissSuggestion(Box::new(
                the_suggestion()
            )))]
        );
    }

    #[gpui_kit::test]
    fn a_dismissed_suggestion_is_not_listed(cx: &mut TestAppContext) {
        let (page, _, cx) = mount_with_a_suggestion(cx);
        let dismissed = Rc::new(Snapshot {
            dismissed_suggestions: vec![the_suggestion().key()],
            ..(*data_with_a_suggestion()).clone()
        });
        page.update_in(cx, |page, window, cx| page.set_data(dismissed, window, cx));
        assert_eq!(
            page.read_with(cx, |page, _| page.suggestion_lines()),
            [] as [std::string::String; 0]
        );
    }

    #[gpui_kit::test]
    fn the_suggestions_panel_renders(cx: &mut TestAppContext) {
        let (_, _, cx) = mount_with_a_suggestion(cx);
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    #[gpui_kit::test]
    fn repeats_start_sorted_by_memo(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        assert_eq!(
            page.read_with(cx, |page, _| page.repeat_memos()),
            ["gym", "Rent"]
        );
    }

    #[gpui_kit::test]
    fn clicking_amount_sorts_by_amount_then_reverses(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        page.update_in(cx, |page, _, cx| {
            page.toggle_repeat_sort(RepeatColumn::Amount, cx);
        });
        let ascending = page.read_with(cx, |page, _| page.repeat_memos());
        page.update_in(cx, |page, _, cx| {
            page.toggle_repeat_sort(RepeatColumn::Amount, cx);
        });
        let descending = page.read_with(cx, |page, _| page.repeat_memos());
        assert_eq!(
            (ascending, descending),
            (
                vec!["gym".to_owned(), "Rent".to_owned()],
                vec!["Rent".to_owned(), "gym".to_owned()]
            )
        );
    }

    #[gpui_kit::test]
    fn edit_opens_a_dialog_filled_from_the_repeat(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.edit_repeat(RepeatId(3), window, cx);
        });
        let form = editor(&page, cx).read_with(cx, |editor, _| editor.form().clone());
        assert_eq!(
            (
                cx.update(gpui_kit::component::WindowExt::has_active_dialog),
                form.memo,
                form.every,
                form.unit,
            ),
            (true, "Rent".to_owned(), "1".to_owned(), Interval::Month)
        );
    }

    #[gpui_kit::test]
    fn saving_the_editor_emits_update_repeat(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.edit_repeat(RepeatId(3), window, cx);
        });
        editor(&page, cx).update_in(cx, RepeatEditor::submit);
        cx.run_until_parked();
        assert!(matches!(
            events.borrow().as_slice(),
            [PageEvent::Run(Command::UpdateRepeat(RepeatId(3), RepeatDraft { rule, .. }))]
                if rule.interval == Interval::Month && rule.until.is_none()
        ));
    }

    #[gpui_kit::test]
    fn an_unreadable_period_is_reported(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.edit_repeat(RepeatId(3), window, cx);
        });
        let editor = editor(&page, cx);
        editor.update_in(cx, |editor, window, cx| editor.set_every("x", window, cx));
        cx.run_until_parked();
        editor.update_in(cx, RepeatEditor::submit);
        cx.run_until_parked();
        assert!(matches!(events.borrow().as_slice(), [PageEvent::Error(_)]));
    }

    #[gpui_kit::test]
    fn a_saved_update_closes_the_dialog(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.edit_repeat(RepeatId(3), window, cx);
        });
        let draft = editor(&page, cx).read_with(cx, |editor, _| editor.form().to_draft().unwrap());
        page.update_in(cx, |page, window, cx| {
            page.command_succeeded(&Command::UpdateRepeat(RepeatId(3), draft), window, cx);
        });
        assert_eq!(
            (
                cx.update(gpui_kit::component::WindowExt::has_active_dialog),
                page.read_with(cx, |page, _| page.editing_repeat()),
            ),
            (false, None)
        );
    }

    #[gpui_kit::test]
    fn delete_asks_for_confirmation_first(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.request_delete_repeat(RepeatId(3), window, cx);
        });
        cx.run_until_parked();
        assert_eq!(
            (
                cx.update(gpui_kit::component::WindowExt::has_active_dialog),
                events.borrow().len()
            ),
            (true, 0)
        );
    }

    #[gpui_kit::test]
    fn confirm_delete_emits_delete_with_the_repeat(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx);
        page.update_in(cx, |_, _, cx| {
            RepeatsPage::confirm_delete_repeat(rent_repeat(), cx);
        });
        cx.run_until_parked();
        assert_eq!(
            events.borrow().as_slice(),
            [PageEvent::Run(Command::DeleteRepeat(rent_repeat()))]
        );
    }
}
