//! Accounts page: per-day running balances of every account, plus controls
//! to mark accounts tracked/untracked and rename them.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::table::{DataTable, TableState};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AppContext as _, Context, Div, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Subscription, Window, div, px,
};
use txn_core::{Account, AccountId, BalanceSheet, Snapshot};

use crate::command::Command;
use crate::dates::today;
use crate::grid::{Align, balance_grid};
use crate::ui::style::{empty_note, header_cell, panel, sheet_row, text_cell};
use crate::ui::table::GridDelegate;
use crate::ui::{PageEvent, row_id};

/// The Accounts page view.
pub struct AccountsPage {
    data: Rc<Snapshot>,
    show_untracked: bool,
    table: Entity<TableState<GridDelegate>>,
    renaming: Option<AccountId>,
    rename_input: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PageEvent> for AccountsPage {}

impl AccountsPage {
    /// Creates the page showing tracked accounts only.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let table = cx.new(|cx| {
            TableState::new(GridDelegate::new(), window, cx)
                .sortable(false)
                .col_movable(false)
                .col_selectable(false)
                .row_header(false)
        });
        let rename_input = cx.new(|cx| InputState::new(window, cx));
        let subscriptions = vec![cx.subscribe_in(
            &rename_input,
            window,
            |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.save_rename(cx);
                }
            },
        )];
        Self {
            data: Rc::default(),
            show_untracked: false,
            table,
            renaming: None,
            rename_input,
            _subscriptions: subscriptions,
        }
    }

    /// Shows freshly loaded data.
    pub fn set_data(&mut self, data: Rc<Snapshot>, _: &mut Window, cx: &mut Context<Self>) {
        self.data = data;
        self.refresh_grid(cx);
    }

    /// Leaves rename mode after a successful rename.
    pub fn command_succeeded(&mut self, command: &Command, _: &mut Window, cx: &mut Context<Self>) {
        if let Command::RenameAccount { id, .. } = command
            && self.renaming == Some(*id)
        {
            self.renaming = None;
            cx.notify();
        }
    }

    /// Shows or hides untracked accounts' columns.
    pub fn set_show_untracked(&mut self, show: bool, cx: &mut Context<Self>) {
        self.show_untracked = show;
        self.refresh_grid(cx);
    }

    /// Column headers currently shown in the grid.
    #[cfg(test)]
    pub fn grid_columns(&self, cx: &gpui_kit::App) -> Vec<String> {
        self.table
            .read(cx)
            .delegate()
            .grid
            .columns
            .iter()
            .map(|c| c.name.clone())
            .collect()
    }

    /// Asks the app to include or exclude an account from totals.
    pub fn set_tracked(account: &Account, tracked: bool, cx: &mut Context<Self>) {
        cx.emit(PageEvent::Run(Command::SetAccountTracked {
            id: account.id,
            tracked,
        }));
    }

    /// Switches an account row to an inline rename box.
    pub fn start_rename(&mut self, id: AccountId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.data.accounts.iter().find(|a| a.id == id) else {
            return;
        };
        let name = account.name.clone();
        self.renaming = Some(id);
        self.rename_input.update(cx, |input, cx| {
            input.set_value(name, window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    /// Asks the app to rename the account being edited.
    pub fn save_rename(&mut self, cx: &mut Context<Self>) {
        let Some(account) = self
            .renaming
            .and_then(|id| self.data.accounts.iter().find(|a| a.id == id))
        else {
            return;
        };
        let command = Command::RenameAccount {
            id: account.id,
            old_name: account.name.clone(),
            name: self.rename_input.read(cx).value().trim().to_owned(),
        };
        cx.emit(PageEvent::Run(command));
    }

    fn refresh_grid(&mut self, cx: &mut Context<Self>) {
        let sheet = BalanceSheet::build(
            &self.data.accounts,
            &self.data.transactions,
            today(),
            self.show_untracked,
        );
        let grid = balance_grid(&sheet);
        self.table.update(cx, |table, cx| {
            table.delegate_mut().grid = grid;
            table.refresh(cx);
            cx.notify();
        });
        cx.notify();
    }

    fn render_account_row(&self, account: &Account, cx: &mut Context<Self>) -> Div {
        let id = account.id;
        if self.renaming == Some(id) {
            return sheet_row(cx)
                .child(
                    div()
                        .flex_1()
                        .px_1()
                        .child(Input::new(&self.rename_input).small()),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .px_1()
                        .child(
                            Button::new("save-account-name")
                                .label("Save")
                                .xsmall()
                                .primary()
                                .on_click(cx.listener(|this, _, _, cx| this.save_rename(cx))),
                        )
                        .child(
                            Button::new("cancel-account-name")
                                .label("Cancel")
                                .xsmall()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.renaming = None;
                                    cx.notify();
                                })),
                        ),
                );
        }
        let account_for_switch = account.clone();
        sheet_row(cx)
            .child(text_cell(account.name.clone(), None, Align::Left))
            .child(
                h_flex().w(px(80.)).justify_center().child(
                    Switch::new(row_id("tracked", id))
                        .checked(account.tracked)
                        .small()
                        .on_change(cx.listener(move |_, checked: &bool, _, cx| {
                            Self::set_tracked(&account_for_switch, *checked, cx);
                        })),
                ),
            )
            .child(
                h_flex().w(px(80.)).px_1().child(
                    Button::new(row_id("rename-account", id))
                        .label("Rename")
                        .xsmall()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.start_rename(id, window, cx);
                        })),
                ),
            )
    }
}

