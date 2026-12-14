//! The Reconcile dialog's content, opened from the Accounts page.
//!
//! Step 1 mirrors [`ReconcileForm`] (account, statement date, statement
//! balance). Continue turns it into a [`Reconcile`], step 2: the account's
//! uncleared transactions with a tick each, a live difference and Finish,
//! enabled only when the difference is zero. All the rules live in
//! `txn_core::reconcile`; this view only draws them and reports
//! [`ReconcileEvent`]s.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AppContext as _, Context, Div, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Subscription, Window, div, px,
};
use txn_core::reconcile::{Reconcile, ReconcileForm, ReconcileRow};
use txn_core::{Account, Snapshot, TransactionId, format_date, messages};

use crate::command::Command;
use crate::dates::today;
use crate::ui::name_input::AccountInput;
use crate::ui::row_id;
use crate::ui::style::field;

/// What the dialog asks of the Accounts page that owns it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReconcileEvent {
    /// Finish was pressed with a zero difference; run the command.
    Finish(Command),
    /// Cancel was pressed; close the dialog without saving.
    Cancel,
}

/// The two-step Reconcile dialog.
pub struct ReconcileDialog {
    data: Rc<Snapshot>,
    form: ReconcileForm,
    account: AccountInput,
    date: Entity<InputState>,
    balance: Entity<InputState>,
    /// Step 2, once Continue succeeded.
    step: Option<Reconcile>,
    /// Why Continue was refused.
    error: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ReconcileEvent> for ReconcileDialog {}

impl ReconcileDialog {
    /// A blank step 1 dated today.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let account = AccountInput::new("Account", window, cx);
        let date = cx.new(|cx| InputState::new(window, cx));
        let balance = cx.new(|cx| InputState::new(window, cx).placeholder("0.00"));
        let subscriptions = vec![
            cx.subscribe_in(&account.input, window, |this, input, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.form.account = input.read(cx).value().to_string();
                    cx.notify();
                }
            }),
            cx.subscribe_in(&date, window, |this, input, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.form.statement_date = input.read(cx).value().to_string();
                    cx.notify();
                }
            }),
            cx.subscribe_in(
                &balance,
                window,
                |this, input, event: &InputEvent, _, cx| match event {
                    InputEvent::Change => {
                        this.form.statement_balance = input.read(cx).value().to_string();
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.continue_to_list(cx),
                    _ => {}
                },
            ),
        ];
        Self {
            data: Rc::default(),
            form: ReconcileForm::new(today()),
            account,
            date,
            balance,
            step: None,
            error: None,
            _subscriptions: subscriptions,
        }
    }

    /// Shows freshly loaded data. Step 2 keeps its ticks for rows still listed.
    pub fn set_data(&mut self, data: Rc<Snapshot>, cx: &mut Context<Self>) {
        let tracked: Vec<Account> = data
            .accounts
            .iter()
            .filter(|a| a.tracked)
            .cloned()
            .collect();
        self.account.set_items(&tracked, cx);
        if let Some(step) = &mut self.step {
            step.refresh(&data);
        }
        self.data = data;
        cx.notify();
    }

    /// Starts over at step 1 with a blank form dated today.
    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form = ReconcileForm::new(today());
        self.step = None;
        self.error = None;
        self.account.set_text("", window, cx);
        let date = self.form.statement_date.clone();
        self.date
            .update(cx, |input, cx| input.set_value(date, window, cx));
        self.balance
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    /// Step 2, once Continue succeeded.
    #[cfg(test)]
    pub fn reconcile(&self) -> Option<&Reconcile> {
        self.step.as_ref()
    }

    /// Why Continue was refused, if it was.
    #[cfg(test)]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Step 1 to step 2, or the reason it can't.
    pub fn continue_to_list(&mut self, cx: &mut Context<Self>) {
        match self.form.start(&self.data) {
            Ok(step) => {
                self.step = Some(step);
                self.error = None;
            }
            Err(error) => self.error = Some(error.to_string()),
        }
        cx.notify();
    }

    /// Step 2 back to step 1, keeping what was typed.
    pub fn back(&mut self, cx: &mut Context<Self>) {
        self.step = None;
        cx.notify();
    }

    /// Ticks or unticks one transaction.
    pub fn toggle(&mut self, id: TransactionId, cx: &mut Context<Self>) {
        if let Some(step) = &mut self.step {
            step.toggle(id);
            cx.notify();
        }
    }

    /// Ticks every listed transaction.
    pub fn tick_all(&mut self, cx: &mut Context<Self>) {
        if let Some(step) = &mut self.step {
            step.tick_all();
            cx.notify();
        }
    }

    /// Unticks every transaction.
    pub fn untick_all(&mut self, cx: &mut Context<Self>) {
        if let Some(step) = &mut self.step {
            step.untick_all();
            cx.notify();
        }
    }

    /// Asks to save the reconciliation, when the difference is zero.
    pub fn finish(&mut self, cx: &mut Context<Self>) {
        let Some(step) = self.step.as_ref().filter(|step| step.can_finish()) else {
            return;
        };
        cx.emit(ReconcileEvent::Finish(Command::Reconcile {
            account: step.account().clone(),
            request: step.to_request(),
        }));
    }

    fn render_form(&self, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let last = self.form.last_reconciled(&self.data);
        v_flex()
            .gap_2()
            .child(field(
                messages::RECONCILE_ACCOUNT_LABEL,
                self.account.element(),
            ))
            .children(last.map(|line| div().text_xs().text_color(muted).child(line)))
            .child(field(
                messages::STATEMENT_DATE_LABEL,
                Input::new(&self.date),
            ))
            .child(field(
                messages::STATEMENT_BALANCE_LABEL,
                Input::new(&self.balance),
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(messages::RECONCILE_SIGN_HINT),
            )
            .children(
                self.error
                    .clone()
                    .map(|error| div().text_sm().text_color(cx.theme().danger).child(error)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("reconcile-continue")
                            .primary()
                            .label("Continue")
                            .on_click(cx.listener(|this, _, _, cx| this.continue_to_list(cx))),
                    )
                    .child(Self::cancel_button(cx)),
            )
    }

    fn cancel_button(cx: &mut Context<Self>) -> Button {
        Button::new("reconcile-cancel")
            .label("Cancel")
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ReconcileEvent::Cancel)))
    }

    fn render_row(row: &ReconcileRow, ticked: bool, cx: &mut Context<Self>) -> Div {
        let id = row.id;
        h_flex()
            .gap_2()
            .items_center()
            .child(
                Checkbox::new(row_id("reconcile-row", id.0))
                    .checked(ticked)
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(id, cx))),
            )
            .child(div().w(px(80.)).text_sm().child(format_date(row.date)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .child(row.memo.clone()),
            )
            .child(
                div()
                    .w(px(120.))
                    .truncate()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(row.other_account.clone()),
            )
            .child(
                div()
                    .w(px(90.))
                    .text_sm()
                    .text_right()
                    .child(row.amount.to_string()),
            )
    }

    fn render_list(step: &Reconcile, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let body = if let Some(note) = step.empty_note() {
            v_flex().child(div().p_2().text_sm().text_color(muted).child(note))
        } else {
            v_flex().gap_1().children(
                step.rows()
                    .iter()
                    .map(|row| Self::render_row(row, step.is_ticked(row.id), cx)),
            )
        };
        let hint = step.finish_hint();
        v_flex()
            .gap_2()
            .child(div().text_sm().child(format!(
                "{} to {}",
                step.account().name,
                format_date(step.statement_date())
            )))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("reconcile-tick-all")
                            .label(messages::TICK_ALL)
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| this.tick_all(cx))),
                    )
                    .child(
                        Button::new("reconcile-untick-all")
                            .label(messages::UNTICK_ALL)
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| this.untick_all(cx))),
                    ),
            )
            .child(
                div()
                    .id("reconcile-rows")
                    .max_h(px(320.))
                    .child(body)
                    .overflow_y_scrollbar(),
            )
            .child(
                div()
                    .text_sm()
                    .font_weight(gpui_kit::FontWeight::BOLD)
                    .child(step.footer()),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Button::new("reconcile-finish")
                            .primary()
                            .label(messages::RECONCILE_FINISH)
                            .disabled(!step.can_finish())
                            .on_click(cx.listener(|this, _, _, cx| this.finish(cx))),
                    )
                    .child(
                        Button::new("reconcile-back")
                            .label("Back")
                            .on_click(cx.listener(|this, _, _, cx| this.back(cx))),
                    )
                    .child(Self::cancel_button(cx))
                    .children(hint.map(|hint| div().text_xs().text_color(muted).child(hint))),
            )
    }
}

