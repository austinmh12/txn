//! Entry page: New Transaction form | Balances | Today's & Upcoming.

use txn_core::{Money, Transaction, format_date, total};
use yew::prelude::*;

use super::PageProps;
use super::widgets::{TransactionForm, money_cell, transaction_cells, transaction_header};
use crate::state::entry::{EntryAction, EntryState};

/// The Entry page.
#[component]
pub fn EntryPage(props: &PageProps) -> Html {
    let ctx = &props.ctx;
    let state = use_state(|| EntryState::new(ctx.today));

    let on_action = {
        let state = state.clone();
        let data = ctx.data.clone();
        Callback::from(move |action: EntryAction| {
            let mut next = (*state).clone();
            next.apply(action, &data.bills);
            state.set(next);
        })
    };
    let on_save = {
        let state = state.clone();
        let ctx = ctx.clone();
        Callback::from(move |()| {
            let Some(other) = ctx.fallback_category() else {
                return;
            };
            let state = state.clone();
            ctx.submit(state.save_request(other), move |txn: Transaction| {
                let mut next = (*state).clone();
                let message = next.saved_message(&txn);
                next.saved();
                state.set(next);
                message
            });
        })
    };

    let data = &ctx.data;
    let balances = data.balances_on(ctx.today);
    let lines = balances.rows.first().map(|row| (&row.balances, row.total));
    let on_date = data.transactions_on(state.form.date);
    let later = data.upcoming(ctx.today);

    html! {
        <div class="entry-grid">
            <TransactionForm ctx={ctx.clone()} state={(*state).clone()} {on_action} {on_save}
                id_prefix="entry" />
            <section class="panel">
                <h2>{ "Balances" }</h2>
                <table class="sheet">
                    <tr><th>{ "Account" }</th><th>{ format_date(ctx.today) }</th></tr>
                    if let Some((amounts, sum)) = lines {
                        { for balances.accounts.iter().zip(amounts).map(|(account, balance)| html! {
                            <tr><td>{ account.name.clone() }</td>{ money_cell(*balance) }</tr>
                        }) }
                        <tr class="total"><td>{ "Total" }</td>{ money_cell(sum) }</tr>
                    }
                </table>
            </section>
            <div class="stack">
                { listing(&format!("Today's Transactions ({})", format_date(state.form.date)), &on_date) }
                { listing("Upcoming Transactions", &later) }
            </div>
        </div>
    }
}

/// A titled transaction table whose header shows the summed amount.
fn listing(title: &str, rows: &[&Transaction]) -> Html {
    let sum: Money = total(rows);
    html! {
        <section class="panel">
            <h2>{ title.to_owned() }<span class="sum">{ sum.to_string() }</span></h2>
            <table class="sheet">
                { transaction_header(0) }
                { for rows.iter().map(|txn| html! { <tr>{ transaction_cells(txn) }</tr> }) }
                if rows.is_empty() {
                    <tr><td colspan="6" class="empty">{ "None" }</td></tr>
                }
            </table>
        </section>
    }
}
