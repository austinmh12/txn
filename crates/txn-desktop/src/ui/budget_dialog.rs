//! Content of the Budget dialog (Categories page → Budget…).
//!
//! Mirrors [`txn_core::budgets::BudgetForm`]: an Amount box (blank = no
//! budget from that month), a From month picker and Save, then the
//! category's history ("$500.00 from Jan 2026") with a Remove button per
//! entry. The dialog only reports [`BudgetEvent`]s; the Categories page turns
//! them into commands and the reloaded data refreshes the history.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Styled as _, Subscription, Window, div, px,
};
use txn_core::Snapshot;
use txn_core::api::BudgetChange;
use txn_core::budgets::{BudgetForm, BudgetHistoryLine, BudgetTarget};
use txn_core::messages::{
    BUDGET_AMOUNT_HINT, BUDGET_AMOUNT_LABEL, BUDGET_FROM_LABEL, BUDGET_HISTORY_LABEL,
    BUDGET_REMOVE, NO_BUDGET_HISTORY,
};

use crate::dates::today;
use crate::ui::month_picker::{MonthChanged, MonthPicker};
use crate::ui::row_id;
use crate::ui::style::field;

/// What the dialog reports to the page that opened it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BudgetEvent {
    /// Save: set (or, for a blank amount, zero) the budget from a month.
    Submit(BudgetChange),
    /// Remove exactly one history entry.
    Remove(BudgetChange),
}

/// The dialog's content.
pub struct BudgetDialog {
    form: BudgetForm,
    /// The category's (or group's) entries, oldest first.
    history: Vec<BudgetHistoryLine>,
    amount: Entity<InputState>,
    picker: Entity<MonthPicker>,
    /// Why the last Save was refused.
    error: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<BudgetEvent> for BudgetDialog {}

impl BudgetDialog {
    /// A dialog for a category or group: From is this month, Amount that
    /// month's budget.
    pub fn new(
        target: BudgetTarget,
        data: &Snapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let form = match target {
            BudgetTarget::Category(id) => BudgetForm::new(id, &data.budgets, today()),
            BudgetTarget::Group(id) => BudgetForm::for_group(id, &data.group_budgets, today()),
        };
        let amount = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder(BUDGET_AMOUNT_HINT);
            input.set_value(form.amount.clone(), window, cx);
            input
        });
        let picker = cx.new(|cx| MonthPicker::new(window, cx));
        picker.update(cx, |picker, cx| picker.set_data(data, window, cx));
        let subscriptions = vec![
            cx.subscribe(&picker, |this, _, event: &MonthChanged, cx| {
                this.form.month = event.0;
                cx.notify();
            }),
            cx.subscribe_in(
                &amount,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.submit(window, cx),
                    InputEvent::Change => {
                        this.error = None;
                        cx.notify();
                    }
                    InputEvent::Focus | InputEvent::Blur => {}
                },
            ),
        ];
        let mut this = Self {
            form,
            history: Vec::new(),
            amount,
            picker,
            error: None,
            _subscriptions: subscriptions,
        };
        this.refresh_history(data);
        this
    }

    /// Refreshes the history after a sync (the typed amount and month stay).
    pub fn set_data(&mut self, data: &Snapshot, cx: &mut Context<Self>) {
        self.refresh_history(data);
        cx.notify();
    }

    fn refresh_history(&mut self, data: &Snapshot) {
        self.history = self.form.history(data.budget_book());
    }

    /// The history lines shown, oldest first.
    #[cfg(test)]
    pub fn history_lines(&self) -> Vec<String> {
        self.history.iter().map(|line| line.text.clone()).collect()
    }

    /// The error shown under Save, if any.
    #[cfg(test)]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The month picker (tests choose a month through it).
    #[cfg(test)]
    pub fn picker(&self) -> Entity<MonthPicker> {
        self.picker.clone()
    }

    /// Types `text` over the Amount box, as the user would.
    #[cfg(test)]
    pub fn set_amount(&self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.to_owned();
        self.amount
            .update(cx, |input, cx| input.replace_all(text, window, cx));
    }

    /// Validates the form and reports [`BudgetEvent::Submit`], or shows why
    /// not.
    pub fn submit(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.form.amount = self.amount.read(cx).value().to_string();
        match self.form.to_change() {
            Ok(change) => {
                self.error = None;
                cx.emit(BudgetEvent::Submit(change));
            }
            Err(error) => self.error = Some(error.to_string()),
        }
        cx.notify();
    }

    /// Reports [`BudgetEvent::Remove`] for history line `index`.
    pub fn remove(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(entry) = self.history.get(index) {
            cx.emit(BudgetEvent::Remove(entry.removal));
        }
    }

    fn render_history(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let body = if self.history.is_empty() {
            div()
                .id("no-budget-history")
                .text_sm()
                .text_color(muted)
                .child(NO_BUDGET_HISTORY)
                .into_any_element()
        } else {
            let rows = self.history.iter().enumerate().map(|(index, entry)| {
                let id = i64::try_from(index).unwrap_or_default();
                h_flex()
                    .id(row_id("budget-entry", id))
                    .gap_3()
                    .py_1()
                    .items_center()
                    .border_b_1()
                    .border_color(border)
                    .child(div().flex_1().min_w_0().text_sm().child(entry.text.clone()))
                    .child(
                        Button::new(row_id("remove-budget", id))
                            .label(BUDGET_REMOVE)
                            .xsmall()
                            .danger()
                            .on_click(cx.listener(move |this, _, _, cx| this.remove(index, cx))),
                    )
            });
            div()
                .max_h(px(220.))
                .child(v_flex().children(rows))
                .overflow_y_scrollbar()
                .into_any_element()
        };
        v_flex()
            .gap_1()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::BOLD)
                    .child(BUDGET_HISTORY_LABEL),
            )
            .child(body)
    }
}