impl Render for ReconcileDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.step.clone() {
            Some(step) => Self::render_list(&step, cx),
            None => self.render_form(cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui_kit::{TestAppContext, VisualTestContext};
    use txn_core::Money;
    use txn_core::api::ReconcileRequest;
    use txn_core::{AccountId, Reconciliation, ReconciliationId};

    use super::*;
    use crate::fixtures::{account, date, txn};

    /// Checking: 100.00 in (id 1) and 30.00 out (id 2), both uncleared.
    fn data() -> Rc<Snapshot> {
        let checking = account(1, "Checking", true);
        let work = account(2, "Work", false);
        Rc::new(Snapshot {
            transactions: vec![
                txn(1, date(2026, 11, 2), 10_000, &work, &checking),
                txn(2, date(2026, 11, 5), 3_000, &checking, &work),
            ],
            accounts: vec![checking, work],
            ..Snapshot::default()
        })
    }

    fn mount(
        cx: &mut TestAppContext,
    ) -> (
        Entity<ReconcileDialog>,
        Rc<RefCell<Vec<ReconcileEvent>>>,
        &mut VisualTestContext,
    ) {
        cx.update(gpui_kit::init);
        let (dialog, cx) = cx.add_window_view(ReconcileDialog::new);
        dialog.update(cx, |dialog, cx| dialog.set_data(data(), cx));
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        cx.update(|_, cx| {
            cx.subscribe(&dialog, move |_, event: &ReconcileEvent, _| {
                sink.borrow_mut().push(event.clone());
            })
            .detach();
        });
        (dialog, events, cx)
    }

    /// Fills step 1 and continues.
    fn start(
        dialog: &Entity<ReconcileDialog>,
        cx: &mut VisualTestContext,
        account: &str,
        statement_date: &str,
        balance: &str,
    ) {
        let (account, statement_date, balance) = (
            account.to_owned(),
            statement_date.to_owned(),
            balance.to_owned(),
        );
        dialog.update_in(cx, |dialog, _, cx| {
            dialog.form.account = account;
            dialog.form.statement_date = statement_date;
            dialog.form.statement_balance = balance;
            dialog.continue_to_list(cx);
        });
    }

    fn ticked(dialog: &Entity<ReconcileDialog>, cx: &mut VisualTestContext) -> usize {
        dialog.read_with(cx, |dialog, _| {
            dialog.reconcile().map_or(0, Reconcile::ticked_count)
        })
    }

    #[gpui_kit::test]
    fn opens_on_step_one_dated_today(cx: &mut TestAppContext) {
        let (dialog, _, cx) = mount(cx);
        dialog.update_in(cx, ReconcileDialog::open);
        let (has_step, statement_date) = dialog.read_with(cx, |d, _| {
            (d.reconcile().is_some(), d.form.statement_date.clone())
        });
        assert_eq!(
            (has_step, statement_date),
            (false, ReconcileForm::new(today()).statement_date)
        );
    }

    #[gpui_kit::test]
    fn continue_with_an_unknown_account_shows_the_error(cx: &mut TestAppContext) {
        let (dialog, _, cx) = mount(cx);
        start(&dialog, cx, "Nope", "11/30/2026", "70");
        let error = dialog.read_with(cx, |d, _| d.error().map(str::to_owned));
        assert_eq!(error.as_deref(), Some("No account called \"Nope\""));
    }

    #[gpui_kit::test]
    fn continue_with_a_bad_balance_stays_on_step_one(cx: &mut TestAppContext) {
        let (dialog, _, cx) = mount(cx);
        start(&dialog, cx, "checking", "11/30/2026", "lots");
        let has_step = dialog.read_with(cx, |d, _| d.reconcile().is_some());
        assert!(!has_step);
    }

    #[gpui_kit::test]
    fn continue_lists_the_uncleared_transactions(cx: &mut TestAppContext) {
        let (dialog, _, cx) = mount(cx);
        start(&dialog, cx, "checking", "11/30/2026", "70");
        let ids = dialog.read_with(cx, |d, _| {
            d.reconcile()
                .map(|r| r.rows().iter().map(|row| row.id.0).collect::<Vec<_>>())
        });
        assert_eq!(ids, Some(vec![1, 2]));
    }

    #[gpui_kit::test]
    fn back_returns_to_step_one(cx: &mut TestAppContext) {
        let (dialog, _, cx) = mount(cx);
        start(&dialog, cx, "checking", "11/30/2026", "70");
        dialog.update(cx, ReconcileDialog::back);
        assert!(dialog.read_with(cx, |d, _| d.reconcile().is_none()));
    }

    #[gpui_kit::test]
    fn toggle_and_tick_all_change_the_ticks(cx: &mut TestAppContext) {
        let (dialog, _, cx) = mount(cx);
        start(&dialog, cx, "checking", "11/30/2026", "70");
        dialog.update(cx, |d, cx| d.toggle(TransactionId(1), cx));
        let one = ticked(&dialog, cx);
        dialog.update(cx, ReconcileDialog::tick_all);
        let all = ticked(&dialog, cx);
        dialog.update(cx, ReconcileDialog::untick_all);
        assert_eq!((one, all, ticked(&dialog, cx)), (1, 2, 0));
    }

    #[gpui_kit::test]
    fn finish_is_refused_while_the_difference_is_not_zero(cx: &mut TestAppContext) {
        let (dialog, events, cx) = mount(cx);
        start(&dialog, cx, "checking", "11/30/2026", "70");
        dialog.update(cx, |d, cx| {
            d.toggle(TransactionId(1), cx);
            d.finish(cx);
        });
        cx.run_until_parked();
        assert!(events.borrow().is_empty());
    }

    #[gpui_kit::test]
    fn finish_at_zero_difference_emits_the_reconcile_command(cx: &mut TestAppContext) {
        let (dialog, events, cx) = mount(cx);
        start(&dialog, cx, "checking", "11/30/2026", "70");
        dialog.update(cx, |d, cx| {
            d.tick_all(cx);
            d.finish(cx);
        });
        cx.run_until_parked();
        assert_eq!(
            events.borrow().as_slice(),
            [ReconcileEvent::Finish(Command::Reconcile {
                account: account(1, "Checking", true),
                request: ReconcileRequest {
                    statement_date: date(2026, 11, 30),
                    balance: Money::from_cents(7_000),
                    transactions: vec![TransactionId(1), TransactionId(2)],
                },
            })]
        );
    }

    #[gpui_kit::test]
    fn cancel_button_event_is_emitted(cx: &mut TestAppContext) {
        let (dialog, events, cx) = mount(cx);
        dialog.update(cx, |_, cx| cx.emit(ReconcileEvent::Cancel));
        cx.run_until_parked();
        assert_eq!(events.borrow().as_slice(), [ReconcileEvent::Cancel]);
    }

    #[gpui_kit::test]
    fn sync_keeps_ticks_and_lists_new_rows(cx: &mut TestAppContext) {
        let (dialog, _, cx) = mount(cx);
        start(&dialog, cx, "checking", "11/30/2026", "70");
        dialog.update(cx, |d, cx| d.toggle(TransactionId(1), cx));
        let mut fresh = (*data()).clone();
        let (checking, work) = (account(1, "Checking", true), account(2, "Work", false));
        fresh
            .transactions
            .push(txn(3, date(2026, 11, 9), 500, &work, &checking));
        dialog.update(cx, |d, cx| d.set_data(Rc::new(fresh), cx));
        let (rows, ticks) = dialog.read_with(cx, |d, _| {
            let r = d.reconcile().unwrap();
            (r.rows().len(), r.ticked_count())
        });
        assert_eq!((rows, ticks), (3, 1));
    }

    #[gpui_kit::test]
    fn step_one_knows_the_last_reconciliation(cx: &mut TestAppContext) {
        let (dialog, _, cx) = mount(cx);
        let mut snapshot = (*data()).clone();
        snapshot.reconciliations.push(Reconciliation {
            id: ReconciliationId(1),
            account: AccountId(1),
            statement_date: date(2026, 10, 31),
            balance: Money::from_cents(123_456),
        });
        dialog.update(cx, |d, cx| d.set_data(Rc::new(snapshot), cx));
        let line = dialog.update_in(cx, |d, _, _| {
            d.form.account = "Checking".into();
            d.form.last_reconciled(&d.data)
        });
        assert_eq!(
            line.as_deref(),
            Some("Last reconciled 10/31/2026 at $1,234.56")
        );
    }
}
