//! Transactions page: a filter bar and a sortable, virtualised table of every
//! transaction, with Edit (same form as Entry, in a dialog) and Delete.

use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::date_picker::{DatePicker, DatePickerEvent, DatePickerState};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::table::{DataTable, TableState};
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, div, px,
};
use txn_core::messages::confirm_delete_transaction;
use txn_core::{
    AccountId, CategoryId, EntryForm, Snapshot, SortColumn, Transaction, TransactionFilter,
    TransactionId, TransactionView,
};

use crate::command::Command;
use crate::dates::{PICKER_DATE_FORMAT, from_civil};
use crate::grid::transaction_grid;
use crate::ui::PageEvent;
use crate::ui::choice::{Choice, account_choices, category_choices};
use crate::ui::style::{field, panel};
use crate::ui::table::{GridDelegate, RowAction};
use crate::ui::transaction_form::{FormEvent, TransactionForm};

type CategorySelect = SelectState<Vec<Choice<CategoryId>>>;
type AccountSelect = SelectState<Vec<Choice<AccountId>>>;

/// The Transactions page view.
pub struct TransactionsPage {
    data: Rc<Snapshot>,
    view: TransactionView,
    table: Entity<TableState<GridDelegate>>,
    search: Entity<InputState>,
    category: Entity<CategorySelect>,
    account: Entity<AccountSelect>,
    date_from: Entity<DatePickerState>,
    date_to: Entity<DatePickerState>,
    edit_form: Entity<TransactionForm>,
    editing: Option<TransactionId>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PageEvent> for TransactionsPage {}

impl TransactionsPage {
    /// Creates the page sorted by date, newest first, with no filter.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let table = Self::new_table(window, cx);
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Search description, category, account, amount")
        });
        let category = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let account = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let date_from =
            cx.new(|cx| DatePickerState::new(window, cx).date_format(PICKER_DATE_FORMAT));
        let date_to = cx.new(|cx| DatePickerState::new(window, cx).date_format(PICKER_DATE_FORMAT));
        let edit_form = cx.new(|cx| TransactionForm::new(crate::dates::today(), window, cx));

        let subscriptions = vec![
            cx.subscribe_in(&search, window, |this, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.view.filter.text = input.read(cx).value().to_string();
                    this.refresh_table(cx);
                }
            }),
            cx.subscribe_in(
                &category,
                window,
                |this, _, event: &SelectEvent<Vec<Choice<CategoryId>>>, _, cx| {
                    let SelectEvent::Confirm(value) = event;
                    this.view.filter.category_id = *value;
                    this.refresh_table(cx);
                },
            ),
            cx.subscribe_in(
                &account,
                window,
                |this, _, event: &SelectEvent<Vec<Choice<AccountId>>>, _, cx| {
                    let SelectEvent::Confirm(value) = event;
                    this.view.filter.account_id = *value;
                    this.refresh_table(cx);
                },
            ),
            cx.subscribe_in(
                &date_from,
                window,
                |this, _, event: &DatePickerEvent, _, cx| {
                    let DatePickerEvent::Change(value) = event;
                    this.view.filter.date_from = value.start().and_then(|d| from_civil(d.date()));
                    this.refresh_table(cx);
                },
            ),
            cx.subscribe_in(
                &date_to,
                window,
                |this, _, event: &DatePickerEvent, _, cx| {
                    let DatePickerEvent::Change(value) = event;
                    this.view.filter.date_to = value.start().and_then(|d| from_civil(d.date()));
                    this.refresh_table(cx);
                },
            ),
            cx.subscribe(&edit_form, |this, _, event: &FormEvent, cx| match event {
                FormEvent::Submit(draft) => {
                    if let Some(id) = this.editing {
                        cx.emit(PageEvent::Run(Command::UpdateTransaction(
                            id,
                            draft.clone(),
                        )));
                    }
                }
                FormEvent::Invalid(message) => cx.emit(PageEvent::Error(message.clone())),
            }),
        ];

        Self {
            data: Rc::default(),
            view: TransactionView::default(),
            table,
            search,
            category,
            account,
            date_from,
            date_to,
            edit_form,
            editing: None,
            _subscriptions: subscriptions,
        }
    }

    /// The transactions table, wired to sort on header clicks and to
    /// edit/delete on row buttons.
    fn new_table(window: &mut Window, cx: &mut Context<Self>) -> Entity<TableState<GridDelegate>> {
        let page = cx.entity().downgrade();
        let on_header = {
            let page = page.clone();
            Rc::new(
                move |col_ix: usize, _: &mut Window, cx: &mut gpui_kit::App| {
                    // Ignoring the error is fine: it only fails once the page is gone.
                    let _ = page.update(cx, |page, cx| page.toggle_sort(col_ix, cx));
                },
            )
        };
        let on_row = Rc::new(
            move |action: RowAction, id: i64, window: &mut Window, cx: &mut gpui_kit::App| {
                let id = TransactionId(id);
                let _ = page.update(cx, |page, cx| match action {
                    RowAction::Edit => page.edit(id, window, cx),
                    RowAction::Delete => page.request_delete(id, window, cx),
                });
            },
        );
        cx.new(|cx| {
            TableState::new(
                GridDelegate::new()
                    .on_header_click(on_header)
                    .on_row_action(on_row),
                window,
                cx,
            )
            .sortable(false)
            .col_movable(false)
            .col_selectable(false)
            .row_header(false)
        })
    }

    /// Shows freshly loaded data.
    pub fn set_data(&mut self, data: Rc<Snapshot>, window: &mut Window, cx: &mut Context<Self>) {
        let categories = category_choices(&data.categories);
        let accounts = account_choices(&data.accounts);
        self.category
            .update(cx, |select, cx| select.set_items(categories, window, cx));
        self.account
            .update(cx, |select, cx| select.set_items(accounts, window, cx));
        self.edit_form
            .update(cx, |form, cx| form.set_data(&data, window, cx));
        self.data = data;
        self.refresh_table(cx);
    }

    /// Closes the edit dialog once its changes were saved.
    pub fn command_succeeded(
        &mut self,
        command: &Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Command::UpdateTransaction(id, _) = command
            && self.editing == Some(*id)
        {
            self.editing = None;
            window.close_dialog(cx);
        }
    }

    /// Handles a header click on column `col_ix`.
    pub fn toggle_sort(&mut self, col_ix: usize, cx: &mut Context<Self>) {
        if let Some(&column) = SortColumn::ALL.get(col_ix) {
            self.view.toggle_sort(column);
            self.refresh_table(cx);
        }
    }

    /// Opens the edit dialog for a transaction.
    pub fn edit(&mut self, id: TransactionId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(txn) = self.data.transactions.iter().find(|t| t.id == id) else {
            return;
        };
        let form = EntryForm::from_transaction(txn);
        self.editing = Some(id);
        self.edit_form
            .update(cx, |edit, cx| edit.load(form, window, cx));
        let edit_form = self.edit_form.clone();
        let page = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, _| {
            let page = page.clone();
            dialog
                .title("Edit Transaction")
                .w(px(380.))
                .child(edit_form.clone())
                .on_close(move |_, _, cx| {
                    let _ = page.update(cx, |page, _| page.editing = None);
                })
        });
    }

    /// Asks for confirmation before deleting a transaction.
    pub fn request_delete(
        &mut self,
        id: TransactionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(txn) = self.data.transactions.iter().find(|t| t.id == id) else {
            return;
        };
        let txn = txn.clone();
        let description = confirm_delete_transaction(&txn);
        let page = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let page = page.clone();
            let txn = txn.clone();
            alert
                .title("Delete transaction")
                .description(description.clone())
                .show_cancel(true)
                .ok_text("Delete")
                .on_ok(move |_, _, cx| {
                    let txn = txn.clone();
                    page.update(cx, |_, cx| Self::confirm_delete(txn, cx))
                        .is_ok()
                })
        });
    }

    /// Asks the app to delete the transaction (after the user confirmed).
    pub fn confirm_delete(txn: Transaction, cx: &mut Context<Self>) {
        cx.emit(PageEvent::Run(Command::DeleteTransaction(txn)));
    }

    /// Resets every filter control.
    pub fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.view.filter = TransactionFilter::default();
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.category
            .update(cx, |select, cx| select.set_selected_index(None, window, cx));
        self.account
            .update(cx, |select, cx| select.set_selected_index(None, window, cx));
        for picker in [&self.date_from, &self.date_to] {
            picker.update(cx, |picker, cx| {
                picker.set_date(
                    gpui_kit::component::calendar::Date::Single(None),
                    window,
                    cx,
                );
            });
        }
        self.refresh_table(cx);
    }

    /// Number of rows currently shown.
    pub fn row_count(&self, cx: &gpui_kit::App) -> usize {
        self.table.read(cx).delegate().grid.rows.len()
    }

    fn refresh_table(&mut self, cx: &mut Context<Self>) {
        let grid = transaction_grid(&self.view, &self.data.transactions);
        self.table.update(cx, |table, cx| {
            table.delegate_mut().grid = grid;
            table.refresh(cx);
            cx.notify();
        });
        cx.notify();
    }
}

