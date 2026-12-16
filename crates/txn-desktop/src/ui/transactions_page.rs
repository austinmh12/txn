//! Transactions page: a filter bar and a sortable, virtualised table of every
//! transaction, with Edit (same form as Entry, in a dialog) and Delete.

use std::rc::Rc;

use chrono::NaiveDate;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::date_picker::{DatePicker, DatePickerEvent, DatePickerState};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::table::{DataTable, TableState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, div, px,
};
use txn_core::bulk::{self, AmountRule, BulkEdit, BulkScope, DescriptionRename};
use txn_core::empty;
use txn_core::messages::{self, ONLY_THIS_AND_LATER, capitalise, confirm_delete_transaction};
use txn_core::{
    AccountId, CategoryId, EntryForm, Snapshot, SortColumn, Transaction, TransactionDraft,
    TransactionFilter, TransactionId, TransactionView, launch_row,
};

use crate::command::Command;
use crate::dates::{PICKER_DATE_FORMAT, from_civil, today};
use crate::grid::transaction_grid;
use crate::ui::PageEvent;
use crate::ui::choice::{Choice, account_choices, category_choices};
use crate::ui::style::{empty_state, field, panel};
use crate::ui::table::{GridDelegate, RowAction};
use crate::ui::transaction_form::{FormEvent, TransactionForm};

type CategorySelect = SelectState<Vec<Choice<CategoryId>>>;
type AccountSelect = SelectState<Vec<Choice<AccountId>>>;

/// The one-off scroll to today's rows the first time the table is shown with
/// data. A page lives for one signed-in session, so signing in again starts over.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum LaunchScroll {
    /// No data loaded yet.
    #[default]
    AwaitingData,
    /// Data loaded but the table not yet shown.
    Pending,
    /// Already shown: syncs, edits and page switches keep the user's position.
    Done,
}

impl LaunchScroll {
    /// Notes that data arrived (every reload calls this; only the first counts).
    fn data_loaded(&mut self) {
        if *self == Self::AwaitingData {
            *self = Self::Pending;
        }
    }

    /// The row to scroll to as the table is shown with `rows` (display order):
    /// `launch_row` the first time after data arrived, `None` before and after.
    fn take(&mut self, rows: &[&Transaction], today: NaiveDate) -> Option<usize> {
        if *self != Self::Pending {
            return None;
        }
        *self = Self::Done;
        launch_row(rows, today)
    }
}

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
    /// Whether saving the edit also copies it to transactions with the same
    /// description.
    apply_to_matching: bool,
    /// Whether that copy is limited to this and later transactions.
    later_only: bool,
    /// The user's "match the amount too" words.
    amount_rule: AmountRule,
    /// Pattern and new description of the rename dialog.
    rename: DescriptionRename,
    rename_pattern: Entity<InputState>,
    rename_description: Entity<InputState>,
    /// Whether the rename dialog is open.
    renaming: bool,
    /// Scrolls to today the first time the table is shown with data.
    launch: LaunchScroll,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PageEvent> for TransactionsPage {}

