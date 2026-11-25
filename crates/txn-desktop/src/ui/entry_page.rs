//! Entry page: the "New Transaction" form, today's Balances, and the
//! transactions dated on the form's day and after today.

use std::rc::Rc;

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Styled as _, Subscription, Window, div, px,
};

use txn_core::{Money, Snapshot, Transaction, format_date, total};

use crate::command::Command;
use crate::dates::today;
use crate::grid::Align;
use crate::ui::PageEvent;
use crate::ui::style::{
    empty_note, header_cell, money_cell, panel, panel_with_total, sheet_row, text_cell,
};
use crate::ui::transaction_form::{FormEvent, TransactionForm};

/// The Entry page view.
pub struct EntryPage {
    data: Rc<Snapshot>,
    form: Entity<TransactionForm>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PageEvent> for EntryPage {}

impl EntryPage {
    /// Creates the page with an empty form dated today.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let form = cx.new(|cx| TransactionForm::new(today(), window, cx));
        let subscriptions = vec![
            cx.subscribe(&form, |_, _, event: &FormEvent, cx| {
                cx.emit(match event {
                    FormEvent::Submit(draft) => {
                        PageEvent::Run(Command::CreateTransaction(draft.clone()))
                    }
                    FormEvent::Invalid(message) => PageEvent::Error(message.clone()),
                });
            }),
            // The right-hand lists follow the form's date.
            cx.observe(&form, |_, _, cx| cx.notify()),
        ];
        Self {
            data: Rc::default(),
            form,
            _subscriptions: subscriptions,
        }
    }

    /// Shows freshly loaded data.
    pub fn set_data(&mut self, data: Rc<Snapshot>, window: &mut Window, cx: &mut Context<Self>) {
        self.form
            .update(cx, |form, cx| form.set_data(&data, window, cx));
        self.data = data;
        cx.notify();
    }

    /// Clears the form after its transaction was saved.
    pub fn command_succeeded(
        &mut self,
        command: &Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(command, Command::CreateTransaction(_)) {
            self.form.update(cx, |form, cx| form.clear(window, cx));
        }
    }

    fn render_balances(&self, cx: &App) -> Div {
        let sheet = self.data.balances_on(today());
        let row = sheet.rows.first();
        let mut body = v_flex().child(
            sheet_row(cx)
                .child(header_cell("Account", None, Align::Left))
                .child(header_cell("Balance", Some(120.), Align::Right)),
        );
        if sheet.accounts.is_empty() {
            body = body.child(empty_note("No tracked accounts", cx));
        }
        let balances = row.map(|r| r.balances.as_slice()).unwrap_or_default();
        for (account, balance) in sheet.accounts.iter().zip(balances) {
            body = body.child(
                sheet_row(cx)
                    .child(text_cell(account.name.clone(), None, Align::Left))
                    .child(money_cell(*balance, Some(120.), true)),
            );
        }
        body = body.child(
            sheet_row(cx)
                .font_weight(FontWeight::BOLD)
                .child(text_cell("Total", None, Align::Left))
                .child(money_cell(
                    row.map_or(Money::ZERO, |r| r.total),
                    Some(120.),
                    true,
                )),
        );
        panel(format!("Balances ({})", format_date(today())), cx)
            .w(px(300.))
            .child(body)
    }
}

/// The Date | Description | Amount | Category | From | To list used by the
/// Today's and Upcoming panels.
fn transaction_list(id: &'static str, rows: &[&Transaction], cx: &App) -> Div {
    let header = sheet_row(cx)
        .child(header_cell("Date", Some(95.), Align::Left))
        .child(header_cell("Description", None, Align::Left))
        .child(header_cell("Amount", Some(95.), Align::Right))
        .child(header_cell("Category", Some(115.), Align::Left))
        .child(header_cell("From", Some(140.), Align::Left))
        .child(header_cell("To", Some(140.), Align::Left));
    let body_rows = rows.iter().map(|txn| {
        sheet_row(cx)
            .child(text_cell(format_date(txn.date), Some(95.), Align::Left))
            .child(text_cell(txn.memo.clone(), None, Align::Left))
            .child(money_cell(txn.amount, Some(95.), false))
            .child(text_cell(
                txn.category.name.clone(),
                Some(115.),
                Align::Left,
            ))
            .child(text_cell(txn.from.name.clone(), Some(140.), Align::Left))
            .child(text_cell(txn.to.name.clone(), Some(140.), Align::Left))
    });
    let body = if rows.is_empty() {
        v_flex().child(empty_note("No transactions", cx))
    } else {
        v_flex().children(body_rows)
    };
    v_flex().flex_1().min_h_0().child(header).child(
        div()
            .id(id)
            .flex_1()
            .min_h_0()
            .child(body)
            .overflow_y_scrollbar(),
    )
}

impl Render for EntryPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form_date = self.form.read(cx).form().date;
        let on_day = self.data.transactions_on(form_date);
        let later = self.data.upcoming(today());
        h_flex()
            .size_full()
            .items_start()
            .gap_3()
            .p_3()
            .bg(cx.theme().background)
            .child(
                panel("New Transaction", cx)
                    .w(px(300.))
                    .child(self.form.clone()),
            )
            .child(self.render_balances(cx))
            .child(
                v_flex()
                    .flex_1()
                    .h_full()
                    .min_w(px(400.))
                    .gap_3()
                    .child(
                        panel_with_total(
                            format!("Today's Transactions ({})", format_date(form_date)),
                            Some(total(&on_day)),
                            cx,
                        )
                        .flex_1()
                        .min_h_0()
                        .child(transaction_list("today-list", &on_day, cx)),
                    )
                    .child(
                        panel_with_total("Upcoming Transactions", Some(total(&later)), cx)
                            .flex_1()
                            .min_h_0()
                            .child(transaction_list("upcoming-list", &later, cx)),
                    ),
            )
    }
}