impl Render for TransactionsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.row_count(cx);
        let total = self.data.transactions.len();
        let filters = h_flex()
            .gap_2()
            .p_2()
            .items_end()
            .flex_wrap()
            .child(field(
                "Search",
                div()
                    .w(px(260.))
                    .child(Input::new(&self.search).cleanable(true)),
            ))
            .child(field(
                "Category",
                Select::new(&self.category)
                    .placeholder(SharedString::from("All categories"))
                    .cleanable(true)
                    .w(px(170.)),
            ))
            .child(field(
                "Account",
                Select::new(&self.account)
                    .placeholder(SharedString::from("All accounts"))
                    .cleanable(true)
                    .w(px(190.)),
            ))
            .child(field(
                "From date",
                DatePicker::new(&self.date_from)
                    .placeholder("Any")
                    .cleanable(true)
                    .w(px(150.)),
            ))
            .child(field(
                "To date",
                DatePicker::new(&self.date_to)
                    .placeholder("Any")
                    .cleanable(true)
                    .w(px(150.)),
            ))
            .child(
                Button::new("clear-filters")
                    .label("Clear filters")
                    .on_click(cx.listener(|this, _, window, cx| this.clear_filters(window, cx))),
            );
        v_flex().size_full().gap_2().p_3().child(filters).child(
            panel(format!("Transactions ({shown} of {total})"), cx)
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(DataTable::new(&self.table).stripe(true).bordered(false)),
                )
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Click a column header to sort; click again to reverse."),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui_kit::{TestAppContext, VisualTestContext, WindowOptions};
    use txn_core::Money;

    use super::*;
    use crate::fixtures::{account, category, date, txn};

    fn data() -> Rc<Snapshot> {
        let checking = account(1, "Checking", true);
        let grid = account(2, "Nat Grid", false);
        let store = account(3, "Wegmans", false);
        Rc::new(Snapshot {
            categories: vec![category(1, "Other")],
            transactions: vec![
                txn(1, date(2026, 11, 20), 20_082, &checking, &grid),
                txn(2, date(2026, 11, 24), 1_000, &checking, &store),
            ],
            accounts: vec![checking, grid, store],
            ..Snapshot::default()
        })
    }

    fn mount(
        cx: &mut TestAppContext,
    ) -> (
        Entity<TransactionsPage>,
        Rc<RefCell<Vec<PageEvent>>>,
        &mut VisualTestContext,
    ) {
        cx.update(gpui_kit::init);
        // The edit dialog needs the window's Root, so open it like the app does.
        let (window, page) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| TransactionsPage::new(window, cx))
            })
            .unwrap()
        });
        let cx = VisualTestContext::from_window(window, cx).into_mut();
        page.update_in(cx, |page, window, cx| page.set_data(data(), window, cx));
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

    fn first_header(page: &Entity<TransactionsPage>, cx: &mut VisualTestContext) -> String {
        page.read_with(cx, |page, cx| {
            page.table.read(cx).delegate().grid.columns[2].name.clone()
        })
    }

    #[gpui_kit::test]
    fn header_click_sorts_by_that_column_ascending(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        page.update_in(cx, |page, _, cx| page.toggle_sort(2, cx));
        assert_eq!(first_header(&page, cx), "Amount ▲");
    }

    #[gpui_kit::test]
    fn second_header_click_reverses_the_sort(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        page.update_in(cx, |page, _, cx| {
            page.toggle_sort(2, cx);
            page.toggle_sort(2, cx);
        });
        assert_eq!(first_header(&page, cx), "Amount ▼");
    }

    #[gpui_kit::test]
    fn typing_a_search_narrows_the_rows(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.search
                .update(cx, |input, cx| input.replace_all("wegmans", window, cx));
        });
        cx.run_until_parked();
        assert_eq!(page.read_with(cx, super::TransactionsPage::row_count), 1);
    }

    #[gpui_kit::test]
    fn clear_filters_shows_every_row(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.search
                .update(cx, |input, cx| input.replace_all("wegmans", window, cx));
        });
        cx.run_until_parked();
        page.update_in(cx, super::TransactionsPage::clear_filters);
        assert_eq!(page.read_with(cx, super::TransactionsPage::row_count), 2);
    }

    #[gpui_kit::test]
    fn saving_the_edit_form_emits_update(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.edit(TransactionId(2), window, cx);
            page.edit_form
                .update(cx, |form, cx| form.submit(window, cx));
        });
        cx.run_until_parked();
        assert!(matches!(
            events.borrow().as_slice(),
            [PageEvent::Run(Command::UpdateTransaction(TransactionId(2), draft))]
                if draft.amount == Money::from_cents(1_000) && draft.to_account == "Wegmans"
        ));
    }

    #[gpui_kit::test]
    fn confirm_delete_emits_delete_with_the_transaction(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx);
        let first = data().transactions[0].clone();
        page.update_in(cx, |_, _, cx| {
            TransactionsPage::confirm_delete(first.clone(), cx);
        });
        cx.run_until_parked();
        assert_eq!(
            events.borrow().as_slice(),
            [PageEvent::Run(Command::DeleteTransaction(first))]
        );
    }
}
