//! Bills page: bill table, a New Bill panel, and Edit Bill in a modal.

use txn_core::{Account, Bill, BillColumn, BillId, BillView, messages};
use yew::prelude::*;

use super::repeats::RepeatsPanel;
use super::widgets::{Modal, account_input, amount_cell, category_input, save_hint};
use super::{PageProps, confirm, on_input};
use crate::state::api::ApiRequest;
use crate::state::bills::{BillAction, BillEditor, bill_header};

/// The fields and buttons of `editor`'s form: New Bill on the page, Edit Bill
/// in the modal. `id_prefix` keeps the two forms' suggestion lists apart.
fn bill_form(
    ctx: &super::Ctx,
    editor: &UseStateHandle<BillEditor>,
    id_prefix: &str,
    on_saved: Callback<()>,
    second_button: Html,
) -> Html {
    let send = {
        let editor = editor.clone();
        Callback::from(move |action: BillAction| {
            let mut next = (*editor).clone();
            next.apply(action);
            editor.set(next);
        })
    };
    let onsubmit = {
        let editor = editor.clone();
        let ctx = ctx.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let saved_from = (*editor).clone();
            let on_saved = on_saved.clone();
            ctx.submit(saved_from.save_request(), move |bill: Bill| {
                on_saved.emit(());
                saved_from.saved_message(&bill)
            });
        })
    };
    let form = &editor.form;
    html! {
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
                    <td>{ category_input(ctx, &format!("{id_prefix}-category"), &form.category,
                        send.reform(BillAction::Category)) }</td>
                </tr>
                <tr>
                    <th>{ "From" }</th>
                    <td>{ account_input(ctx, &format!("{id_prefix}-from"), &form.from_account,
                        send.reform(BillAction::From)) }</td>
                </tr>
                <tr>
                    <th>{ "To" }</th>
                    <td>{ account_input(ctx, &format!("{id_prefix}-to"), &form.to_account,
                        send.reform(BillAction::To)) }</td>
                </tr>
            </table>
            <div class="buttons">
                <button type="submit" class="primary" disabled={!form.can_save()}>{ "Save" }</button>
                { second_button }
                { save_hint(form.save_hint()) }
            </div>
        </form>
    }
}

/// The Bills page.
#[component]
pub fn BillsPage(props: &PageProps) -> Html {
    let ctx = &props.ctx;
    let new_bill = use_state(BillEditor::default);
    let editing = use_state(|| None::<BillId>);
    let edit_form = use_state(BillEditor::default);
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

    let clear_new = {
        let new_bill = new_bill.clone();
        Callback::from(move |()| new_bill.set(BillEditor::default()))
    };
    let close_edit = {
        let editing = editing.clone();
        Callback::from(move |()| editing.set(None))
    };
    let edit = |bill: &Bill| {
        let (editing, edit_form) = (editing.clone(), edit_form.clone());
        let bill = bill.clone();
        Callback::from(move |_: MouseEvent| {
            edit_form.set(BillEditor::edit(&bill));
            editing.set(Some(bill.id));
        })
    };
    let delete = |bill: &Bill| {
        let editing = editing.clone();
        let ctx = ctx.clone();
        let bill = bill.clone();
        Callback::from(move |_: MouseEvent| {
            if !confirm(&messages::confirm_delete_bill(&bill)) {
                return;
            }
            if *editing == Some(bill.id) {
                editing.set(None);
            }
            ctx.submit_no_content(
                ApiRequest::delete_bill(bill.id),
                messages::bill_deleted(&bill),
            );
        })
    };

    let account_name =
        |account: Option<&Account>| account.map(|a| a.name.clone()).unwrap_or_default();
    let clear_button = html! {
        <button type="button" onclick={clear_new.reform(|_: MouseEvent| ())}>{ "Clear" }</button>
    };
    let cancel_button = html! {
        <button type="button" onclick={close_edit.reform(|_: MouseEvent| ())}>{ "Cancel" }</button>
    };
    html! {
        <>
        <div class="split">
            <section class="panel grow">
                <h2>{ "Bills" }</h2>
                <div class="table-scroll"><table class="sheet">
                    <tr>
                        { for BillColumn::ALL.into_iter().map(header) }
                        <th></th>
                    </tr>
                    { for view.apply(&ctx.data.bills).into_iter().map(|bill| html! {
                        <tr class={classes!((*editing == Some(bill.id)).then_some("selected"))}>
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
                </table></div>
            </section>
            { bill_form(ctx, &new_bill, "bill", clear_new, clear_button) }
            if editing.is_some() {
                <Modal label="Edit Bill" on_close={close_edit.clone()}>
                    { bill_form(ctx, &edit_form, "edit-bill", close_edit, cancel_button) }
                </Modal>
            }
        </div>
        <RepeatsPanel ctx={ctx.clone()} />
        </>
    }
}
