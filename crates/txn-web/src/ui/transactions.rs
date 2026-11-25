//! Transactions page: filter bar, sortable table, edit and delete.

use txn_core::{SortColumn, Transaction, TransactionView, messages};
use yew::prelude::*;

use super::widgets::{TransactionForm, category_select, transaction_cells};
use super::{PageProps, confirm, on_input, on_select};
use crate::state::api::ApiRequest;
use crate::state::entry::{EntryAction, EntryState};
use crate::state::format::date_input_value;
use crate::state::transactions::{FilterAction, apply_filter, header_label};

/// The Transactions page.
#[component]
pub fn TransactionsPage(props: &PageProps) -> Html {
    let ctx = &props.ctx;
    let view = use_state(TransactionView::default);
    let editing = use_state(|| None::<EntryState>);

    let filter = {
        let view = view.clone();
        Callback::from(move |action: FilterAction| {
            let mut next = (*view).clone();
            apply_filter(&mut next, action);
            view.set(next);
        })
    };
    let on_action = {
        let editing = editing.clone();
        let data = ctx.data.clone();
        Callback::from(move |action: EntryAction| {
            if let Some(mut next) = (*editing).clone() {
                next.apply(action, &data.bills);
                editing.set(Some(next));
            }
        })
    };
    let on_save = {
        let editing = editing.clone();
        let ctx = ctx.clone();
        Callback::from(move |()| {
            let Some(state) = (*editing).clone() else {
                return;
            };
            let Some(other) = ctx.fallback_category() else {
                return;
            };
            let editing = editing.clone();
            ctx.submit(state.save_request(other), move |txn: Transaction| {
                editing.set(None);
                state.saved_message(&txn)
            });
        })
    };
    let on_cancel = {
        let editing = editing.clone();
        Callback::from(move |()| editing.set(None))
    };
    let edit = |txn: &Transaction| {
        let editing = editing.clone();
        let state = EntryState::editing(txn);
        Callback::from(move |_: MouseEvent| editing.set(Some(state.clone())))
    };
    let delete = |txn: &Transaction| {
        let ctx = ctx.clone();
        let editing = editing.clone();
        let txn = txn.clone();
        Callback::from(move |_: MouseEvent| {
            if !confirm(&messages::confirm_delete_transaction(&txn)) {
                return;
            }
            if editing.as_ref().and_then(|state| state.editing) == Some(txn.id) {
                editing.set(None);
            }
            ctx.submit_no_content(
                ApiRequest::delete_transaction(txn.id),
                messages::transaction_deleted(&txn),
            );
        })
    };

    let f = &view.filter;
    let date_value =
        |date: Option<chrono::NaiveDate>| date.map(date_input_value).unwrap_or_default();
    let account_options = ctx.data.accounts.iter().map(|a| {
        html! {
            <option value={a.id.to_string()} selected={f.account_id == Some(a.id)}>
                { a.name.clone() }
            </option>
        }
    });
    let header = |column: SortColumn| {
        let onclick = filter.reform(move |_: MouseEvent| FilterAction::Sort(column));
        html! { <th class="sortable" {onclick}>{ header_label(&view, column) }</th> }
    };
    let editing_id = editing.as_ref().and_then(|state| state.editing);
    let rows = view.apply(&ctx.data.transactions);
    let count = rows.len();

    html! {
        <div class="stack">
            <section class="panel filters">
                <input type="search" placeholder="Search" value={f.text.clone()}
                    oninput={on_input(&filter, FilterAction::Text)} />
                { category_select(&ctx.data.categories, f.category_id, "All categories",
                    on_select(&filter, FilterAction::Category)) }
                <select onchange={on_select(&filter, FilterAction::Account)}>
                    <option value="" selected={f.account_id.is_none()}>{ "All accounts" }</option>
                    { for account_options }
                </select>
                <label>{ "From " }<input type="date" value={date_value(f.date_from)}
                    oninput={on_input(&filter, FilterAction::DateFrom)} /></label>
                <label>{ "To " }<input type="date" value={date_value(f.date_to)}
                    oninput={on_input(&filter, FilterAction::DateTo)} /></label>
                <button onclick={filter.reform(|_: MouseEvent| FilterAction::Clear)}>{ "Clear" }</button>
                <span class="count">{ format!("{count} shown") }</span>
            </section>
            if let Some(state) = &*editing {
                <TransactionForm ctx={ctx.clone()} state={state.clone()} {on_action} {on_save}
                    on_cancel={Some(on_cancel)} id_prefix="edit" />
            }
            <section class="panel">
                <table class="sheet">
                    <tr>
                        { for SortColumn::ALL.into_iter().map(header) }
                        <th></th>
                    </tr>
                    { for rows.into_iter().map(|txn| html! {
                        <tr class={classes!((editing_id == Some(txn.id)).then_some("selected"))}>
                            { transaction_cells(txn) }
                            <td class="actions">
                                <button onclick={edit(txn)}>{ "Edit" }</button>
                                <button class="danger" onclick={delete(txn)}>{ "Delete" }</button>
                            </td>
                        </tr>
                    }) }
                    if count == 0 {
                        <tr><td colspan="7" class="empty">{ "No matching transactions" }</td></tr>
                    }
                </table>
            </section>
        </div>
    }
}
