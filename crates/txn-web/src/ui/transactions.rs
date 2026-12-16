//! Transactions page: filter bar, sortable table, edit and delete.

use std::cell::Cell;
use std::rc::Rc;

use txn_core::bulk::{
    BulkEdited, BulkScope, DescriptionRename, UpdatedWithMatching, descriptions_renamed,
};
use txn_core::{
    SortColumn, Transaction, TransactionView, account_cell, empty, format_date, messages,
};
use web_sys::{Element, ScrollIntoViewOptions, ScrollLogicalPosition};
use yew::prelude::*;

use super::widgets::{
    Modal, TransactionForm, category_select, empty_note, empty_row, transaction_cells,
};
use super::{Ctx, confirm, input_checked, on_input, on_select};
use crate::state::api::ApiRequest;
use crate::state::entry::{EntryAction, EntryState};
use crate::state::format::{date_input_value, money_class};
use crate::state::status::Status;
use crate::state::transactions::{
    FilterAction, RenameAction, apply_filter, apply_label, apply_rename, direction_label,
    header_label, launch_scroll, rename_note, rename_request, repeat_note,
    save_with_matching_request, sort_value,
};

/// Props of [`TransactionsPage`].
#[derive(Properties, Clone, PartialEq)]
pub struct TransactionsProps {
    /// Shared app context.
    pub ctx: Ctx,
    /// Set once the table has scrolled to today this session. It lives in
    /// the signed-in app because this page unmounts when you leave it.
    pub scrolled: Rc<Cell<bool>>,
}

/// The bulk scope the "Only this and later ones" checkbox selects.
fn scope_of(later_only: bool) -> BulkScope {
    if later_only {
        BulkScope::ThisAndLater
    } else {
        BulkScope::All
    }
}

