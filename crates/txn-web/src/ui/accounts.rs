//! Accounts page: account list (tracked/rename) and the per-day balance grid.

use txn_core::{Account, BalanceSheet, format_date, messages};
use yew::prelude::*;

use super::widgets::money_cell;
use super::{PageProps, input_checked, input_value};
use crate::state::accounts::{AccountsState, toggle_tracked_request};

/// The Accounts page.
#[component]
pub fn AccountsPage(props: &PageProps) -> Html {
    let ctx = &props.ctx;
    let state = use_state(AccountsState::default);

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
    let on_rename = {
        let state = state.clone();
        let ctx = ctx.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let (Some(rename), Some(request)) = (state.renaming.clone(), state.rename_request())
            else {
                return;
            };
            let state = state.clone();
            ctx.submit(request, move |account: Account| {
                let mut next = (*state).clone();
                next.cancel_rename();
                state.set(next);
                messages::account_renamed(&rename.original, &account)
            });
        })
    };
    let cancel_rename = {
        let cancel = change(AccountsState::cancel_rename);
        Callback::from(move |_: MouseEvent| cancel())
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

    let account_row = |account: &Account| {
        let renaming = state
            .renaming
            .as_ref()
            .filter(|rename| rename.id == account.id)
            .map(|rename| rename.text.clone());
        let name_cell = match renaming {
            Some(name) => html! {
                <td colspan="2">
                    <form class="inline" onsubmit={on_rename.clone()}>
                        <input type="text" value={name} oninput={on_rename_text.clone()} />
                        <button type="submit" class="primary">{ "Save" }</button>
                        <button type="button" onclick={cancel_rename.clone()}>{ "Cancel" }</button>
                    </form>
                </td>
            },
            None => html! {
                <>
                    <td>{ account.name.clone() }</td>
                    <td class="actions">
                        <button onclick={start_rename(account)}>{ "Rename" }</button>
                    </td>
                </>
            },
        };
        html! {
            <tr>
                <td class="center">
                    <input type="checkbox" checked={account.tracked}
                        onchange={toggle_tracked(account)} />
                </td>
                { name_cell }
            </tr>
        }
    };

    let sheet = BalanceSheet::build(
        &ctx.data.accounts,
        &ctx.data.transactions,
        ctx.today,
        state.show_untracked,
    );
    html! {
        <div class="split">
            <section class="panel">
                <h2>{ "Accounts" }</h2>
                <table class="sheet">
                    <tr><th>{ "Tracked" }</th><th>{ "Name" }</th><th></th></tr>
                    { for ctx.data.accounts.iter().map(account_row) }
                    if ctx.data.accounts.is_empty() {
                        <tr><td colspan="3" class="empty">{ "Accounts appear when first used" }</td></tr>
                    }
                </table>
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
                    </tbody>
                </table>
            </section>
        </div>
    }
}
