//! Entry page: New Transaction form | Balances | Today's & Upcoming.

use txn_core::api::RepeatSaved;
use txn_core::empty::{self, EmptyState};
use txn_core::{BalanceCheck, Money, Transaction, format_date, messages, total};
use yew::prelude::*;

use super::widgets::{
    TransactionForm, account_input, empty_row, money_cell, transaction_cells, transaction_header,
};
use super::{Ctx, on_input};
use crate::state::entry::{CheckAction, EntryAction, EntryState, EntrySubmit, apply_check};
use crate::state::status::Status;

/// Props of the Entry page.
#[derive(Properties, Clone, PartialEq)]
pub struct EntryProps {
    /// Shared app context.
    pub ctx: Ctx,
    /// How many days ahead Upcoming Transactions looks (`None`: no limit),
    /// from the user's settings.
    pub upcoming_days: Option<u32>,
}

/// The Entry page.
#[component]
pub fn EntryPage(props: &EntryProps) -> Html {
    let ctx = &props.ctx;
    let state = use_state(|| EntryState::new(ctx.today));
    let check = use_state(BalanceCheck::default);
    let on_check = {
        let check = check.clone();
        Callback::from(move |action: CheckAction| {
            let mut next = (*check).clone();
            apply_check(&mut next, action);
            check.set(next);
        })
    };

    let on_action = {
        let state = state.clone();
        Callback::from(move |action: EntryAction| {
            let mut next = (*state).clone();
            next.apply(action);
            state.set(next);
        })
    };
    let on_save = {
        let state = state.clone();
        let ctx = ctx.clone();
        Callback::from(move |()| {
            let state = state.clone();
            match state.submit_request() {
                Ok(EntrySubmit::One(request)) => {
                    ctx.submit(Ok(request), move |txn: Transaction| {
                        let mut next = (*state).clone();
                        let message = next.saved_message(&txn);
                        next.saved();
                        state.set(next);
                        message
                    });
                }
                Ok(EntrySubmit::Repeat(request)) => {
                    ctx.submit(Ok(request), move |saved: RepeatSaved| {
                        let mut next = (*state).clone();
                        next.saved();
                        state.set(next);
                        messages::repeat_created(&saved.repeat, saved.created)
                    });
                }
                Err(error) => ctx.notify.emit(Status::error(&error)),
            }
        })
    };
    let on_clear = {
        let state = state.clone();
        let today = ctx.today;
        Callback::from(move |()| {
            let mut next = (*state).clone();
            next.clear(today);
            state.set(next);
        })
    };
    let comparison = check.compare(&ctx.data.accounts, &ctx.data.transactions, state.form.date);
    let check_result = match comparison {
        Some(found) => html! {
            <>
                <div class="table-scroll"><table class="sheet">
                    <tr><td>{ "Balance" }</td>{ money_cell(found.balance) }</tr>
                    <tr class="total"><td>{ "Difference" }</td>{ money_cell(found.difference) }</tr>
                </table></div>
                <p class="note">{ found.note() }</p>
            </>
        },
        None => html! {
            <p class="note">
                { format!("Pick an account and type its balance to compare with {}.",
                    format_date(state.form.date)) }
            </p>
        },
    };

    let data = &ctx.data;
    let balances = data.balances_on(ctx.today);
    let lines = balances.rows.first().map(|row| (&row.balances, row.total));
    let on_date = data.transactions_on(state.form.date);
    let later = data.upcoming(ctx.today, props.upcoming_days);

    html! {
        <div class="entry-grid">
            <TransactionForm ctx={ctx.clone()} state={(*state).clone()} {on_action} {on_save}
                on_clear={Some(on_clear)} id_prefix="entry" repeatable=true />
            <div class="stack">
            <section class="panel">
                <h2>{ "Balances" }</h2>
                <div class="table-scroll"><table class="sheet">
                    <tr><th>{ "Account" }</th><th>{ format_date(ctx.today) }</th></tr>
                    if balances.accounts.is_empty() {
                        { empty_row(ctx, 2, empty::tracked_accounts(&ctx.data)) }
                    }
                    if let Some((amounts, sum)) = lines {
                        { for balances.accounts.iter().zip(amounts).map(|(account, balance)| html! {
                            <tr><td>{ account.name.clone() }</td>{ money_cell(*balance) }</tr>
                        }) }
                        <tr class="total"><td>{ "Total" }</td>{ money_cell(sum) }</tr>
                    }
                </table></div>
            </section>
            <section class="panel check">
                <h2>{ "Check Balance" }</h2>
                <div class="check-form">
                    { account_input(ctx, "check-account", &check.account,
                        on_check.reform(CheckAction::Account)) }
                    <input type="text" inputmode="decimal" class="money" placeholder="Balance"
                        value={check.amount.clone()}
                        oninput={on_input(&on_check, CheckAction::Amount)}
                        onblur={on_check.reform(|_: FocusEvent| CheckAction::RoundAmount)} />
                </div>
                { check_result }
            </section>
            </div>
            <div class="stack">
                { listing(ctx, &format!("Today's Transactions ({})", format_date(state.form.date)),
                    &on_date, empty::on_date()) }
                { listing(ctx, &messages::upcoming_heading(props.upcoming_days), &later, empty::upcoming()) }
            </div>
        </div>
    }
}

/// A titled transaction table whose header shows the summed amount.
fn listing(ctx: &Ctx, title: &str, rows: &[&Transaction], nothing: EmptyState) -> Html {
    let sum: Money = total(rows);
    html! {
        <section class="panel">
            <h2>{ title.to_owned() }<span class="sum">{ sum.to_string() }</span></h2>
            <div class="table-scroll"><table class="sheet">
                { transaction_header(0) }
                { for rows.iter().map(|txn| html! { <tr>{ transaction_cells(txn) }</tr> }) }
                if rows.is_empty() {
                    { empty_row(ctx, 6, nothing) }
                }
            </table></div>
        </section>
    }
}
