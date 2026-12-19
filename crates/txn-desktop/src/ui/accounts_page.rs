//! Accounts page: per-day running balances of every account, plus controls
//! to mark accounts tracked/untracked and rename them. Each account's
//! "Low balance…" button opens a dialog setting the amount Lookahead and
//! Summary warn below ([`LowBalanceForm`]).

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::table::{DataTable, TableState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    AppContext as _, Context, Div, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Subscription, Window, div, px,
};
use txn_core::accounts::{AccountRename, MergePreview, TrackAll, confirm_merge, merge_target};
use txn_core::empty;
use txn_core::lookahead::LowBalanceForm;
use txn_core::messages::{self, capitalise};
use txn_core::{Account, AccountId, BalanceSheet, Snapshot, filter_by_name};

use crate::command::Command;
use crate::dates::today;
use crate::grid::{Align, balance_grid};
use crate::ui::reconcile_dialog::{ReconcileDialog, ReconcileEvent};
use crate::ui::style::{empty_state, field, header_cell, panel, sheet_row, text_cell};
use crate::ui::table::GridDelegate;
use crate::ui::{PageEvent, row_id};

/// Width of each account row's buttons (Rename, Low balance…).
const ACTIONS_WIDTH: f32 = 180.;

/// The Accounts page view.
pub struct AccountsPage {
    data: Rc<Snapshot>,
    show_untracked: bool,
    table: Entity<TableState<GridDelegate>>,
    renaming: Option<AccountId>,
    rename_input: Entity<InputState>,
    filter: Entity<InputState>,
    filter_text: String,
    /// Pattern and new name of the rename-by-pattern dialog.
    pattern_rename: AccountRename,
    rename_pattern: Entity<InputState>,
    rename_name: Entity<InputState>,
    /// Whether the rename-by-pattern dialog is open.
    renaming_by_pattern: bool,
    /// The Reconcile dialog's content, kept across opens.
    reconcile: Entity<ReconcileDialog>,
    /// Whether the Reconcile dialog is open.
    reconciling: bool,
    /// The open low-balance dialog's form (account and typed limit).
    low_balance: Option<LowBalanceForm>,
    /// Why the low-balance dialog's last Save was refused.
    low_balance_error: Option<String>,
    low_balance_input: Entity<InputState>,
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
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter accounts"));
        let rename_pattern = cx.new(|cx| InputState::new(window, cx).placeholder("e.g. Amazon.*"));
        let rename_name = cx.new(|cx| InputState::new(window, cx).placeholder("e.g. Amazon"));
        let reconcile = cx.new(|cx| ReconcileDialog::new(window, cx));
        let low_balance_input = cx.new(|cx| InputState::new(window, cx).placeholder("e.g. 100.00"));
        let subscriptions = vec![
            cx.subscribe_in(
                &low_balance_input,
                window,
                |this, input, event: &InputEvent, _, cx| match event {
                    InputEvent::Change => {
                        if let Some(form) = this.low_balance.as_mut() {
                            form.limit = input.read(cx).value().to_string();
                        }
                    }
                    InputEvent::PressEnter { .. } => this.save_low_balance(cx),
                    InputEvent::Focus | InputEvent::Blur => {}
                },
            ),
            cx.subscribe_in(
                &reconcile,
                window,
                |this, _, event: &ReconcileEvent, window, cx| match event {
                    ReconcileEvent::Finish(command) => {
                        cx.emit(PageEvent::Run(command.clone()));
                    }
                    ReconcileEvent::Cancel => this.close_reconcile(window, cx),
                },
            ),
            cx.subscribe_in(
                &rename_pattern,
                window,
                |this, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.pattern_rename.pattern = input.read(cx).value().to_string();
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(
                &rename_name,
                window,
                |this, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.pattern_rename.name = input.read(cx).value().to_string();
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(
                &rename_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.save_rename(window, cx);
                    }
                },
            ),
            cx.subscribe_in(&filter, window, |this, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.filter_text = input.read(cx).value().to_string();
                    this.refresh_grid(cx);
                }
            }),
        ];
        Self {
            data: Rc::default(),
            show_untracked: false,
            table,
            renaming: None,
            rename_input,
            filter,
            filter_text: String::new(),
            pattern_rename: AccountRename::default(),
            rename_pattern,
            rename_name,
            renaming_by_pattern: false,
            reconcile,
            reconciling: false,
            low_balance: None,
            low_balance_error: None,
            low_balance_input,
            _subscriptions: subscriptions,
        }
    }

    /// Shows freshly loaded data.
    pub fn set_data(&mut self, data: Rc<Snapshot>, _: &mut Window, cx: &mut Context<Self>) {
        self.reconcile
            .update(cx, |dialog, cx| dialog.set_data(Rc::clone(&data), cx));
        self.data = data;
        self.refresh_grid(cx);
    }

    /// Leaves rename mode after a successful rename.
    pub fn command_succeeded(
        &mut self,
        command: &Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let renamed = match command {
            Command::RenameAccount { id, .. } => Some(*id),
            Command::MergeAccounts { from, .. } => Some(from.id),
            _ => None,
        };
        if renamed.is_some() && self.renaming == renamed {
            self.renaming = None;
            cx.notify();
        }
        if matches!(command, Command::Reconcile { .. }) {
            self.close_reconcile(window, cx);
        }
        if matches!(command, Command::SetLowBalanceLimit { .. }) && self.low_balance.is_some() {
            self.low_balance = None;
            window.close_dialog(cx);
        }
        if matches!(command, Command::RenameAccounts(_)) && self.renaming_by_pattern {
            self.renaming_by_pattern = false;
            window.close_dialog(cx);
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

    /// Opens the Reconcile dialog at step 1.
    pub fn open_reconcile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reconciling = true;
        self.reconcile
            .update(cx, |dialog, cx| dialog.open(window, cx));
        let content = self.reconcile.clone();
        let page = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, _| {
            let page = page.clone();
            dialog
                .title(messages::RECONCILE_TITLE)
                .w(px(620.))
                .child(content.clone())
                .on_close(move |_, _, cx| {
                    let _ = page.update(cx, |page, _| page.reconciling = false);
                })
        });
    }

    /// Closes the Reconcile dialog if it is open.
    fn close_reconcile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reconciling {
            self.reconciling = false;
            window.close_dialog(cx);
        }
    }

    /// Opens the low-balance dialog of account `id`, prefilled with its
    /// current limit.
    pub fn open_low_balance(&mut self, id: AccountId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.data.accounts.iter().find(|a| a.id == id) else {
            return;
        };
        let form = LowBalanceForm::new(id, &self.data.low_balance_limits);
        let (name, tracked) = (account.name.clone(), account.tracked);
        self.low_balance_input.update(cx, |input, cx| {
            input.set_value(form.limit.clone(), window, cx);
            input.focus(window, cx);
        });
        self.low_balance = Some(form);
        self.low_balance_error = None;
        let input = self.low_balance_input.clone();
        let page = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let error = page
                .upgrade()
                .and_then(|entity| entity.read(cx).low_balance_error.clone());
            let muted = cx.theme().muted_foreground;
            let danger = cx.theme().danger;
            let on_save = page.clone();
            let on_close = page.clone();
            dialog
                .title(messages::low_balance_title(&name))
                .w(px(460.))
                .child(
                    v_flex()
                        .gap_2()
                        .child(field(messages::LOW_BALANCE_LIMIT_LABEL, Input::new(&input)))
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(messages::LOW_BALANCE_LIMIT_HINT),
                        )
                        .children((!tracked).then(|| {
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(messages::LOW_BALANCE_UNTRACKED)
                        }))
                        .children(error.map(|text| div().text_xs().text_color(danger).child(text)))
                        .child(
                            Button::new("save-low-balance")
                                .primary()
                                .label("Save")
                                .on_click(move |_, _, cx| {
                                    let _ = on_save.update(cx, Self::save_low_balance);
                                }),
                        ),
                )
                .on_close(move |_, _, cx| {
                    let _ = on_close.update(cx, |page, _| page.low_balance = None);
                })
        });
    }

    /// Saves the low-balance dialog: asks the app to set the limit, or
    /// shows why the typed amount was refused.
    pub fn save_low_balance(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.low_balance else {
            return;
        };
        match form.to_change() {
            Ok(change) => {
                self.low_balance_error = None;
                let name = self
                    .data
                    .accounts
                    .iter()
                    .find(|a| a.id == form.account)
                    .map(|a| a.name.clone())
                    .unwrap_or_default();
                cx.emit(PageEvent::Run(Command::SetLowBalanceLimit {
                    id: form.account,
                    name,
                    change,
                }));
            }
            Err(error) => self.low_balance_error = Some(error.to_string()),
        }
        cx.notify();
    }

    /// The open low-balance dialog's form and error, for tests.
    #[cfg(test)]
    fn low_balance_state(&self) -> (Option<&LowBalanceForm>, Option<&str>) {
        (self.low_balance.as_ref(), self.low_balance_error.as_deref())
    }

    /// Opens the dialog renaming every account whose name matches a pattern.
    pub fn open_pattern_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.renaming_by_pattern = true;
        let pattern = self.rename_pattern.clone();
        let name = self.rename_name.clone();
        let page = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let state = page.upgrade().map(|entity| {
                let page = entity.read(cx);
                let rename = &page.pattern_rename;
                let data = &page.data;
                let preview = (!rename.pattern.trim().is_empty())
                    .then(|| rename.preview(&data.accounts, &data.transactions, &data.repeats));
                let ready = rename.plan(&data.accounts).is_ok();
                match preview {
                    None => (None, None, ready),
                    Some(Ok(preview)) => (
                        Some(Ok(preview.note())),
                        Some(rename.confirm(&preview)),
                        ready,
                    ),
                    Some(Err(error)) => (Some(Err(capitalise(&error.to_string()))), None, ready),
                }
            });
            let (note, consequences, ready) = state.unwrap_or((None, None, false));
            let muted = cx.theme().muted_foreground;
            let note = match note {
                None => div().text_xs().text_color(muted).child(
                    "The whole name must match, ignoring case. Matches merge into one account.",
                ),
                Some(Ok(text)) => div().text_xs().child(text),
                Some(Err(text)) => div().text_xs().text_color(cx.theme().danger).child(text),
            };
            let on_save = page.clone();
            let on_close = page.clone();
            dialog
                .title("Rename Accounts")
                .w(px(460.))
                .child(
                    v_flex()
                        .gap_2()
                        .child(field("Pattern (regular expression)", Input::new(&pattern)))
                        .child(field("New name", Input::new(&name)))
                        .child(note)
                        .children(
                            consequences
                                .filter(|_| ready)
                                .map(|text| div().text_sm().child(text)),
                        )
                        .child(
                            Button::new("rename-accounts")
                                .primary()
                                .label("Rename")
                                .disabled(!ready)
                                .on_click(move |_, _, cx| {
                                    let _ = on_save.update(cx, Self::submit_pattern_rename);
                                }),
                        ),
                )
                .on_close(move |_, _, cx| {
                    let _ = on_close.update(cx, |page, _| page.renaming_by_pattern = false);
                })
        });
    }

    /// Asks the app to rename the matching accounts, or reports why it can't.
    pub fn submit_pattern_rename(&mut self, cx: &mut Context<Self>) {
        let event = match self.pattern_rename.plan(&self.data.accounts) {
            Ok(body) => PageEvent::Run(Command::RenameAccounts(body)),
            Err(error) => PageEvent::Error(capitalise(&error.to_string())),
        };
        cx.emit(event);
    }

    /// The accounts the filter lets through.
    fn filtered(&self) -> Vec<&Account> {
        filter_by_name(&self.data.accounts, &self.filter_text)
    }

    /// What the Track all / Untrack all button does to the filtered accounts.
    pub fn track_all(&self) -> Option<TrackAll> {
        TrackAll::for_accounts(&self.filtered())
    }

    /// Asks the app to track (or untrack) every filtered account.
    pub fn apply_track_all(&mut self, cx: &mut Context<Self>) {
        if let Some(change) = self.track_all() {
            cx.emit(PageEvent::Run(Command::SetAccountsTracked(change)));
        }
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

    /// Asks the app to rename the account being edited, or, when another
    /// account already has the new name, asks whether to merge into it.
    pub fn save_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self
            .renaming
            .and_then(|id| self.data.accounts.iter().find(|a| a.id == id))
        else {
            return;
        };
        let name = self.rename_input.read(cx).value().trim().to_owned();
        if let Some(into) = merge_target(&self.data.accounts, account.id, &name) {
            let preview = MergePreview::new(
                &self.data.transactions,
                &self.data.repeats,
                account.id,
                into.id,
            );
            let description = confirm_merge(account, into, preview);
            let (from, into) = (account.clone(), into.clone());
            let page = cx.entity().downgrade();
            window.open_alert_dialog(cx, move |alert, _, _| {
                let page = page.clone();
                let (from, into) = (from.clone(), into.clone());
                alert
                    .title("Merge accounts")
                    .description(description.clone())
                    .show_cancel(true)
                    .ok_text("Merge")
                    .on_ok(move |_, _, cx| {
                        let (from, into) = (from.clone(), into.clone());
                        page.update(cx, |_, cx| Self::confirm_merge(from, into, cx))
                            .is_ok()
                    })
            });
            return;
        }
        let command = Command::RenameAccount {
            id: account.id,
            old_name: account.name.clone(),
            name,
        };
        cx.emit(PageEvent::Run(command));
    }

    /// Asks the app to merge `from` into `into` (after the user confirmed).
    pub fn confirm_merge(from: Account, into: Account, cx: &mut Context<Self>) {
        cx.emit(PageEvent::Run(Command::MergeAccounts { from, into }));
    }

    fn refresh_grid(&mut self, cx: &mut Context<Self>) {
        let accounts: Vec<Account> = self.filtered().into_iter().cloned().collect();
        let sheet = BalanceSheet::build(
            &accounts,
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
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.save_rename(window, cx)),
                                ),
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
                h_flex()
                    .w(px(ACTIONS_WIDTH))
                    .gap_1()
                    .px_1()
                    .child(
                        Button::new(row_id("rename-account", id))
                            .label("Rename")
                            .xsmall()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.start_rename(id, window, cx);
                            })),
                    )
                    .child(
                        Button::new(row_id("low-balance", id))
                            .label(messages::LOW_BALANCE_BUTTON)
                            .xsmall()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_low_balance(id, window, cx);
                            })),
                    ),
            )
    }
    /// Filter box, Rename… and Track all / Untrack all above the account list.
    fn render_tools(&self, cx: &mut Context<Self>) -> Div {
        let track_all = self.track_all();
        h_flex()
            .gap_2()
            .p_2()
            .child(
                div()
                    .flex_1()
                    .child(Input::new(&self.filter).cleanable(true).small()),
            )
            .child(
                Button::new("rename-by-pattern")
                    .label("Rename…")
                    .small()
                    .tooltip("Rename every account whose name matches a pattern")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_pattern_rename(window, cx);
                    })),
            )
            .child(
                Button::new("reconcile")
                    .label(messages::RECONCILE_BUTTON)
                    .small()
                    .tooltip("Check an account against a statement")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_reconcile(window, cx);
                    })),
            )
            .children(track_all.map(|change| {
                Button::new("track-all")
                    .label(format!("{} ({})", change.label(), change.ids.len()))
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| this.apply_track_all(cx)))
            }))
    }
}