impl TransactionsPage {
    /// Creates the page sorted by date, newest first, with no filter.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let table = Self::new_table(window, cx);
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search (regex): description, category, account, amount")
        });
        let rename_pattern = cx.new(|cx| InputState::new(window, cx).placeholder("e.g. Amazon.*"));
        let rename_description =
            cx.new(|cx| InputState::new(window, cx).placeholder("e.g. Amazon"));
        let category = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let account = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let date_from =
            cx.new(|cx| DatePickerState::new(window, cx).date_format(PICKER_DATE_FORMAT));
        let date_to = cx.new(|cx| DatePickerState::new(window, cx).date_format(PICKER_DATE_FORMAT));
        let edit_form =
            cx.new(|cx| TransactionForm::new(crate::dates::today(), window, cx).editing());

        let mut subscriptions =
            Self::rename_subscriptions(&rename_pattern, &rename_description, window, cx);
        subscriptions.extend([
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
                        cx.emit(PageEvent::Run(this.update_command(id, draft.clone())));
                    }
                }
                FormEvent::Invalid(message) => cx.emit(PageEvent::Error(message.clone())),
                // The edit form never repeats.
                FormEvent::SubmitRepeat(_) => {}
            }),
        ]);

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
            apply_to_matching: false,
            later_only: false,
            amount_rule: AmountRule::default(),
            rename: DescriptionRename::default(),
            rename_pattern,
            rename_description,
            renaming: false,
            launch: LaunchScroll::default(),
            _subscriptions: subscriptions,
        }
    }

    /// Keeps the rename dialog's pattern and description in step with its inputs.
    fn rename_subscriptions(
        pattern: &Entity<InputState>,
        description: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Subscription> {
        vec![
            cx.subscribe_in(pattern, window, |this, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.rename.pattern = input.read(cx).value().to_string();
                    cx.notify();
                }
            }),
            cx.subscribe_in(
                description,
                window,
                |this, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.rename.description = input.read(cx).value().to_string();
                        cx.notify();
                    }
                },
            ),
        ]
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
            .update(cx, |form, cx| form.set_data(&data, cx));
        self.data = data;
        self.launch.data_loaded();
        self.refresh_table(cx);
    }

    /// On the first render with data, scrolls the table to today's rows
    /// (`txn_core::launch_row`). The table's scroll is applied when it is laid
    /// out later in the same frame, so it works before the first layout.
    fn scroll_to_today_once(&mut self, cx: &mut Context<Self>) {
        if self.launch != LaunchScroll::Pending {
            return;
        }
        let rows = self.view.apply(&self.data.transactions);
        if let Some(row) = self.launch.take(&rows, today()) {
            self.table
                .update(cx, |table, cx| table.scroll_to_row(row, cx));
        }
    }

    /// Closes the edit dialog once its changes were saved.
    pub fn command_succeeded(
        &mut self,
        command: &Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let updated = match command {
            Command::UpdateTransaction(id, _)
            | Command::UpdateTransactionWithMatching { id, .. } => Some(*id),
            _ => None,
        };
        if updated.is_some() && self.editing == updated {
            self.editing = None;
            window.close_dialog(cx);
        }
        if matches!(command, Command::RenameDescriptions { .. }) && self.renaming {
            self.renaming = false;
            window.close_dialog(cx);
        }
    }

    /// Opens the dialog that renames every description matching a pattern.
    pub fn open_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.renaming = true;
        let pattern = self.rename_pattern.clone();
        let description = self.rename_description.clone();
        let page = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let state = page.upgrade().map(|entity| {
                let page = entity.read(cx);
                let preview = if page.rename.pattern.trim().is_empty() {
                    None
                } else {
                    Some(
                        page.rename
                            .preview(&page.data.transactions)
                            .map_err(|e| capitalise(&e.to_string())),
                    )
                };
                let plan = page.rename.plan(&page.data.transactions).ok();
                (preview, plan.map(|p| p.ids.len()))
            });
            let (preview, count) = state.unwrap_or((None, None));
            let note = match preview {
                None => div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("The whole description must match, ignoring case."),
                Some(Ok(preview)) => div().text_xs().child(preview.note()),
                Some(Err(problem)) => div().text_xs().text_color(cx.theme().danger).child(problem),
            };
            let label = count.map_or_else(
                || "Change descriptions".to_owned(),
                |n| format!("Change {}", txn_core::messages::plural(n, "description")),
            );
            let on_save = page.clone();
            let on_close = page.clone();
            dialog
                .title("Rename Descriptions")
                .w(px(440.))
                .child(
                    v_flex()
                        .gap_2()
                        .child(field("Pattern (regular expression)", Input::new(&pattern)))
                        .child(field("New description", Input::new(&description)))
                        .child(note)
                        .child(
                            Button::new("rename-descriptions")
                                .primary()
                                .label(label)
                                .disabled(count.is_none())
                                .on_click(move |_, _, cx| {
                                    let _ = on_save.update(cx, Self::submit_rename);
                                }),
                        ),
                )
                .on_close(move |_, _, cx| {
                    let _ = on_close.update(cx, |page, _| page.renaming = false);
                })
        });
    }

    /// Asks the app to rename the matching descriptions, or reports why it
    /// can't.
    pub fn submit_rename(&mut self, cx: &mut Context<Self>) {
        let event = match self.rename.plan(&self.data.transactions) {
            Ok(bulk) => PageEvent::Run(Command::RenameDescriptions {
                rename: self.rename.clone(),
                bulk: Box::new(bulk),
            }),
            Err(error) => PageEvent::Error(capitalise(&error.to_string())),
        };
        cx.emit(event);
    }

    /// Handles a header click on column `col_ix`.
    pub fn toggle_sort(&mut self, col_ix: usize, cx: &mut Context<Self>) {
        if let Some(&column) = SortColumn::ALL.get(col_ix) {
            self.view.toggle_sort(column);
            self.refresh_table(cx);
        }
    }

    /// Uses the user's "match the amount too" words for the edit dialog.
    pub fn set_amount_rule(&mut self, rule: AmountRule, cx: &mut Context<Self>) {
        if self.amount_rule != rule {
            self.amount_rule = rule;
            cx.notify();
        }
    }

    /// The "Also apply to N other transactions…" label for the transaction
    /// being edited; `None` when no other transaction matches.
    pub fn apply_label(&self, cx: &App) -> Option<String> {
        let txn = self.editing_transaction()?;
        match self.current_draft(txn, cx) {
            Some(draft) => bulk::apply_label_for(
                &self.data.transactions,
                txn,
                &draft,
                self.scope(),
                &self.amount_rule,
            ),
            None => bulk::apply_label(&self.data.transactions, txn, &self.amount_rule),
        }
    }

    /// The edit dialog's values as they are now; the transaction's own
    /// values while the form is not valid yet.
    fn current_draft(&self, original: &Transaction, cx: &App) -> Option<TransactionDraft> {
        self.edit_form
            .read(cx)
            .form()
            .to_draft()
            .or_else(|_| EntryForm::from_transaction(original).to_draft())
            .ok()
    }

    /// Which matches "Also apply" covers.
    fn scope(&self) -> BulkScope {
        if self.later_only {
            BulkScope::ThisAndLater
        } else {
            BulkScope::All
        }
    }

    /// Ticks or unticks "Only this and later ones" for the open edit.
    pub fn set_later_only(&mut self, later_only: bool, cx: &mut Context<Self>) {
        self.later_only = later_only;
        cx.notify();
    }

    /// Ticks or unticks "apply to matching" for the open edit.
    pub fn set_apply_to_matching(&mut self, apply: bool, cx: &mut Context<Self>) {
        self.apply_to_matching = apply;
        cx.notify();
    }

    fn editing_transaction(&self) -> Option<&Transaction> {
        let id = self.editing?;
        self.data.transactions.iter().find(|t| t.id == id)
    }

    /// The command saving `draft` over transaction `id`: also copying the
    /// changes to matching transactions when that is ticked and something
    /// copyable changed.
    fn update_command(&self, id: TransactionId, draft: TransactionDraft) -> Command {
        let scope = self.scope();
        let bulk = self
            .editing_transaction()
            .filter(|_| self.apply_to_matching)
            .and_then(|original| {
                BulkEdit::plan_in(
                    original,
                    &draft,
                    &self.data.transactions,
                    scope,
                    &self.amount_rule,
                )
            });
        match bulk {
            Some(bulk) => Command::UpdateTransactionWithMatching {
                id,
                draft,
                bulk: Box::new(bulk),
                scope,
            },
            None => Command::UpdateTransaction(id, draft),
        }
    }

    /// The "Part of the repeat …" note for the edit dialog of transaction
    /// `id`, when it belongs to a repeat.
    pub fn repeat_note(&self, id: TransactionId) -> Option<String> {
        let txn = self.data.transactions.iter().find(|t| t.id == id)?;
        self.data.repeat_of(txn).map(messages::part_of_repeat)
    }

    /// Opens the edit dialog for a transaction.
    pub fn edit(&mut self, id: TransactionId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(txn) = self.data.transactions.iter().find(|t| t.id == id) else {
            return;
        };
        let form = EntryForm::from_transaction(txn);
        let repeat_note = self.repeat_note(id);
        self.editing = Some(id);
        self.apply_to_matching = false;
        self.later_only = false;
        self.edit_form
            .update(cx, |edit, cx| edit.load(form, window, cx));
        let edit_form = self.edit_form.clone();
        let page = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let option = page.upgrade().and_then(|entity| {
                let page = entity.read(cx);
                page.apply_label(cx).map(|label| {
                    (
                        label,
                        page.apply_to_matching,
                        page.later_only,
                        entity.downgrade(),
                    )
                })
            });
            let page = page.clone();
            dialog
                .title("Edit Transaction")
                .w(px(380.))
                .children(repeat_note.clone().map(|note| {
                    div()
                        .px_2()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(note)
                }))
                .child(edit_form.clone())
                .children(option.map(|(label, ticked, later_only, page)| {
                    let later_page = page.clone();
                    v_flex()
                        .gap_1()
                        .pt_2()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .child(
                            Checkbox::new("apply-to-matching")
                                .checked(ticked)
                                .label(label)
                                .on_click(move |checked: &bool, _, cx| {
                                    let checked = *checked;
                                    let _ = page.update(cx, |page, cx| {
                                        page.set_apply_to_matching(checked, cx);
                                    });
                                }),
                        )
                        .child(
                            div().pl_6().child(
                                Checkbox::new("only-this-and-later")
                                    .checked(later_only)
                                    .disabled(!ticked)
                                    .label(ONLY_THIS_AND_LATER)
                                    .on_click(move |checked: &bool, _, cx| {
                                        let checked = *checked;
                                        let _ = later_page.update(cx, |page, cx| {
                                            page.set_later_only(checked, cx);
                                        });
                                    }),
                            ),
                        )
                        .child(
                            div()
                                .pl_6()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Copies changes to description, category, From and To."),
                        )
                }))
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
        self.scroll_to_today_once(cx);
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
            )
            .child(
                Button::new("open-rename")
                    .label("Rename descriptions…")
                    .on_click(cx.listener(|this, _, window, cx| this.open_rename(window, cx))),
            );
        let search_note = if self.view.filter.text_is_pattern() {
            "Search accepts regular expressions, e.g. ^amazon. Click a column header to sort; click again to reverse."
        } else {
            "The search is not a valid regular expression, so it matches the text as typed."
        };
        v_flex().size_full().gap_2().p_3().child(filters).child(
            panel(format!("Transactions ({shown} of {total})"), cx)
                .flex_1()
                .min_h_0()
                .child(if shown == 0 {
                    // The filter row above keeps its "Clear filters" button.
                    div().child(empty_state(
                        empty::transactions(&self.data),
                        "empty-transactions",
                        cx,
                    ))
                } else {
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(DataTable::new(&self.table).stripe(true).bordered(false))
                })
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(search_note),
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

    /// The page in a window, with no data loaded yet.
    fn open(cx: &mut TestAppContext) -> (Entity<TransactionsPage>, &mut VisualTestContext) {
        cx.update(gpui_kit::init);
        // The edit dialog needs the window's Root, so open it like the app does.
        let (window, page) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| TransactionsPage::new(window, cx))
            })
            .unwrap()
        });
        (page, VisualTestContext::from_window(window, cx).into_mut())
    }

    fn mount(
        cx: &mut TestAppContext,
    ) -> (
        Entity<TransactionsPage>,
        Rc<RefCell<Vec<PageEvent>>>,
        &mut VisualTestContext,
    ) {
        let (page, cx) = open(cx);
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
    fn occurrence_of_a_repeat_gets_the_part_of_note(cx: &mut TestAppContext) {
        let (page, cx) = open(cx);
        let mut snapshot = (*data()).clone();
        snapshot.repeats = vec![crate::fixtures::rent_repeat()];
        snapshot.transactions[0].repeat = Some(snapshot.repeats[0].id);
        page.update_in(cx, |page, window, cx| {
            page.set_data(Rc::new(snapshot), window, cx);
        });
        let notes = page.read_with(cx, |page, _| {
            (
                page.repeat_note(TransactionId(1)),
                page.repeat_note(TransactionId(2)),
            )
        });
        assert_eq!(
            notes,
            (
                Some("Part of the repeat \"Rent\"; saving changes only this one".to_owned()),
                None
            )
        );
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

    /// Edits transaction 3 (a second "Nat Grid" payment) with its To account
    /// changed to "National Grid", with "apply to matching" set to `ticked`.
    fn save_grid_edit(page: &Entity<TransactionsPage>, cx: &mut VisualTestContext, ticked: bool) {
        save_grid_edit_scoped(page, cx, ticked, false);
    }

    /// Like [`save_grid_edit`] with "Only this and later ones" set to `later`.
    fn save_grid_edit_scoped(
        page: &Entity<TransactionsPage>,
        cx: &mut VisualTestContext,
        ticked: bool,
        later: bool,
    ) {
        page.update_in(cx, |page, window, cx| {
            let mut data = (*data()).clone();
            let mut twin = data.transactions[0].clone();
            twin.id = TransactionId(3);
            data.transactions.push(twin);
            for txn in &mut data.transactions {
                if txn.to.name == "Nat Grid" {
                    txn.memo = "NGRID36 BILL PAYMENT".into();
                }
            }
            page.set_data(Rc::new(data), window, cx);
            page.edit(TransactionId(1), window, cx);
            page.set_apply_to_matching(ticked, cx);
            page.set_later_only(later, cx);
            let mut form = EntryForm::from_transaction(&page.data.transactions[0]);
            form.to_account = "National Grid".into();
            page.edit_form.update(cx, |edit, cx| {
                edit.load(form, window, cx);
                edit.submit(window, cx);
            });
        });
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn edit_offers_to_apply_to_matching_transactions(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        save_grid_edit(&page, cx, false);
        page.update_in(cx, |page, window, cx| {
            page.edit(TransactionId(1), window, cx);
        });
        let label = page.read_with(cx, TransactionsPage::apply_label);
        assert_eq!(
            label,
            Some("Also apply to 1 other transaction with this description".into())
        );
    }

    /// Two "Venmo" transactions with different amounts, first one being edited.
    fn venmo_data() -> Rc<Snapshot> {
        let mut data = (*data()).clone();
        for txn in &mut data.transactions {
            txn.memo = "VENMO PAYMENT".into();
        }
        Rc::new(data)
    }

    #[gpui_kit::test]
    fn amounts_do_not_matter_without_a_user_word(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.set_data(venmo_data(), window, cx);
            page.edit(TransactionId(1), window, cx);
        });
        assert!(page.read_with(cx, TransactionsPage::apply_label).is_some());
    }

    #[gpui_kit::test]
    fn a_user_word_makes_the_amount_matter(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.set_data(venmo_data(), window, cx);
            page.set_amount_rule(AmountRule::new(&["Venmo"]), cx);
            page.edit(TransactionId(1), window, cx);
        });
        assert_eq!(page.read_with(cx, TransactionsPage::apply_label), None);
    }

    #[gpui_kit::test]
    fn no_offer_without_matching_transactions(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.edit(TransactionId(2), window, cx);
        });
        assert_eq!(page.read_with(cx, TransactionsPage::apply_label), None);
    }

    #[gpui_kit::test]
    fn unticked_save_updates_one_transaction(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx);
        save_grid_edit(&page, cx, false);
        assert!(matches!(
            events.borrow().as_slice(),
            [PageEvent::Run(Command::UpdateTransaction(
                TransactionId(1),
                _
            ))]
        ));
    }

    #[gpui_kit::test]
    fn ticked_save_copies_the_change_to_matches(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx);
        save_grid_edit(&page, cx, true);
        let bulk = events.borrow().iter().find_map(|event| match event {
            PageEvent::Run(Command::UpdateTransactionWithMatching { bulk, .. }) => {
                Some((**bulk).clone())
            }
            _ => None,
        });
        assert_eq!(
            bulk,
            Some(BulkEdit {
                ids: vec![TransactionId(3)],
                to_account: Some("National Grid".into()),
                ..BulkEdit::default()
            })
        );
    }

    fn saved_scope(events: &Rc<RefCell<Vec<PageEvent>>>) -> Option<BulkScope> {
        events.borrow().iter().find_map(|event| match event {
            PageEvent::Run(Command::UpdateTransactionWithMatching { scope, .. }) => Some(*scope),
            _ => None,
        })
    }

    #[gpui_kit::test]
    fn ticked_save_defaults_to_all_matches(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx);
        save_grid_edit(&page, cx, true);
        assert_eq!(saved_scope(&events), Some(BulkScope::All));
    }

    #[gpui_kit::test]
    fn only_this_and_later_is_sent_with_the_save(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx);
        save_grid_edit_scoped(&page, cx, true, true);
        assert_eq!(saved_scope(&events), Some(BulkScope::ThisAndLater));
    }

    #[gpui_kit::test]
    fn the_label_follows_the_scope_and_a_changed_amount(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        save_grid_edit(&page, cx, false);
        let label = page.update_in(cx, |page, window, cx| {
            page.edit(TransactionId(1), window, cx);
            let mut form = EntryForm::from_transaction(&page.data.transactions[0]);
            form.amount = "99.00".into();
            page.edit_form
                .update(cx, |edit, cx| edit.load(form, window, cx));
            page.set_later_only(true, cx);
            page.apply_label(cx)
        });
        assert!(
            label.is_some_and(|label| label.ends_with("amount included")),
            "the amount is copied under ThisAndLater"
        );
    }

    #[gpui_kit::test]
    fn opening_another_edit_clears_only_this_and_later(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.set_later_only(true, cx);
            page.edit(TransactionId(2), window, cx);
        });
        assert!(!page.read_with(cx, |page, _| page.later_only));
    }

    #[gpui_kit::test]
    fn opening_another_edit_unticks_apply_to_matching(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.set_apply_to_matching(true, cx);
            page.edit(TransactionId(2), window, cx);
        });
        assert!(!page.read_with(cx, |page, _| page.apply_to_matching));
    }

    mod rename_descriptions {
        use super::*;

        fn typed(
            page: &Entity<TransactionsPage>,
            cx: &mut VisualTestContext,
            pattern: &str,
            description: &str,
        ) {
            let (pattern, description) = (pattern.to_owned(), description.to_owned());
            page.update_in(cx, |page, window, cx| {
                page.open_rename(window, cx);
                page.rename_pattern
                    .update(cx, |input, cx| input.replace_all(pattern, window, cx));
                page.rename_description
                    .update(cx, |input, cx| input.replace_all(description, window, cx));
            });
            cx.run_until_parked();
        }

        #[gpui_kit::test]
        fn typing_fills_the_rename(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            typed(&page, cx, "x.*", "Something");
            assert_eq!(
                page.read_with(cx, |page, _| page.rename.clone()),
                DescriptionRename {
                    pattern: "x.*".into(),
                    description: "Something".into()
                }
            );
        }

        #[gpui_kit::test]
        fn submit_emits_the_rename_for_every_match(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx);
            typed(&page, cx, ".*", "Renamed");
            page.update_in(cx, |page, _, cx| page.submit_rename(cx));
            cx.run_until_parked();
            assert!(matches!(
                events.borrow().as_slice(),
                [PageEvent::Run(Command::RenameDescriptions { bulk, .. })] if bulk.ids.len() == 2
            ));
        }

        #[gpui_kit::test]
        fn bad_pattern_is_reported(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx);
            typed(&page, cx, "(", "Renamed");
            page.update_in(cx, |page, _, cx| page.submit_rename(cx));
            cx.run_until_parked();
            assert!(matches!(
                events.borrow().as_slice(),
                [PageEvent::Error(message)] if message.starts_with("The pattern is not valid")
            ));
        }
    }

    /// A sync pushes fresh data while the user is filtering or editing.
    mod sync_mid_edit {
        use super::*;

        fn sync(page: &Entity<TransactionsPage>, cx: &mut VisualTestContext) {
            page.update_in(cx, |page, window, cx| {
                let mut fresh = (*data()).clone();
                let mut added = fresh.transactions[0].clone();
                added.id = TransactionId(50);
                fresh.transactions.push(added);
                page.set_data(Rc::new(fresh), window, cx);
            });
            cx.run_until_parked();
        }

        #[gpui_kit::test]
        fn keeps_the_search_filter(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            page.update_in(cx, |page, window, cx| {
                page.search
                    .update(cx, |input, cx| input.replace_all("wegmans", window, cx));
            });
            cx.run_until_parked();
            sync(&page, cx);
            let state = page.read_with(cx, |page, cx| {
                (page.search.read(cx).value().to_string(), page.row_count(cx))
            });
            assert_eq!(state, ("wegmans".to_owned(), 1));
        }

        #[gpui_kit::test]
        fn keeps_the_sort(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            page.update_in(cx, |page, _, cx| page.toggle_sort(2, cx));
            sync(&page, cx);
            assert_eq!(first_header(&page, cx), "Amount ▲");
        }

        #[gpui_kit::test]
        fn keeps_the_open_edit_and_its_changes(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            let changed = page.update_in(cx, |page, window, cx| {
                page.edit(TransactionId(2), window, cx);
                let mut form = page.edit_form.read(cx).form().clone();
                form.memo = "Half typed".into();
                page.edit_form
                    .update(cx, |edit, cx| edit.load(form.clone(), window, cx));
                form
            });
            sync(&page, cx);
            let state = page.read_with(cx, |page, cx| {
                (page.editing, page.edit_form.read(cx).form().clone())
            });
            assert_eq!(state, (Some(TransactionId(2)), changed));
        }

        #[gpui_kit::test]
        fn edit_dialog_stays_open(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            page.update_in(cx, |page, window, cx| {
                page.edit(TransactionId(2), window, cx);
            });
            cx.run_until_parked();
            sync(&page, cx);
            assert!(cx.update(gpui_kit::component::WindowExt::has_active_dialog));
        }
    }

    #[gpui_kit::test]
    fn regex_search_narrows_the_rows(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.search
                .update(cx, |input, cx| input.replace_all("^weg", window, cx));
        });
        cx.run_until_parked();
        assert_eq!(page.read_with(cx, super::TransactionsPage::row_count), 1);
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

    /// The table scrolls to today the first time it is shown after sign-in.
    mod launch_scroll {
        use chrono::{Days, NaiveDate};

        use super::*;
        use crate::dates::today;

        fn rows(dates: &[NaiveDate]) -> Vec<Transaction> {
            let checking = account(1, "Checking", true);
            let store = account(2, "Store", false);
            (1..)
                .zip(dates)
                .map(|(id, day)| txn(id, *day, 100, &checking, &store))
                .collect()
        }

        fn pick(launch: &mut LaunchScroll, txns: &[Transaction]) -> Option<usize> {
            let shown: Vec<&Transaction> = txns.iter().collect();
            launch.take(&shown, date(2026, 12, 13))
        }

        #[test]
        fn waits_for_data() {
            let txns = rows(&[date(2026, 12, 13)]);
            assert_eq!(pick(&mut LaunchScroll::default(), &txns), None);
        }

        #[test]
        fn first_show_with_data_picks_the_launch_row() {
            let txns = rows(&[date(2026, 12, 20), date(2026, 12, 13), date(2026, 12, 1)]);
            let mut launch = LaunchScroll::default();
            launch.data_loaded();
            assert_eq!(pick(&mut launch, &txns), Some(1));
        }

        #[test]
        fn fires_only_once() {
            let txns = rows(&[date(2026, 12, 20), date(2026, 12, 13)]);
            let mut launch = LaunchScroll::default();
            launch.data_loaded();
            pick(&mut launch, &txns);
            launch.data_loaded();
            assert_eq!(pick(&mut launch, &txns), None);
        }

        #[test]
        fn all_future_rows_stay_at_the_top_and_count_as_shown() {
            let future = rows(&[date(2027, 1, 1)]);
            let mut launch = LaunchScroll::default();
            launch.data_loaded();
            pick(&mut launch, &future);
            let later = rows(&[date(2026, 12, 13)]);
            assert_eq!(pick(&mut launch, &later), None);
        }

        /// 40 future rows above today's (newest first), 60 older below.
        fn long_data() -> Rc<Snapshot> {
            let now = today();
            let dates: Vec<NaiveDate> = (1..=40)
                .map(|n| now.checked_add_days(Days::new(n)).unwrap())
                .chain((0..60).map(|n| now.checked_sub_days(Days::new(n)).unwrap()))
                .collect();
            let mut snapshot = (*data()).clone();
            snapshot.transactions = rows(&dates);
            Rc::new(snapshot)
        }

        fn scroll_y(page: &Entity<TransactionsPage>, cx: &mut VisualTestContext) -> f32 {
            page.read_with(cx, |page, cx| {
                let handle = &page.table.read(cx).vertical_scroll_handle;
                f32::from(handle.0.borrow().base_handle.offset().y)
            })
        }

        fn show_long_data(
            cx: &mut TestAppContext,
        ) -> (Entity<TransactionsPage>, &mut VisualTestContext) {
            let (page, cx) = open(cx);
            page.update_in(cx, |page, window, cx| {
                page.set_data(long_data(), window, cx);
            });
            cx.run_until_parked();
            (page, cx)
        }

        #[gpui_kit::test]
        fn first_render_scrolls_down_to_today(cx: &mut TestAppContext) {
            let (page, cx) = show_long_data(cx);
            assert!(scroll_y(&page, cx) < 0.0);
        }

        #[gpui_kit::test]
        fn a_later_sync_keeps_the_position(cx: &mut TestAppContext) {
            let (page, cx) = show_long_data(cx);
            page.update_in(cx, |page, _, cx| {
                page.table.update(cx, |t, cx| t.scroll_to_row(0, cx));
            });
            cx.run_until_parked();
            page.update_in(cx, |page, window, cx| {
                page.set_data(long_data(), window, cx);
            });
            cx.run_until_parked();
            assert!(scroll_y(&page, cx).abs() < f32::EPSILON);
        }
    }
}