/// The Transactions page.
#[component]
pub fn TransactionsPage(props: &TransactionsProps) -> Html {
    let ctx = &props.ctx;
    let launch_row = use_node_ref();
    let launch_card = use_node_ref();
    let view = use_state(TransactionView::default);
    let editing = use_state(|| None::<EntryState>);
    let apply_matching = use_state(|| false);
    let later_only = use_state(|| false);
    let renaming = use_state(|| None::<DescriptionRename>);
    let on_rename_action = {
        let renaming = renaming.clone();
        Callback::from(move |action: RenameAction| {
            if let Some(mut next) = (*renaming).clone() {
                apply_rename(&mut next, action);
                renaming.set(Some(next));
            }
        })
    };
    let open_rename = {
        let renaming = renaming.clone();
        Callback::from(move |_: MouseEvent| {
            renaming.set(Some(DescriptionRename::default()));
        })
    };
    let close_rename = {
        let renaming = renaming.clone();
        Callback::from(move |()| renaming.set(None))
    };
    let on_rename = {
        let renaming = renaming.clone();
        let ctx = ctx.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let Some(rename) = (*renaming).clone() else {
                return;
            };
            match rename_request(&rename, &ctx.data) {
                Ok((request, question)) => {
                    if !confirm(&question) {
                        return;
                    }
                    let renaming = renaming.clone();
                    ctx.submit(request, move |edited: BulkEdited| {
                        renaming.set(None);
                        messages::with_undo_hint(&descriptions_renamed(
                            edited.changed,
                            &rename.description,
                        ))
                    });
                }
                Err(message) => ctx.notify.emit(Status::error(&message)),
            }
        })
    };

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
        Callback::from(move |action: EntryAction| {
            if let Some(mut next) = (*editing).clone() {
                next.apply(action);
                editing.set(Some(next));
            }
        })
    };
    let on_save = {
        let editing = editing.clone();
        let apply_matching = apply_matching.clone();
        let later_only = later_only.clone();
        let ctx = ctx.clone();
        Callback::from(move |()| {
            let Some(state) = (*editing).clone() else {
                return;
            };
            let editing = editing.clone();
            let scope = scope_of(*later_only);
            let with_matching = (*apply_matching)
                .then(|| save_with_matching_request(&state, &ctx.data, scope, &ctx.rule))
                .flatten();
            if let Some(request) = with_matching {
                ctx.submit(request, move |saved: UpdatedWithMatching| {
                    editing.set(None);
                    let text = messages::transactions_updated(&saved.transaction, saved.matching);
                    if saved.matching > 0 {
                        messages::with_undo_hint(&text)
                    } else {
                        text
                    }
                });
                return;
            }
            ctx.submit(state.save_request(), move |txn: Transaction| {
                editing.set(None);
                state.saved_message(&txn)
            });
        })
    };
    let on_apply_matching = {
        let apply_matching = apply_matching.clone();
        Callback::from(move |event: Event| apply_matching.set(input_checked(&event)))
    };
    let on_later_only = {
        let later_only = later_only.clone();
        Callback::from(move |event: Event| later_only.set(input_checked(&event)))
    };
    let on_cancel = {
        let editing = editing.clone();
        Callback::from(move |()| editing.set(None))
    };
    let open_edit = |txn: &Transaction| {
        let editing = editing.clone();
        let apply_matching = apply_matching.clone();
        let later_only = later_only.clone();
        let state = EntryState::editing(txn);
        Callback::from(move |()| {
            apply_matching.set(false);
            later_only.set(false);
            editing.set(Some(state.clone()));
        })
    };
    let edit = |txn: &Transaction| open_edit(txn).reform(|_: MouseEvent| ());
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
    let target = launch_scroll(props.scrolled.get(), &rows, ctx.today);
    {
        // After the render that first shows today's row: centre it, once.
        let scrolled = props.scrolled.clone();
        let launch_row = launch_row.clone();
        let launch_card = launch_card.clone();
        use_effect(move || {
            // The table and the cards are both rendered; CSS shows one, so
            // scroll the one that has a box.
            let shown = [&launch_row, &launch_card]
                .into_iter()
                .filter_map(NodeRef::cast::<Element>)
                .find(|element| element.client_height() > 0);
            if target.is_some()
                && let Some(row) = shown
            {
                scrolled.set(true);
                let options = ScrollIntoViewOptions::new();
                options.set_block(ScrollLogicalPosition::Center);
                row.scroll_into_view_with_scroll_into_view_options(&options);
            }
        });
    }

    let sort_options = SortColumn::ALL.into_iter().map(|column| {
        html! {
            <option value={sort_value(column)} selected={view.sort == column}>
                { column.label() }
            </option>
        }
    });
    let on_sort_by = on_select(&filter, FilterAction::SortBy);
    let on_flip = filter.reform(|_: MouseEvent| FilterAction::FlipSort);
    let cards = rows.iter().enumerate().map(|(index, &txn)| {
        let open = open_edit(txn);
        let onclick = open.reform(|_: MouseEvent| ());
        let onkeydown = {
            Callback::from(move |event: KeyboardEvent| {
                if event.key() == "Enter" || event.key() == " " {
                    event.prevent_default();
                    open.emit(());
                }
            })
        };
        let on_delete = {
            let delete = delete(txn);
            Callback::from(move |event: MouseEvent| {
                event.stop_propagation();
                delete.emit(event);
            })
        };
        let node = if target == Some(index) {
            launch_card.clone()
        } else {
            NodeRef::default()
        };
        html! {
            <li class={classes!("txn-card", (editing_id == Some(txn.id)).then_some("selected"))}
                ref={node} role="button" tabindex="0" {onclick}
                {onkeydown}>
                <div class="card-top">
                    <span class="card-date">{ format_date(txn.date) }</span>
                    <span class={classes!("card-amount", money_class(txn.amount))}>
                        { txn.amount.to_string() }
                    </span>
                </div>
                <div class="card-memo">{ txn.memo.clone() }</div>
                <div class="card-accounts">
                    { account_cell(&txn.from.name, txn.from_cleared) }
                    { " \u{2192} " }
                    { account_cell(&txn.to.name, txn.to_cleared) }
                </div>
                <div class="card-bottom">
                    <span class="card-category">{ txn.category.name.clone() }</span>
                    <button class="danger" onclick={on_delete}>{ "Delete" }</button>
                </div>
            </li>
        }
    });

    html! {
        <div class="stack">
            <section class="panel filters">
                <input type="search" placeholder="Search (regex)" value={f.text.clone()}
                    class={classes!((!f.text_is_pattern()).then_some("invalid"))}
                    title="Regular expressions work, e.g. ^amazon; invalid patterns match the text as typed"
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
                <button onclick={open_rename}>{ "Rename descriptions…" }</button>
                <span class="count">{ format!("{count} shown") }</span>
            </section>
            if let Some(rename) = &*renaming {
                <Modal label="Rename Descriptions" on_close={close_rename.clone()}>
                <form class="panel rename-panel" onsubmit={on_rename}>
                    <h2>{ "Rename Descriptions" }</h2>
                    <div class="rename-row">
                        <label>
                            <span>{ "Pattern (regular expression)" }</span>
                            <input type="text" placeholder="e.g. Amazon.*" value={rename.pattern.clone()}
                                oninput={on_input(&on_rename_action, RenameAction::Pattern)} />
                        </label>
                        <label>
                            <span>{ "New description" }</span>
                            <input type="text" placeholder="e.g. Amazon" value={rename.description.clone()}
                                oninput={on_input(&on_rename_action, RenameAction::Description)} />
                        </label>
                    </div>
                    { match rename_note(rename, &ctx.data) {
                        None => html! { <p class="note">{ "The whole description must match, ignoring case." }</p> },
                        Some(Ok(text)) => html! { <p class="note">{ text }</p> },
                        Some(Err(text)) => html! { <p class="note error">{ text }</p> },
                    } }
                    <div class="buttons">
                        <button type="submit" class="primary">{ "Change descriptions" }</button>
                        <button type="button" onclick={close_rename.reform(|_: MouseEvent| ())}>
                            { "Cancel" }
                        </button>
                    </div>
                </form>
                </Modal>
            }
            if let Some(state) = &*editing {
                <Modal label={state.title()} on_close={on_cancel.clone()}>
                <TransactionForm ctx={ctx.clone()} state={state.clone()} {on_action} {on_save}
                    on_cancel={Some(on_cancel)} id_prefix="edit">
                if let Some(note) = repeat_note(state, &ctx.data) {
                    <p class="repeat-note">{ note }</p>
                }
                if let Some(label) = apply_label(state, &ctx.data, scope_of(*later_only), &ctx.rule) {
                    <label class="apply-matching">
                        <input type="checkbox" checked={*apply_matching}
                            onchange={on_apply_matching} />
                        <span>
                            { label }
                            <small>{ "Copies changes to description, category, From and To." }</small>
                        </span>
                    </label>
                    <label class="apply-matching apply-later">
                        <input type="checkbox" checked={*later_only} disabled={!*apply_matching}
                            onchange={on_later_only} />
                        <span>{ messages::ONLY_THIS_AND_LATER }</span>
                    </label>
                }
                </TransactionForm>
                </Modal>
            }
            <section class="panel">
                <div class="sort-bar">
                    <label>{ "Sort by " }
                        <select onchange={on_sort_by}>{ for sort_options }</select>
                    </label>
                    <button onclick={on_flip}>{ direction_label(&view) }</button>
                </div>
                <ul class="txn-cards">
                    { for cards }
                    if count == 0 {
                        <li class="empty">{ empty_note(ctx, empty::transactions(&ctx.data)) }</li>
                    }
                </ul>
                <div class="table-scroll txn-table"><table class="sheet">
                    <tr>
                        { for SortColumn::ALL.into_iter().map(header) }
                        <th></th>
                    </tr>
                    { for rows.iter().copied().enumerate().map(|(index, txn)| html! {
                        <tr class={classes!((editing_id == Some(txn.id)).then_some("selected"))}
                            ref={if target == Some(index) { launch_row.clone() } else { NodeRef::default() }}>
                            { transaction_cells(txn) }
                            <td class="actions">
                                <button onclick={edit(txn)}>{ "Edit" }</button>
                                <button class="danger" onclick={delete(txn)}>{ "Delete" }</button>
                            </td>
                        </tr>
                    }) }
                    if count == 0 {
                        { empty_row(ctx, 7, empty::transactions(&ctx.data)) }
                    }
                </table></div>
            </section>
        </div>
    }
}
