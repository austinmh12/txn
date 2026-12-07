//! Pieces shared by several pages.

use txn_core::schedule::{Interval, end_of_year};
use txn_core::{Category, CategoryId, Money, Named, Transaction, completions, format_date};
use yew::prelude::*;

use super::{Ctx, on_input, on_select};
use crate::state::entry::{EntryAction, EntryState};
use crate::state::format::{date_input_value, money_class};

/// Most names offered by an autocomplete list.
const SUGGESTION_LIMIT: usize = 20;

/// A right-aligned amount cell, red when negative and green when positive.
pub fn money_cell(amount: Money) -> Html {
    html! { <td class={classes!("money", money_class(amount))}>{ amount.to_string() }</td> }
}

/// A right-aligned amount cell without colouring.
pub fn amount_cell(amount: Money) -> Html {
    html! { <td class="money">{ amount.to_string() }</td> }
}

/// Header row `Date | Description | Amount | Category | From | To`, plus
/// `extra` blank header cells for action buttons.
pub fn transaction_header(extra: usize) -> Html {
    html! {
        <tr>
            <th>{ "Date" }</th><th>{ "Description" }</th><th>{ "Amount" }</th>
            <th>{ "Category" }</th><th>{ "From" }</th><th>{ "To" }</th>
            { for (0..extra).map(|_| html! { <th></th> }) }
        </tr>
    }
}

/// The six data cells of a transaction row.
pub fn transaction_cells(txn: &Transaction) -> Html {
    html! {
        <>
            <td>{ format_date(txn.date) }</td>
            <td>{ txn.memo.clone() }</td>
            { amount_cell(txn.amount) }
            <td>{ txn.category.name.clone() }</td>
            <td>{ txn.from.name.clone() }</td>
            <td>{ txn.to.name.clone() }</td>
        </>
    }
}

/// A `<select>` of categories with a leading empty option labelled `empty_label`.
pub fn category_select(
    categories: &[Category],
    selected: Option<CategoryId>,
    empty_label: &'static str,
    onchange: Callback<Event>,
) -> Html {
    html! {
        <select {onchange}>
            <option value="" selected={selected.is_none()}>{ empty_label }</option>
            { for categories.iter().map(|c| html! {
                <option value={c.id.to_string()} selected={selected == Some(c.id)}>
                    { c.name.clone() }
                </option>
            }) }
        </select>
    }
}

/// A free-text input with a `<datalist>` of matching names from `items`
/// (leaving out a name that has been typed exactly). A name that does not
/// exist yet is created by the server on save.
fn name_input<T: Named>(
    items: &[T],
    list_id: &str,
    value: &str,
    oninput: Callback<InputEvent>,
) -> Html {
    html! {
        <>
            <input type="text" list={list_id.to_owned()} value={value.to_owned()} {oninput}
                autocomplete="off" />
            <datalist id={list_id.to_owned()}>
                { for completions(items, value, SUGGESTION_LIMIT).into_iter().map(|item| html! {
                    <option value={item.name().to_owned()} />
                }) }
            </datalist>
        </>
    }
}

/// A free-text account input suggesting existing account names.
pub fn account_input(ctx: &Ctx, list_id: &str, value: &str, oninput: Callback<InputEvent>) -> Html {
    name_input(&ctx.data.accounts, list_id, value, oninput)
}

/// A free-text category input suggesting existing category names; blank
/// saves as "Other".
pub fn category_input(
    ctx: &Ctx,
    list_id: &str,
    value: &str,
    oninput: Callback<InputEvent>,
) -> Html {
    name_input(&ctx.data.categories, list_id, value, oninput)
}

/// What is still missing before a form can be saved, shown beside its
/// disabled Save button.
pub fn save_hint(hint: Option<String>) -> Html {
    hint.map_or_else(
        Html::default,
        |hint| html! { <span class="hint">{ hint }</span> },
    )
}

/// Props of [`TransactionForm`].
#[derive(Properties, PartialEq)]
pub struct TransactionFormProps {
    /// Shared app context (categories, accounts, bills).
    pub ctx: Ctx,
    /// Current form state.
    pub state: EntryState,
    /// Receives every field change.
    pub on_action: Callback<EntryAction>,
    /// Save was clicked (only possible when the form can be saved).
    pub on_save: Callback<()>,
    /// Shows a Cancel button when set.
    #[prop_or_default]
    pub on_cancel: Option<Callback<()>>,
    /// Shows a Clear button when set.
    #[prop_or_default]
    pub on_clear: Option<Callback<()>>,
    /// Makes the autocomplete list ids unique on the page.
    pub id_prefix: AttrValue,
    /// Offers the Repeat, Every and Until fields (new entries only).
    #[prop_or_default]
    pub repeatable: bool,
}

