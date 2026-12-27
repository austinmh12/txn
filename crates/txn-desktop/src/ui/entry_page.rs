//! Entry page: the "New Transaction" form, today's Balances, and the
//! transactions dated on the form's day and after today.

use std::rc::Rc;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Styled as _, Subscription, Window, div, px,
};

use txn_core::empty::{self, EmptyState};
use txn_core::messages::upcoming_heading;
use txn_core::{BalanceCheck, Money, Snapshot, Transaction, format_date, total};

use crate::command::Command;
use crate::dates::today;
use crate::grid::Align;
use crate::ui::PageEvent;
use crate::ui::name_input::AccountInput;
use crate::ui::style::{
    empty_note, empty_state, header_cell, money_cell, panel, panel_with_total, sheet_row, text_cell,
};
use crate::ui::transaction_form::{FormEvent, TransactionForm};

/// The Entry page view.
pub struct EntryPage {
    data: Rc<Snapshot>,
    form: Entity<TransactionForm>,
    check: BalanceCheck,
    check_account: AccountInput,
    check_amount: Entity<InputState>,
    /// The user's [`UserSettings::upcoming_days`](txn_core::UserSettings::upcoming_days).
    upcoming_days: Option<u32>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PageEvent> for EntryPage {}

impl EntryPage {
    /// Creates the page with an empty form dated today.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let form = cx.new(|cx| {
            TransactionForm::new(today(), window, cx)
                .repeatable()
                .clearable()
        });
        let check_account = AccountInput::new("Account", window, cx);
        let check_amount = cx.new(|cx| InputState::new(window, cx).placeholder("Balance"));
        let subscriptions = vec![
            cx.subscribe_in(&check_account.input, window, |this, input, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.check.account = input.read(cx).value().to_string();
                    cx.notify();
                }
            }),
            cx.subscribe_in(
                &check_amount,
                window,
                |this, input, event, window, cx| match event {
                    InputEvent::Change => {
                        this.check.amount = input.read(cx).value().to_string();
                        cx.notify();
                    }
                    InputEvent::Blur => {
                        this.check.round_amount();
                        if input.read(cx).value() != this.check.amount.as_str() {
                            let text = this.check.amount.clone();
                            input.update(cx, |input, cx| input.set_value(text, window, cx));
                        }
                    }
                    InputEvent::PressEnter { .. } | InputEvent::Focus => {}
                },
            ),
            cx.subscribe(&form, |_, _, event: &FormEvent, cx| {
                cx.emit(match event {
                    FormEvent::Submit(draft) => {
                        PageEvent::Run(Command::CreateTransaction(draft.clone()))
                    }
                    FormEvent::SubmitRepeat(draft) => {
                        PageEvent::Run(Command::CreateRepeat(draft.clone()))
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
            check: BalanceCheck::default(),
            check_account,
            check_amount,
            upcoming_days: None,
            _subscriptions: subscriptions,
        }
    }

    /// Follows the user's upcoming days setting (`None`: no limit).
    pub fn set_upcoming_days(&mut self, days: Option<u32>, cx: &mut Context<Self>) {
        if self.upcoming_days != days {
            self.upcoming_days = days;
            cx.notify();
        }
    }

    /// The Upcoming Transactions list: after today, within the user's days.
    fn upcoming(&self) -> Vec<&Transaction> {
        self.data.upcoming(today(), self.upcoming_days)
    }

    /// The Upcoming Transactions heading, naming the window.
    fn upcoming_heading(&self) -> String {
        upcoming_heading(self.upcoming_days)
    }

    /// The balance check as typed.
    #[cfg(test)]
    pub fn check(&self) -> &BalanceCheck {
        &self.check
    }

    /// The account picker and amount of the balance check, and how the
    /// amount compares with the account's balance on the form's date.
    fn render_check(&self, cx: &App) -> Div {
        let date = self.form.read(cx).form().date;
        let result = self
            .check
            .compare(&self.data.accounts, &self.data.transactions, date);
        let muted = cx.theme().muted_foreground;
        let mut body = v_flex()
            .gap_2()
            .p_2()
            .child(self.check_account.element())
            .child(Input::new(&self.check_amount));
        body = match result {
            Some(found) => body
                .child(
                    sheet_row(cx)
                        .child(text_cell("Balance", None, Align::Left))
                        .child(money_cell(found.balance, Some(120.), true, cx)),
                )
                .child(
                    sheet_row(cx)
                        .font_weight(FontWeight::BOLD)
                        .child(text_cell("Difference", None, Align::Left))
                        .child(money_cell(found.difference, Some(120.), true, cx)),
                )
                .child(div().text_xs().text_color(muted).child(found.note())),
            None => body.child(div().text_xs().text_color(muted).child(format!(
                "Pick an account and type its balance to compare with {}.",
                format_date(date)
            ))),
        };
        panel("Check Balance", cx).child(body)
    }

    /// Shows freshly loaded data.
    pub fn set_data(&mut self, data: Rc<Snapshot>, _: &mut Window, cx: &mut Context<Self>) {
        self.form.update(cx, |form, cx| form.set_data(&data, cx));
        self.check_account.set_items(&data.accounts, cx);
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
        if matches!(
            command,
            Command::CreateTransaction(_) | Command::CreateRepeat(_)
        ) {
            self.form.update(cx, |form, cx| form.clear(window, cx));
        }
    }

    fn render_balances(&self, cx: &mut Context<Self>) -> Div {
        let sheet = self.data.balances_on(today());
        let row = sheet.rows.first();
        let mut body = v_flex().child(
            sheet_row(cx)
                .child(header_cell("Account", None, Align::Left, cx))
                .child(header_cell("Balance", Some(120.), Align::Right, cx)),
        );
        if sheet.accounts.is_empty() {
            body = body.child(empty_state(
                empty::tracked_accounts(&self.data),
                "empty-balances",
                cx,
            ));
        }
        let balances = row.map(|r| r.balances.as_slice()).unwrap_or_default();
        for (account, balance) in sheet.accounts.iter().zip(balances) {
            body = body.child(
                sheet_row(cx)
                    .child(text_cell(account.name.clone(), None, Align::Left))
                    .child(money_cell(*balance, Some(120.), true, cx)),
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
                    cx,
                )),
        );
        panel(format!("Balances ({})", format_date(today())), cx)
            .w(px(300.))
            .child(body)
    }
}

/// The Date | Description | Amount | Category | From | To list used by the
/// Today's and Upcoming panels.
fn transaction_list(id: &'static str, rows: &[&Transaction], empty: EmptyState, cx: &App) -> Div {
    let header = sheet_row(cx)
        .child(header_cell("Date", Some(95.), Align::Left, cx))
        .child(header_cell("Description", None, Align::Left, cx))
        .child(header_cell("Amount", Some(95.), Align::Right, cx))
        .child(header_cell("Category", Some(115.), Align::Left, cx))
        .child(header_cell("From", Some(140.), Align::Left, cx))
        .child(header_cell("To", Some(140.), Align::Left, cx));
    let body_rows = rows.iter().map(|txn| {
        sheet_row(cx)
            .child(text_cell(format_date(txn.date), Some(95.), Align::Left))
            .child(text_cell(txn.memo.clone(), None, Align::Left))
            .child(money_cell(txn.amount, Some(95.), false, cx))
            .child(text_cell(
                txn.category.name.clone(),
                Some(115.),
                Align::Left,
            ))
            .child(text_cell(txn.from.name.clone(), Some(140.), Align::Left))
            .child(text_cell(txn.to.name.clone(), Some(140.), Align::Left))
    });
    let body = if rows.is_empty() {
        v_flex().child(empty_note(empty.text, cx))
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
        let later = self.upcoming();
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
            .child(
                v_flex()
                    .w(px(300.))
                    .gap_3()
                    .child(self.render_balances(cx))
                    .child(self.render_check(cx)),
            )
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
                        .child(transaction_list(
                            "today-list",
                            &on_day,
                            empty::on_date(),
                            cx,
                        )),
                    )
                    .child(
                        panel_with_total(self.upcoming_heading(), Some(total(&later)), cx)
                            .flex_1()
                            .min_h_0()
                            .child(transaction_list(
                                "upcoming-list",
                                &later,
                                empty::upcoming(),
                                cx,
                            )),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{TestAppContext, VisualTestContext};
    use txn_core::BalanceComparison;

    use super::*;
    use crate::fixtures::{account, txn};

    fn mount(cx: &mut TestAppContext) -> (Entity<EntryPage>, &mut VisualTestContext) {
        cx.update(gpui_kit::init);
        let (page, cx) = cx.add_window_view(EntryPage::new);
        let checking = account(1, "Checking", true);
        let employer = account(2, "Employer", false);
        let data = Rc::new(Snapshot {
            transactions: vec![txn(1, today(), 10_000, &employer, &checking)],
            accounts: vec![checking, employer],
            ..Snapshot::default()
        });
        page.update_in(cx, |page, window, cx| page.set_data(data, window, cx));
        (page, cx)
    }

    fn type_check(page: &Entity<EntryPage>, cx: &mut VisualTestContext, name: &str, amount: &str) {
        let (name, amount) = (name.to_owned(), amount.to_owned());
        page.update_in(cx, |page, window, cx| {
            page.check_account
                .input
                .update(cx, |input, cx| input.replace_all(name, window, cx));
            page.check_amount
                .update(cx, |input, cx| input.replace_all(amount, window, cx));
        });
        cx.run_until_parked();
    }

    fn compared(page: &Entity<EntryPage>, cx: &mut VisualTestContext) -> Option<BalanceComparison> {
        page.read_with(cx, |page, cx| {
            let date = page.form.read(cx).form().date;
            page.check()
                .compare(&page.data.accounts, &page.data.transactions, date)
        })
    }

    #[gpui_kit::test]
    fn typed_check_compares_with_the_balance(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        type_check(&page, cx, "checking", "125");
        assert_eq!(
            compared(&page, cx).map(|c| c.difference),
            Some(Money::from_cents(2_500))
        );
    }

    /// The page with transactions 3 and 10 days from today.
    fn mount_with_later(cx: &mut TestAppContext) -> (Entity<EntryPage>, &mut VisualTestContext) {
        let (page, cx) = mount(cx);
        let checking = account(1, "Checking", true);
        let shop = account(3, "Shop", false);
        let later = |id, days| {
            txn(
                id,
                today() + chrono::Days::new(days),
                1_000,
                &checking,
                &shop,
            )
        };
        let data = Rc::new(Snapshot {
            transactions: vec![later(2, 3), later(3, 10)],
            accounts: vec![checking.clone(), shop.clone()],
            ..Snapshot::default()
        });
        page.update_in(cx, |page, window, cx| page.set_data(data, window, cx));
        (page, cx)
    }

    fn upcoming_ids(page: &Entity<EntryPage>, cx: &mut VisualTestContext) -> Vec<i64> {
        page.read_with(cx, |page, _| {
            page.upcoming().iter().map(|t| t.id.0).collect()
        })
    }

    #[gpui_kit::test]
    fn upcoming_lists_every_future_transaction_by_default(cx: &mut TestAppContext) {
        let (page, cx) = mount_with_later(cx);
        assert_eq!(upcoming_ids(&page, cx), [2, 3]);
    }

    #[gpui_kit::test]
    fn upcoming_follows_the_users_days(cx: &mut TestAppContext) {
        let (page, cx) = mount_with_later(cx);
        page.update(cx, |page, cx| page.set_upcoming_days(Some(5), cx));
        assert_eq!(upcoming_ids(&page, cx), [2]);
    }

    #[gpui_kit::test]
    fn upcoming_heading_names_the_days(cx: &mut TestAppContext) {
        let (page, cx) = mount_with_later(cx);
        page.update(cx, |page, cx| page.set_upcoming_days(Some(5), cx));
        assert_eq!(
            page.read_with(cx, |page, _| page.upcoming_heading()),
            "Upcoming Transactions (next 5 days)"
        );
    }

    #[gpui_kit::test]
    fn form_offers_the_clear_button(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        assert!(page.read_with(cx, |page, cx| page.form.read(cx).is_clearable()));
    }

    #[gpui_kit::test]
    fn unknown_account_compares_nothing(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        type_check(&page, cx, "nowhere", "125");
        assert_eq!(compared(&page, cx), None);
    }

    #[gpui_kit::test]
    fn sync_keeps_the_typed_check_and_form(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        type_check(&page, cx, "checking", "125");
        let form = page.read_with(cx, |page, cx| page.form.read(cx).form().clone());
        let fresh = page.read_with(cx, |page, _| (*page.data).clone());
        page.update_in(cx, |page, window, cx| {
            page.set_data(Rc::new(fresh), window, cx);
        });
        cx.run_until_parked();
        let state = page.read_with(cx, |page, cx| {
            (
                page.check_account.input.read(cx).value().to_string(),
                page.check_amount.read(cx).value().to_string(),
                page.form.read(cx).form().clone(),
            )
        });
        assert_eq!(state, ("checking".to_owned(), "125".to_owned(), form));
    }
}