impl Render for BudgetDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .gap_3()
            .p_2()
            .child(field(BUDGET_AMOUNT_LABEL, Input::new(&self.amount)))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(BUDGET_AMOUNT_HINT),
            )
            .child(field(BUDGET_FROM_LABEL, self.picker.clone()))
            .children(self.error.clone().map(|error| {
                div()
                    .id("budget-error")
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(error)
            }))
            .child(
                h_flex().justify_end().child(
                    Button::new("save-budget")
                        .label("Save")
                        .primary()
                        .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                ),
            )
            .child(self.render_history(cx))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::{TestAppContext, VisualTestContext};
    use txn_core::Money;

    use super::*;
    use crate::fixtures::{budget, category, date};

    fn data() -> Snapshot {
        let groceries = category(10, "Groceries");
        Snapshot {
            categories: vec![groceries.clone()],
            budgets: vec![
                budget(2, &groceries, date(2026, 6, 1), 60_000),
                budget(1, &groceries, date(2026, 1, 1), 50_000),
                budget(3, &category(11, "Fuel"), date(2026, 3, 1), 10_000),
            ],
            ..Snapshot::default()
        }
    }

    fn mount(
        cx: &mut TestAppContext,
    ) -> (
        Entity<BudgetDialog>,
        Rc<RefCell<Vec<BudgetEvent>>>,
        &mut VisualTestContext,
    ) {
        cx.update(gpui_kit::init);
        let data = data();
        let (dialog, cx) = cx.add_window_view(|window, cx| {
            BudgetDialog::new(
                BudgetTarget::Category(txn_core::CategoryId(10)),
                &data,
                window,
                cx,
            )
        });
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        cx.update(|_, cx| {
            cx.subscribe(&dialog, move |_, event: &BudgetEvent, _| {
                sink.borrow_mut().push(event.clone());
            })
            .detach();
        });
        (dialog, events, cx)
    }

    #[gpui_kit::test]
    fn history_lists_only_this_category_oldest_first(cx: &mut TestAppContext) {
        let (dialog, _, cx) = mount(cx);
        assert_eq!(
            dialog.read_with(cx, |d, _| d.history_lines()),
            ["$500.00 from Jan 2026", "$600.00 from Jun 2026"]
        );
    }

    #[gpui_kit::test]
    fn save_with_a_blank_amount_sets_no_budget_from_the_month(cx: &mut TestAppContext) {
        let (dialog, events, cx) = mount(cx);
        let this_month = txn_core::Month::containing(today());
        dialog.update_in(cx, |d, window, cx| {
            d.set_amount("", window, cx);
            d.submit(window, cx);
        });
        assert_eq!(
            events.borrow().as_slice(),
            [BudgetEvent::Submit(BudgetChange {
                from_month: this_month.first_day(),
                amount: Some(Money::ZERO),
            })]
        );
    }

    #[gpui_kit::test]
    fn save_sends_the_typed_amount_from_the_picked_month(cx: &mut TestAppContext) {
        let (dialog, events, cx) = mount(cx);
        let picker = dialog.read_with(cx, |d, _| d.picker());
        picker.update_in(cx, |picker, window, cx| {
            picker.choose(txn_core::Month::new(2027, 2).unwrap(), window, cx);
        });
        dialog.update_in(cx, |d, window, cx| {
            d.set_amount("700", window, cx);
            d.submit(window, cx);
        });
        assert_eq!(
            events.borrow().as_slice(),
            [BudgetEvent::Submit(BudgetChange {
                from_month: date(2027, 2, 1),
                amount: Some(Money::from_cents(70_000)),
            })]
        );
    }

    #[gpui_kit::test]
    fn a_bad_amount_shows_the_error_and_sends_nothing(cx: &mut TestAppContext) {
        let (dialog, events, cx) = mount(cx);
        dialog.update_in(cx, |d, window, cx| d.set_amount("lots", window, cx));
        cx.run_until_parked();
        dialog.update_in(cx, super::BudgetDialog::submit);
        assert_eq!(
            dialog.read_with(cx, |d, _| d.error().map(str::to_owned)),
            Some(txn_core::messages::BUDGET_BAD_AMOUNT.to_owned())
        );
        assert!(events.borrow().is_empty());
    }

    #[gpui_kit::test]
    fn a_negative_amount_is_refused(cx: &mut TestAppContext) {
        let (dialog, events, cx) = mount(cx);
        dialog.update_in(cx, |d, window, cx| d.set_amount("-5", window, cx));
        cx.run_until_parked();
        dialog.update_in(cx, super::BudgetDialog::submit);
        assert_eq!(
            dialog.read_with(cx, |d, _| d.error().map(str::to_owned)),
            Some(txn_core::messages::BUDGET_NEGATIVE.to_owned())
        );
        assert!(events.borrow().is_empty());
    }

    #[gpui_kit::test]
    fn remove_deletes_exactly_that_entry(cx: &mut TestAppContext) {
        let (dialog, events, cx) = mount(cx);
        dialog.update(cx, |d, cx| d.remove(0, cx));
        assert_eq!(
            events.borrow().as_slice(),
            [BudgetEvent::Remove(BudgetChange {
                from_month: date(2026, 1, 1),
                amount: None,
            })]
        );
    }

    #[gpui_kit::test]
    fn removing_an_unknown_entry_does_nothing(cx: &mut TestAppContext) {
        let (dialog, events, cx) = mount(cx);
        dialog.update(cx, |d, cx| d.remove(99, cx));
        assert!(events.borrow().is_empty());
    }

    #[gpui_kit::test]
    fn a_sync_refreshes_the_history(cx: &mut TestAppContext) {
        let (dialog, _, cx) = mount(cx);
        let empty = Snapshot::default();
        dialog.update(cx, |d, cx| d.set_data(&empty, cx));
        assert!(dialog.read_with(cx, |d, _| d.history_lines().is_empty()));
    }
}