/// Repeat, Every and Until rows plus a note saying what Save creates.
fn repeat_rows(state: &EntryState, send: &Callback<EntryAction>) -> Html {
    let form = &state.form;
    let options = std::iter::once(("", "Never"))
        .chain(Interval::ALL.map(|i| (i.label(), i.label())))
        .map(|(value, label)| {
            let selected = form.repeat.map_or("", Interval::label) == value;
            html! { <option value={value} {selected}>{ label }</option> }
        });
    let detail = form.repeat.map(|interval| {
        let unit = interval.label().to_lowercase();
        let plural = if form.repeat_every.trim() == "1" { "" } else { "s" };
        html! {
            <>
                <tr>
                    <th>{ "Every" }</th>
                    <td class="every">
                        <input type="number" min="1" value={form.repeat_every.clone()}
                            oninput={on_input(send, EntryAction::Every)} />
                        <span>{ format!("{unit}{plural}") }</span>
                    </td>
                </tr>
                <tr>
                    <th>{ "Until" }</th>
                    <td>
                        <input type="date" value={form.repeat_until.clone()}
                            oninput={on_input(send, EntryAction::Until)} />
                        <small class="note">
                            { format!(" blank = end of year ({})", format_date(end_of_year(form.date))) }
                        </small>
                    </td>
                </tr>
            </>
        }
    });
    let summary = form.repeat_note().map(|result| match result {
        Ok(text) => html! { <tr><td colspan="2" class="repeat-note">{ text }</td></tr> },
        Err(text) => html! { <tr><td colspan="2" class="repeat-note error">{ text }</td></tr> },
    });
    html! {
        <>
            <tr>
                <th>{ "Repeat" }</th>
                <td><select onchange={on_select(send, EntryAction::Repeat)}>{ for options }</select></td>
            </tr>
            { for detail }
            { for summary }
        </>
    }
}

/// The New/Edit Transaction form used on the Entry and Transactions pages.
#[component]
pub fn TransactionForm(props: &TransactionFormProps) -> Html {
    let form = &props.state.form;
    let send = &props.on_action;
    let can_save = form.can_save();
    let onsubmit = {
        let on_save = props.on_save.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            if can_save {
                on_save.emit(());
            }
        })
    };
    let onblur = send.reform(|_: FocusEvent| EntryAction::RoundAmount);
    let cancel = props.on_cancel.as_ref().map(|on_cancel| {
        let onclick = on_cancel.reform(|_: MouseEvent| ());
        html! { <button type="button" {onclick}>{ "Cancel" }</button> }
    });
    let clear = props.on_clear.as_ref().map(|on_clear| {
        let onclick = on_clear.reform(|_: MouseEvent| ());
        html! { <button type="button" {onclick}>{ "Clear" }</button> }
    });
    html! {
        <form class="panel" {onsubmit}>
            <h2>{ props.state.title() }</h2>
            <table class="form">
                <tr>
                    <th>{ "Date" }</th>
                    <td><input type="date" value={date_input_value(form.date)}
                        oninput={on_input(send, EntryAction::Date)} /></td>
                </tr>
                <tr>
                    <th>{ "Description" }</th>
                    <td><input type="text" value={form.memo.clone()}
                        oninput={on_input(send, EntryAction::Memo)} /></td>
                </tr>
                <tr>
                    <th>{ "Amount" }</th>
                    <td><input type="text" inputmode="decimal" class="money" value={form.amount.clone()}
                        oninput={on_input(send, EntryAction::Amount)} {onblur} /></td>
                </tr>
                <tr>
                    <th>{ "Category" }</th>
                    <td>{ category_input(&props.ctx, &format!("{}-category", props.id_prefix),
                        &form.category, on_input(send, EntryAction::Category)) }</td>
                </tr>
                <tr>
                    <th>{ "From" }</th>
                    <td>{ account_input(&props.ctx, &format!("{}-from", props.id_prefix),
                        &form.from_account, on_input(send, EntryAction::From)) }</td>
                </tr>
                <tr>
                    <th>{ "To" }</th>
                    <td>{ account_input(&props.ctx, &format!("{}-to", props.id_prefix),
                        &form.to_account, on_input(send, EntryAction::To)) }</td>
                </tr>
                if props.repeatable {
                    { repeat_rows(&props.state, send) }
                }
            </table>
            <div class="buttons">
                <button type="submit" class="primary" disabled={!can_save}>{ "Save" }</button>
                { for clear }
                { for cancel }
                { save_hint(form.save_hint()) }
            </div>
        </form>
    }
}
