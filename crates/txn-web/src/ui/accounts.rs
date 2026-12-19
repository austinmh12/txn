//! Accounts page: account list (tracked/rename) and the per-day balance grid.

use txn_core::accounts::{self, AccountMerge, AccountsRenamed};
use txn_core::api::{LowBalanceSaved, TrackedResponse};
use txn_core::empty;
use txn_core::{Account, BalanceSheet, format_date, messages};
use yew::prelude::*;

use super::reconcile::ReconcileModal;
use super::widgets::{Modal, empty_row, money_cell, rename_modal};
use super::{PageProps, confirm, input_checked, input_value, on_input};
use crate::state::accounts::{AccountsState, PatternAction, RenamePlan, toggle_tracked_request};
use crate::state::api::ApiRequest;
use crate::state::low_balance::LowBalanceDialog;
use crate::state::status::Status;

/// The Accounts page.
#[component]
pub fn AccountsPage(props: &PageProps) -> Html {
    let ctx = &props.ctx;
    let state = use_state(AccountsState::default);
    let reconciling = use_state(|| false);
    let open_reconcile = {
        let reconciling = reconciling.clone();
        Callback::from(move |_: MouseEvent| reconciling.set(true))
    };
    let close_reconcile = {
        let reconciling = reconciling.clone();
        Callback::from(move |()| reconciling.set(false))
    };

    let low_balance = use_state(|| None::<LowBalanceDialog>);
    let start_low_balance = |account: &Account| {
        let low_balance = low_balance.clone();
        let account = account.clone();
        let data = ctx.data.clone();
        Callback::from(move |_: MouseEvent| {
            low_balance.set(Some(LowBalanceDialog::open(&account, &data)));
        })
    };
    let close_low_balance = {
        let low_balance = low_balance.clone();
        Callback::from(move |()| low_balance.set(None))
    };
    let on_low_balance_limit = {
        let low_balance = low_balance.clone();
        Callback::from(move |event: InputEvent| {
            let mut next = (*low_balance).clone();
            if let Some(dialog) = &mut next {
                dialog.set_limit(input_value(&event));
            }
            low_balance.set(next);
        })
    };
    let on_low_balance_save = {
        let low_balance = low_balance.clone();
        let ctx = ctx.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let Some(dialog) = &*low_balance else {
                return;
            };
            match dialog.save() {
                Ok(call) => {
                    let low_balance = low_balance.clone();
                    ctx.submit(Ok(call.request), move |_: LowBalanceSaved| {
                        low_balance.set(None);
                        call.message
                    });
                }
                Err(error) => {
                    let mut next = dialog.clone();
                    next.refuse(&error);
                    low_balance.set(Some(next));
                }
            }
        })
    };
    let low_balance_dialog = low_balance.as_ref().map(|dialog| {
        let title = dialog.title();
        html! {
            <Modal label={title.clone()} on_close={close_low_balance.clone()}>
                <form class="panel" onsubmit={on_low_balance_save.clone()}>
                    <h2>{ title }</h2>
                    <table class="form">
                        <tr>
                            <th>{ messages::LOW_BALANCE_LIMIT_LABEL }</th>
                            <td>
                                <input type="text" class="money" inputmode="decimal"
                                    aria-label={messages::LOW_BALANCE_LIMIT_LABEL}
                                    value={dialog.form.limit.clone()}
                                    oninput={on_low_balance_limit.clone()} />
                                <p class="note">{ messages::LOW_BALANCE_LIMIT_HINT }</p>
                                if let Some(note) = dialog.note() {
                                    <p class="note">{ note }</p>
                                }
                            </td>
                        </tr>
                    </table>
                    if let Some(error) = &dialog.error {
                        <p class="note error" role="alert">{ error.clone() }</p>
                    }
                    <div class="buttons">
                        <button type="submit" class="primary">{ "Save" }</button>
                        <button type="button" onclick={close_low_balance.reform(|_: MouseEvent| ())}>
                            { "Cancel" }
                        </button>
                    </div>
                </form>
            </Modal>
        }
    });

    let change = |apply: fn(&mut AccountsState)| {
        let state = state.clone();
        move || {
            let mut next = (*state).clone();
            apply(&mut next);
            state.set(next);
        }
    };
    let on_show_untracked = {
        let state = state.clone();
        Callback::from(move |event: Event| {
            let mut next = (*state).clone();
            next.show_untracked = input_checked(&event);
            state.set(next);
        })
    };
    let on_rename_text = {
        let state = state.clone();
        Callback::from(move |event: InputEvent| {
            let mut next = (*state).clone();
            next.set_rename_text(input_value(&event));
            state.set(next);
        })
    };
    let on_filter = {
        let state = state.clone();
        Callback::from(move |event: InputEvent| {
            let mut next = (*state).clone();
            next.filter = input_value(&event);
            state.set(next);
        })
    };
    let on_pattern = {
        let state = state.clone();
        Callback::from(move |action: PatternAction| {
            let mut next = (*state).clone();
            next.apply_pattern(action);
            state.set(next);
        })
    };
    let on_pattern_submit = {
        let state = state.clone();
        let ctx = ctx.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            match state.pattern_request(&ctx.data) {
                Ok((request, question)) => {
                    if !confirm(&question) {
                        return;
                    }
                    let state = state.clone();
                    ctx.submit(request, move |result: AccountsRenamed| {
                        let mut next = (*state).clone();
                        next.pattern_rename = None;
                        state.set(next);
                        messages::with_undo_hint(&accounts::accounts_renamed(&result))
                    });
                }
                Err(message) => ctx.notify.emit(Status::error(&message)),
            }
        })
    };
    let pattern_panel = state.pattern_rename.as_ref().map(|rename| {
        let note = match state.pattern_note(&ctx.data) {
            None => html! {
                <p class="note">{ "The whole name must match, ignoring case. Matches merge into one account." }</p>
            },
            Some(Ok(text)) => html! { <p class="note">{ text }</p> },
            Some(Err(text)) => html! { <p class="note error">{ text }</p> },
        };
        let close = on_pattern.reform(|()| PatternAction::Toggle);
        html! {
            <Modal label="Rename Accounts" on_close={close.clone()}>
            <form class="panel rename-panel" onsubmit={on_pattern_submit.clone()}>
                <h2>{ "Rename Accounts" }</h2>
                <div class="rename-row">
                    <label>
                        <span>{ "Pattern (regular expression)" }</span>
                        <input type="text" placeholder="e.g. Amazon.*" value={rename.pattern.clone()}
                            oninput={on_input(&on_pattern, PatternAction::Pattern)} />
                    </label>
                    <label>
                        <span>{ "New name" }</span>
                        <input type="text" placeholder="e.g. Amazon" value={rename.name.clone()}
                            oninput={on_input(&on_pattern, PatternAction::Name)} />
                    </label>
                </div>
                { note }
                <div class="buttons">
                    <button type="submit" class="primary">{ "Rename" }</button>
                    <button type="button" onclick={close.reform(|_: MouseEvent| ())}>{ "Cancel" }</button>
                </div>
            </form>
            </Modal>
        }
    });
    let on_track_all = {
        let state = state.clone();
        let ctx = ctx.clone();
        Callback::from(move |_: MouseEvent| {
            let Some(change) = state.track_all(&ctx.data.accounts) else {
                return;
            };
            let tracked = change.tracked;
            ctx.submit(
                ApiRequest::track_accounts(&change).map_err(Into::into),
                move |response: TrackedResponse| {
                    accounts::tracking_changed(
                        usize::try_from(response.changed).unwrap_or(usize::MAX),
                        tracked,
                    )
                },
            );
        })
    };
    let on_rename = {
        let state = state.clone();
        let ctx = ctx.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let (Some(rename), Some(plan)) = (state.renaming.clone(), state.rename_plan(&ctx.data))
            else {
                return;
            };
            let state = state.clone();
            let done = move || {
                let mut next = (*state).clone();
                next.cancel_rename();
                state.set(next);
            };
            match plan {
                RenamePlan::Rename(request) => ctx.submit(request, move |account: Account| {
                    done();
                    messages::account_renamed(&rename.original, &account)
                }),
                RenamePlan::Merge {
                    request,
                    question,
                    old_name,
                } => {
                    if confirm(&question) {
                        ctx.submit(request, move |merge: AccountMerge| {
                            done();
                            messages::with_undo_hint(&accounts::merged(&old_name, &merge))
                        });
                    }
                }
            }
        })
    };
    let cancel_rename = {
        let cancel = change(AccountsState::cancel_rename);
        Callback::from(move |()| cancel())
    };
    let start_rename = |account: &Account| {
        let state = state.clone();
        let account = account.clone();
        Callback::from(move |_: MouseEvent| {
            let mut next = (*state).clone();
            next.start_rename(&account);
            state.set(next);
        })
    };
    let toggle_tracked = |account: &Account| {
        let ctx = ctx.clone();
        let account = account.clone();
        Callback::from(move |_: Event| {
            ctx.submit(toggle_tracked_request(&account), |updated: Account| {
                messages::account_tracking_changed(&updated)
            });
        })
    };

    let renaming_id = state.renaming.as_ref().map(|rename| rename.id);
    let account_row = |account: &Account| {
        html! {
            <tr class={classes!((renaming_id == Some(account.id)).then_some("selected"))}>
                <td class="center">
                    <input type="checkbox" checked={account.tracked}
                        onchange={toggle_tracked(account)} />
                </td>
                <td>{ account.name.clone() }</td>
                <td class="actions">
                    <button onclick={start_rename(account)}>{ "Rename" }</button>
                    <button onclick={start_low_balance(account)}>{ messages::LOW_BALANCE_BUTTON }</button>
                </td>
            </tr>
        }
    };
    let rename_dialog = state.renaming.as_ref().map(|rename| {
        rename_modal(
            "Rename Account",
            rename,
            on_rename_text.clone(),
            on_rename.clone(),
            &cancel_rename,
            Some("Renaming an account to another account's name merges them."),
        )
    });

    let shown = state.filtered(&ctx.data.accounts);
    let shown_accounts: Vec<Account> = shown.iter().map(|a| (*a).clone()).collect();
    let track_all = state.track_all(&ctx.data.accounts);
    let sheet = BalanceSheet::build(
        &shown_accounts,
        &ctx.data.transactions,
        ctx.today,
        state.show_untracked,
    );
    html! {
        <div class="split">
            <section class="panel">
                <h2>{ "Accounts" }</h2>
                <div class="list-tools">
                    <input type="search" class="list-filter" placeholder="Filter accounts"
                        value={state.filter.clone()} oninput={on_filter} />
                    <button onclick={on_pattern.reform(|_: MouseEvent| PatternAction::Toggle)}>
                        { "Rename…" }
                    </button>
                    <button onclick={open_reconcile}>{ messages::RECONCILE_BUTTON }</button>
                    if let Some(change) = &track_all {
                        <button onclick={on_track_all}>
                            { format!("{} ({})", change.label(), change.ids.len()) }
                        </button>
                    }
                </div>
                { for pattern_panel }
                if *reconciling {
                    <ReconcileModal ctx={ctx.clone()} on_close={close_reconcile} />
                }
                <div class="table-scroll"><table class="sheet">
                    <tr><th>{ "Tracked" }</th><th>{ "Name" }</th><th></th></tr>
                    { for shown.iter().copied().map(account_row) }
                    if shown.is_empty() {
                        { empty_row(ctx, 3, empty::accounts(&ctx.data)) }
                    }
                </table></div>
                <p class="note">{ "Renaming an account to another account's name merges them." }</p>
                { for rename_dialog }
                { for low_balance_dialog }
            </section>
            <section class="panel grow scroll">
                <h2>
                    { "Balances" }
                    <label class="toggle">
                        <input type="checkbox" checked={state.show_untracked}
                            onchange={on_show_untracked} />
                        { " Show untracked accounts" }
                    </label>
                </h2>
                <table class="sheet grid">
                    <thead>
                        <tr>
                            <th>{ "Date" }</th>
                            { for sheet.accounts.iter().map(|a| html! {
                                <th class={classes!((!a.tracked).then_some("untracked"))}>
                                    { a.name.clone() }
                                </th>
                            }) }
                            <th>{ "Total" }</th>
                        </tr>
                    </thead>
                    <tbody>
                        { for sheet.rows.iter().map(|row| html! {
                            <tr class={classes!((row.date == ctx.today).then_some("today"))}>
                                <td>{ format_date(row.date) }</td>
                                { for row.balances.iter().map(|b| money_cell(*b)) }
                                { money_cell(row.total) }
                            </tr>
                        }) }
                        if sheet.rows.is_empty() {
                            { empty_row(ctx, sheet.accounts.len() + 2, empty::balances_by_day(&ctx.data)) }
                        }
                    </tbody>
                </table>
            </section>
        </div>
    }
}
