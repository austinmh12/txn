//! The Accounts page's Reconcile dialog: statement details, then a ticking
//! list with a live difference.

use txn_core::api::ReconcileResponse;
use txn_core::{Reconcile, format_date, messages};
use yew::prelude::*;

use super::widgets::{Modal, money_cell, tracked_account_input};
use super::{Ctx, on_input};
use crate::state::reconcile::{ReconcileAction, ReconcileDialog, Step};

/// Props of [`ReconcileModal`].
#[derive(Properties, PartialEq)]
pub struct ReconcileModalProps {
    /// Shared app context.
    pub ctx: Ctx,
    /// Cancel, Esc or a finished reconcile.
    pub on_close: Callback<()>,
}

/// Step 1: account, statement date and balance.
fn setup(
    ctx: &Ctx,
    dialog: &ReconcileDialog,
    send: &Callback<ReconcileAction>,
    on_close: &Callback<()>,
) -> Html {
    let onsubmit = send.reform(|event: SubmitEvent| {
        event.prevent_default();
        ReconcileAction::Continue
    });
    let form = &dialog.form;
    let last = dialog.last_reconciled(&ctx.data);
    html! {
        <form class="panel" {onsubmit}>
            <h2>{ ReconcileDialog::title() }</h2>
            <table class="form">
                <tr>
                    <th>{ messages::RECONCILE_ACCOUNT_LABEL }</th>
                    <td>{ tracked_account_input(ctx, "reconcile-account", &form.account,
                        send.reform(ReconcileAction::Account)) }</td>
                </tr>
                <tr>
                    <th>{ messages::STATEMENT_DATE_LABEL }</th>
                    <td><input type="text" placeholder="MM/DD/YYYY" value={form.statement_date.clone()}
                        oninput={on_input(send, ReconcileAction::Date)} /></td>
                </tr>
                <tr>
                    <th>{ messages::STATEMENT_BALANCE_LABEL }</th>
                    <td><input type="text" inputmode="text" class="money"
                        value={form.statement_balance.clone()}
                        oninput={on_input(send, ReconcileAction::Balance)} /></td>
                </tr>
            </table>
            if let Some(last) = last {
                <p class="note">{ last }</p>
            }
            <p class="note">{ messages::RECONCILE_SIGN_HINT }</p>
            if let Some(error) = &dialog.error {
                <p class="note error">{ error.clone() }</p>
            }
            <div class="buttons">
                <button type="submit" class="primary">{ "Continue" }</button>
                <button type="button" onclick={on_close.reform(|_: MouseEvent| ())}>{ "Cancel" }</button>
            </div>
        </form>
    }
}

/// Step 2: the ticking list, footer and Finish.
fn ticking(
    reconcile: &Reconcile,
    send: &Callback<ReconcileAction>,
    on_finish: &Callback<()>,
    on_close: &Callback<()>,
) -> Html {
    let rows = reconcile.rows().iter().map(|row| {
        let id = row.id;
        let onchange = send.reform(move |_: Event| ReconcileAction::Toggle(id));
        html! {
            <tr>
                <td class="center">
                    <input type="checkbox" checked={reconcile.is_ticked(id)} {onchange}
                        aria-label={format!("Clear {}", row.memo)} />
                </td>
                <td>{ format_date(row.date) }</td>
                <td>{ row.memo.clone() }</td>
                <td>{ row.other_account.clone() }</td>
                { money_cell(row.amount) }
            </tr>
        }
    });
    let hint = reconcile
        .finish_hint()
        .map(|hint| html! { <span class="hint">{ hint }</span> });
    html! {
        <div class="panel reconcile">
            <h2>{ format!("{} {}", ReconcileDialog::title(), reconcile.account().name) }</h2>
            <div class="buttons">
                <button type="button" onclick={send.reform(|_: MouseEvent| ReconcileAction::TickAll)}>
                    { messages::TICK_ALL }
                </button>
                <button type="button" onclick={send.reform(|_: MouseEvent| ReconcileAction::UntickAll)}>
                    { messages::UNTICK_ALL }
                </button>
            </div>
            <div class="table-scroll reconcile-list"><table class="sheet">
                <tr>
                    <th></th><th>{ "Date" }</th><th>{ "Description" }</th>
                    <th>{ "Account" }</th><th>{ "Amount" }</th>
                </tr>
                { for rows }
            </table></div>
            if let Some(note) = reconcile.empty_note() {
                <p class="note">{ note }</p>
            }
            <p class="reconcile-footer">{ reconcile.footer() }</p>
            <div class="buttons">
                <button type="button" class="primary" disabled={!reconcile.can_finish()}
                    onclick={on_finish.reform(|_: MouseEvent| ())}>
                    { messages::RECONCILE_FINISH }
                </button>
                <button type="button" onclick={send.reform(|_: MouseEvent| ReconcileAction::Back)}>
                    { "Back" }
                </button>
                <button type="button" onclick={on_close.reform(|_: MouseEvent| ())}>{ "Cancel" }</button>
                { for hint }
            </div>
        </div>
    }
}

/// The Reconcile dialog; mount it to open, unmount to close.
#[component]
pub fn ReconcileModal(props: &ReconcileModalProps) -> Html {
    let ctx = &props.ctx;
    let today = ctx.today;
    let dialog = use_state(move || ReconcileDialog::open(today));
    {
        let dialog = dialog.clone();
        use_effect_with(ctx.data.clone(), move |data| {
            let mut next = (*dialog).clone();
            next.refresh(data);
            if next != *dialog {
                dialog.set(next);
            }
        });
    }
    let send = {
        let dialog = dialog.clone();
        let ctx = ctx.clone();
        Callback::from(move |action: ReconcileAction| {
            let mut next = (*dialog).clone();
            next.apply(action, &ctx.data);
            dialog.set(next);
        })
    };
    let on_finish = {
        let dialog = dialog.clone();
        let ctx = ctx.clone();
        let on_close = props.on_close.clone();
        Callback::from(move |()| {
            let Some(request) = dialog.finish_request() else {
                return;
            };
            let dialog = dialog.clone();
            let on_close = on_close.clone();
            ctx.submit(
                request.map_err(Into::into),
                move |response: ReconcileResponse| {
                    on_close.emit(());
                    dialog.finished(response.cleared).unwrap_or_default()
                },
            );
        })
    };
    let body = match &dialog.step {
        Step::Setup => setup(ctx, &dialog, &send, &props.on_close),
        Step::Ticking(reconcile) => ticking(reconcile, &send, &on_finish, &props.on_close),
    };
    html! {
        <Modal label={ReconcileDialog::title()} on_close={props.on_close.clone()}>
            { body }
        </Modal>
    }
}