impl Render for AccountsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let data = Rc::clone(&self.data);
        let rows: Vec<Div> = filter_by_name(&data.accounts, &self.filter_text)
            .into_iter()
            .map(|account| self.render_account_row(account, cx))
            .collect();
        let accounts_body = if rows.is_empty() {
            v_flex().child(empty_state(empty::accounts(&data), "empty-accounts", cx))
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
                                div().child(empty_state(empty::balances_by_day(&data), "empty-balances", cx))
                            }),
                    )
                    .child(
                        panel("Accounts", cx)
                            .w(px(500.))
                            .max_h_full()
                            .child(self.render_tools(cx))
                            .child(
                                sheet_row(cx)
                                    .child(header_cell("Account", None, Align::Left, cx))
                                    .child(header_cell("Tracked", Some(80.), Align::Left, cx))
                                    .child(header_cell("", Some(ACTIONS_WIDTH), Align::Left, cx)),
                            )
                            .child(
                                div()
                                    .id("account-rows")
                                    .flex_1()
                                    .min_h_0()
                                    .child(accounts_body)
                                    .overflow_y_scrollbar(),
                            )
                            .child(
                                div()
                                    .p_2()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(
                                        "Renaming an account to another account's name merges them.",
                                    ),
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
    fn finishing_the_reconcile_dialog_runs_its_command(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx);
        let command = Command::Reconcile {
            account: account(1, "Checking", true),
            request: txn_core::api::ReconcileRequest {
                statement_date: date(2026, 11, 30),
                balance: txn_core::Money::from_cents(100),
                transactions: vec![txn_core::TransactionId(1)],
            },
        };
        let dialog = page.read_with(cx, |page, _| page.reconcile.clone());
        dialog.update(cx, |_, cx| cx.emit(ReconcileEvent::Finish(command.clone())));
        cx.run_until_parked();
        assert_eq!(events.borrow().as_slice(), [PageEvent::Run(command)]);
    }

    mod low_balance {
        use super::*;
        use txn_core::api::LowBalanceChange;
        use txn_core::{LowBalanceLimit, Money};

        /// The page in a real window (dialogs need its Root), with a $100
        /// limit on Checking, and its events.
        fn open(
            cx: &mut TestAppContext,
        ) -> (
            Entity<AccountsPage>,
            Rc<RefCell<Vec<PageEvent>>>,
            &mut VisualTestContext,
        ) {
            cx.update(gpui_kit::init);
            let (window, page) = cx.update(|cx| {
                gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| AccountsPage::new(window, cx))
                })
                .unwrap()
            });
            let cx = VisualTestContext::from_window(window, cx).into_mut();
            let data = Rc::new(Snapshot {
                accounts: vec![account(1, "Checking", true)],
                low_balance_limits: vec![LowBalanceLimit {
                    account: AccountId(1),
                    limit: Money::from_cents(10_000),
                }],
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
            page.update_in(cx, |page, window, cx| {
                page.open_low_balance(AccountId(1), window, cx);
            });
            (page, events, cx)
        }

        fn type_limit(page: &Entity<AccountsPage>, cx: &mut VisualTestContext, text: &str) {
            page.update_in(cx, |page, _, cx| {
                if let Some(form) = page.low_balance.as_mut() {
                    form.limit = text.to_owned();
                }
                page.save_low_balance(cx);
            });
            cx.run_until_parked();
        }

        #[gpui_kit::test]
        fn opens_prefilled_with_the_current_limit(cx: &mut TestAppContext) {
            let (page, _, cx) = open(cx);
            let limit = page.read_with(cx, |page, _| {
                page.low_balance_state().0.map(|f| f.limit.clone())
            });
            assert_eq!(limit.as_deref(), Some("100.00"));
        }

        #[gpui_kit::test]
        fn saving_runs_the_command(cx: &mut TestAppContext) {
            let (page, events, cx) = open(cx);
            type_limit(&page, cx, "50");
            assert_eq!(
                events.borrow().as_slice(),
                [PageEvent::Run(Command::SetLowBalanceLimit {
                    id: AccountId(1),
                    name: "Checking".into(),
                    change: LowBalanceChange {
                        limit: Some(Money::from_cents(5_000)),
                    },
                })]
            );
        }

        #[gpui_kit::test]
        fn a_bad_amount_stays_with_its_error(cx: &mut TestAppContext) {
            let (page, events, cx) = open(cx);
            type_limit(&page, cx, "lots");
            let error = page.read_with(cx, |page, _| page.low_balance_state().1.map(str::to_owned));
            assert_eq!(
                (error.as_deref(), events.borrow().len()),
                (Some(messages::LOW_BALANCE_BAD_AMOUNT), 0)
            );
        }

        #[gpui_kit::test]
        fn success_closes_the_dialog(cx: &mut TestAppContext) {
            let (page, _, cx) = open(cx);
            let command = Command::SetLowBalanceLimit {
                id: AccountId(1),
                name: "Checking".into(),
                change: LowBalanceChange { limit: None },
            };
            page.update_in(cx, |page, window, cx| {
                page.command_succeeded(&command, window, cx);
            });
            assert!(page.read_with(cx, |page, _| page.low_balance_state().0.is_none()));
        }
    }

    #[gpui_kit::test]
    fn opening_reconcile_marks_it_open_and_success_closes_it(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        // Dialogs need the window's Root, so open the window like the app does.
        let (window, page) = cx.update(|cx| {
            gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AccountsPage::new(window, cx))
            })
            .unwrap()
        });
        let cx = VisualTestContext::from_window(window, cx).into_mut();
        page.update_in(cx, AccountsPage::open_reconcile);
        let opened = page.read_with(cx, |page, _| page.reconciling);
        let command = Command::Reconcile {
            account: account(1, "Checking", true),
            request: txn_core::api::ReconcileRequest {
                statement_date: date(2026, 11, 30),
                balance: txn_core::Money::ZERO,
                transactions: Vec::new(),
            },
        };
        page.update_in(cx, |page, window, cx| {
            page.command_succeeded(&command, window, cx);
        });
        let still_open = page.read_with(cx, |page, _| page.reconciling);
        assert_eq!((opened, still_open), (true, false));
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

    mod filter_and_tools {
        use txn_core::accounts::RenameAccounts;

        use super::*;

        #[gpui_kit::test]
        fn pattern_rename_emits_the_matching_accounts(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx);
            page.update_in(cx, |page, window, cx| {
                page.rename_pattern
                    .update(cx, |input, cx| input.replace_all(".*i.*", window, cx));
                page.rename_name
                    .update(cx, |input, cx| input.replace_all("Merged", window, cx));
            });
            cx.run_until_parked();
            page.update_in(cx, |page, _, cx| page.submit_pattern_rename(cx));
            cx.run_until_parked();
            assert_eq!(
                events.borrow().as_slice(),
                [PageEvent::Run(Command::RenameAccounts(RenameAccounts {
                    ids: vec![AccountId(1), AccountId(2)],
                    name: "Merged".into()
                }))]
            );
        }

        #[gpui_kit::test]
        fn pattern_rename_without_matches_is_reported(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx);
            page.update_in(cx, |page, window, cx| {
                page.rename_pattern
                    .update(cx, |input, cx| input.replace_all("zzz", window, cx));
                page.rename_name
                    .update(cx, |input, cx| input.replace_all("x", window, cx));
            });
            cx.run_until_parked();
            page.update_in(cx, |page, _, cx| page.submit_pattern_rename(cx));
            cx.run_until_parked();
            assert_eq!(
                events.borrow().as_slice(),
                [PageEvent::Error(
                    "No account name matches the pattern".into()
                )]
            );
        }

        fn filtered(page: &Entity<AccountsPage>, cx: &mut VisualTestContext, text: &str) {
            let text = text.to_owned();
            page.update_in(cx, |page, window, cx| {
                page.filter
                    .update(cx, |input, cx| input.replace_all(text, window, cx));
            });
            cx.run_until_parked();
        }

        #[gpui_kit::test]
        fn filter_limits_the_grid(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            page.update_in(cx, |page, _, cx| page.set_show_untracked(true, cx));
            filtered(&page, cx, "grid");
            let columns = page.read_with(cx, super::super::AccountsPage::grid_columns);
            assert_eq!(columns, ["Date", "Nat Grid", "Total"]);
        }

        #[gpui_kit::test]
        fn track_all_tracks_the_untracked_filtered_accounts(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx);
            page.update_in(cx, |page, _, cx| page.apply_track_all(cx));
            cx.run_until_parked();
            assert_eq!(
                events.borrow().as_slice(),
                [PageEvent::Run(Command::SetAccountsTracked(TrackAll {
                    ids: vec![AccountId(2)],
                    tracked: true
                }))]
            );
        }

        #[gpui_kit::test]
        fn untrack_all_when_every_filtered_account_is_tracked(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            filtered(&page, cx, "check");
            let label = page.read_with(cx, |page, _| page.track_all().map(|t| t.label()));
            assert_eq!(label, Some("Untrack all"));
        }

        #[gpui_kit::test]
        fn confirmed_merge_emits_merge(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx);
            let (from, into) = (account(2, "Nat Grid", false), account(1, "Checking", true));
            page.update_in(cx, |_, _, cx| {
                AccountsPage::confirm_merge(from.clone(), into.clone(), cx);
            });
            cx.run_until_parked();
            assert_eq!(
                events.borrow().as_slice(),
                [PageEvent::Run(Command::MergeAccounts { from, into })]
            );
        }
    }

    #[gpui_kit::test]
    fn rename_emits_old_and_trimmed_new_name(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.start_rename(AccountId(1), window, cx);
            page.rename_input
                .update(cx, |input, cx| input.set_value("Ally ", window, cx));
            page.save_rename(window, cx);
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
