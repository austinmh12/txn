//! Bills page: bill table plus a New/Edit form panel.

use txn_core::{Account, Bill, BillColumn, BillView, messages};
use yew::prelude::*;

use super::widgets::{account_input, amount_cell, category_input, save_hint};
use super::{PageProps, confirm, on_input};
use crate::state::api::ApiRequest;
use crate::state::bills::{BillAction, BillEditor, bill_header};

/// The Bills page.
#[component]
pub fn BillsPage(props: &PageProps) -> Html {
    let ctx = &props.ctx;
    let editor = use_state(BillEditor::default);
    let view = use_state(BillView::default);
    let header = |column: BillColumn| {
        let label = bill_header(*view, column);
        let view = view.clone();
        let onclick = Callback::from(move |_: MouseEvent| {
            let mut next = *view;
            next.toggle_sort(column);
            view.set(next);
        });
        html! { <th class="sortable" {onclick}>{ label }</th> }
    };

    let send = {
        let editor = editor.clone();
        Callback::from(move |action: BillAction| {
            let mut next = (*editor).clone();
            next.apply(action);
            editor.set(next);
        })
    };
    let on_new = {
        let editor = editor.clone();
        Callback::from(move |_: MouseEvent| editor.set(BillEditor::default()))
    };
    let onsubmit = {
        let editor = editor.clone();
        let ctx = ctx.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let saved_from = (*editor).clone();
            let editor = editor.clone();
            ctx.submit(saved_from.save_request(), move |bill: Bill| {
                editor.set(BillEditor::default());
                saved_from.saved_message(&bill)
            });
        })
    };
    let edit = |bill: &Bill| {
        let editor = editor.clone();
        let bill = bill.clone();
        Callback::from(move |_: MouseEvent| editor.set(BillEditor::edit(&bill)))
    };
    let delete = |bill: &Bill| {
        let editor = editor.clone();
        let ctx = ctx.clone();
        let bill = bill.clone();
        Callback::from(move |_: MouseEvent| {
            if !confirm(&messages::confirm_delete_bill(&bill)) {
                return;
            }
            if editor.editing == Some(bill.id) {
                editor.set(BillEditor::default());
            }
            ctx.submit_no_content(
                ApiRequest::delete_bill(bill.id),
                messages::bill_deleted(&bill),
            );
        })
    };

    let form = &editor.form;
    let account_name =
        |account: Option<&Account>| account.map(|a| a.name.clone()).unwrap_or_default();
    html! {
        <div class="split">
            <section class="panel grow">
                <h2>{ "Bills" }</h2>
                <table class="sheet">
                    <tr>
                        { for BillColumn::ALL.into_iter().map(header) }
                        <th></th>
                    </tr>
                    { for view.apply(&ctx.data.bills).into_iter().map(|bill| html! {
                        <tr class={classes!((editor.editing == Some(bill.id)).then_some("selected"))}>
                            <td>{ bill.memo.clone() }</td>
                            { amount_cell(bill.amount) }
                            <td>{ bill.category.name.clone() }</td>
                            <td>{ account_name(bill.from.as_ref()) }</td>
                            <td>{ account_name(bill.to.as_ref()) }</td>
                            <td class="actions">
                                <button onclick={edit(bill)}>{ "Edit" }</button>
                                <button class="danger" onclick={delete(bill)}>{ "Delete" }</button>
                            </td>
                        </tr>
                    }) }
                    if ctx.data.bills.is_empty() {
                        <tr><td colspan="6" class="empty">{ "No bills yet" }</td></tr>
                    }
                </table>
            </section>
            <form class="panel" {onsubmit}>
                <h2>{ editor.title() }</h2>
                <table class="form">
                    <tr>
                        <th>{ "Memo" }</th>
                        <td><input type="text" value={form.memo.clone()}
                            oninput={on_input(&send, BillAction::Memo)} /></td>
                    </tr>
                    <tr>
                        <th>{ "Amount" }</th>
                        <td><input type="text" inputmode="decimal" class="money"
                            value={form.amount.clone()}
                            oninput={on_input(&send, BillAction::Amount)}
                            onblur={send.reform(|_: FocusEvent| BillAction::RoundAmount)} /></td>
                    </tr>
                    <tr>
                        <th>{ "Category" }</th>
                        <td>{ category_input(ctx, "bill-category", &form.category,
                            on_input(&send, BillAction::Category)) }</td>
                    </tr>
                    <tr>
                        <th>{ "From" }</th>
                        <td>{ account_input(ctx, "bill-from", &form.from_account,
                            on_input(&send, BillAction::From)) }</td>
                    </tr>
                    <tr>
                        <th>{ "To" }</th>
                        <td>{ account_input(ctx, "bill-to", &form.to_account,
                            on_input(&send, BillAction::To)) }</td>
                    </tr>
                </table>
                <div class="buttons">
                    <button type="submit" class="primary" disabled={!form.can_save()}>{ "Save" }</button>
                    <button type="button" onclick={on_new}>{ "New" }</button>
                    { save_hint(form.save_hint()) }
                </div>
            </form>
        </div>
    }
}