impl Render for AccountsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let data = Rc::clone(&self.data);
        let rows: Vec<Div> = data
            .accounts
            .iter()
            .map(|account| self.render_account_row(account, cx))
            .collect();
        let accounts_body = if rows.is_empty() {
            v_flex().child(empty_note("No accounts yet", cx))
        } else {
            v_flex().children(rows)
        };
        let has_rows = !self.table.read(cx).delegate().grid.rows.is_empty();
        v_flex()
            .size_full()
            .gap_2()
            .p_3()
            .child(
                h_flex().child(
                    Switch::new("show-untracked")
                        .checked(self.show_untracked)
                        .label("Show untracked accounts")
                        .on_change(cx.listener(|this, checked: &bool, _, cx| {
                            this.set_show_untracked(*checked, cx);
                        })),
                ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .gap_3()
                    .child(
                        panel("Balances by Day", cx)
                            .flex_1()
                            .h_full()
                            .min_w_0()
                            .child(if has_rows {
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .child(DataTable::new(&self.table).stripe(true).bordered(false))
                            } else {
                                div().child(empty_note("No transactions yet", cx))
                            }),
                    )
                    .child(
                        panel("Accounts", cx)
                            .w(px(400.))
                            .max_h_full()
                            .child(
                                sheet_row(cx)
                                    .child(header_cell("Account", None, Align::Left))
                                    .child(header_cell("Tracked", Some(80.), Align::Left))
                                    .child(header_cell("", Some(80.), Align::Left)),
                            )
                            .child(
                                div()
                                    .id("account-rows")
                                    .flex_1()
                                    .min_h_0()
                                    .child(accounts_body)
                                    .overflow_y_scrollbar(),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui_kit::{TestAppContext, VisualTestContext};

    use super::*;
    use crate::fixtures::{account, date, txn};

    fn mount(
        cx: &mut TestAppContext,
    ) -> (
        Entity<AccountsPage>,
        Rc<RefCell<Vec<PageEvent>>>,
        &mut VisualTestContext,
    ) {
        cx.update(gpui_kit::init);
        let (page, cx) = cx.add_window_view(AccountsPage::new);
        let checking = account(1, "Checking", true);
        let grid = account(2, "Nat Grid", false);
        let data = Rc::new(Snapshot {
            transactions: vec![txn(1, date(2026, 1, 1), 100, &checking, &grid)],
            accounts: vec![checking, grid],
            ..Snapshot::default()
        });
        page.update_in(cx, |page, window, cx| page.set_data(data, window, cx));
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

    #[gpui_kit::test]
    fn grid_hides_untracked_accounts_by_default(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        let columns = page.read_with(cx, super::AccountsPage::grid_columns);
        assert_eq!(columns, ["Date", "Checking", "Total"]);
    }

    #[gpui_kit::test]
    fn showing_untracked_adds_their_columns(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        page.update_in(cx, |page, _, cx| page.set_show_untracked(true, cx));
        let columns = page.read_with(cx, super::AccountsPage::grid_columns);
        assert_eq!(columns, ["Date", "Checking", "Nat Grid", "Total"]);
    }

    #[gpui_kit::test]
    fn toggling_tracked_emits_command(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx);
        page.update_in(cx, |_, _, cx| {
            AccountsPage::set_tracked(&account(2, "Nat Grid", false), true, cx);
        });
        cx.run_until_parked();
        assert_eq!(
            events.borrow().as_slice(),
            [PageEvent::Run(Command::SetAccountTracked {
                id: AccountId(2),
                tracked: true
            })]
        );
    }

    #[gpui_kit::test]
    fn rename_emits_old_and_trimmed_new_name(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.start_rename(AccountId(1), window, cx);
            page.rename_input
                .update(cx, |input, cx| input.set_value("Ally ", window, cx));
            page.save_rename(cx);
        });
        cx.run_until_parked();
        assert_eq!(
            events.borrow().as_slice(),
            [PageEvent::Run(Command::RenameAccount {
                id: AccountId(1),
                old_name: "Checking".into(),
                name: "Ally".into()
            })]
        );
    }
}
