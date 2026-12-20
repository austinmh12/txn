//! Pieces shared by several pages.

use chrono::NaiveDate;
use txn_core::empty::EmptyState;
use txn_core::schedule::Interval;
use txn_core::{
    Category, CategoryId, Money, Named, SummarySection, Transaction, account_cell, completions,
    format_date, messages,
};
use web_sys::HtmlElement;
use web_sys::wasm_bindgen::JsCast;
use yew::prelude::*;

use super::{Ctx, on_input, on_select};
use crate::state::entry::{EntryAction, EntryState};
use crate::state::format::{date_input_value, money_class};
use crate::state::pages::Page;
use crate::state::rename::Rename;
use crate::state::settings::SettingsEdit;
use crate::state::suggest::{Key, Suggest};

/// Props of [`Modal`].
#[derive(Properties, PartialEq)]
pub struct ModalProps {
    /// The dialog's accessible name (its heading's text).
    pub label: AttrValue,
    /// Esc was pressed (and nothing inside used it, like a suggestion list).
    pub on_close: Callback<()>,
    /// The dialog's panels.
    pub children: Html,
}

/// A dialog over the page, used for every edit on the web: the page behind
/// is dimmed and stops scrolling. Focuses the first field when it opens.
/// Clicking outside does nothing, so a stray tap can't lose an edit.
#[component]
pub fn Modal(props: &ModalProps) -> Html {
    let dialog = use_node_ref();
    {
        let dialog = dialog.clone();
        use_effect_with((), move |()| {
            let first = dialog
                .cast::<web_sys::Element>()
                .and_then(|dialog| {
                    dialog
                        .query_selector("input:not([type=checkbox]), select, textarea")
                        .ok()
                        .flatten()
                })
                .and_then(|field| field.dyn_into::<HtmlElement>().ok());
            if let Some(field) = first {
                let _ = field.focus();
            }
        });
    }
    let onkeydown = {
        let on_close = props.on_close.clone();
        Callback::from(move |event: KeyboardEvent| {
            if event.key() == "Escape" && !event.default_prevented() {
                event.prevent_default();
                on_close.emit(());
            }
        })
    };
    html! {
        <div class="modal-backdrop" {onkeydown}>
            <div class="modal" role="dialog" aria-modal="true" aria-label={props.label.clone()}
                ref={dialog}>
                { props.children.clone() }
            </div>
        </div>
    }
}

/// The Rename dialog of the Categories and Accounts pages: one name field
/// with Save and Cancel, plus an optional `footnote` under the field.
pub fn rename_modal<Id>(
    title: &'static str,
    rename: &Rename<Id>,
    oninput: Callback<InputEvent>,
    onsubmit: Callback<SubmitEvent>,
    on_cancel: &Callback<()>,
    footnote: Option<&'static str>,
) -> Html {
    html! {
        <Modal label={title} on_close={on_cancel.clone()}>
            <form class="panel" {onsubmit}>
                <h2>{ title }</h2>
                <table class="form">
                    <tr><th>{ "Current" }</th><td>{ rename.original.clone() }</td></tr>
                    <tr>
                        <th>{ "New name" }</th>
                        <td><input type="text" value={rename.text.clone()} {oninput} /></td>
                    </tr>
                </table>
                if let Some(text) = footnote {
                    <p class="note">{ text }</p>
                }
                <div class="buttons">
                    <button type="submit" class="primary">{ "Save" }</button>
                    <button type="button" onclick={on_cancel.reform(|_: MouseEvent| ())}>
                        { "Cancel" }
                    </button>
                </div>
            </form>
        </Modal>
    }
}

/// Most names offered by an autocomplete list.
const SUGGESTION_LIMIT: usize = 20;

/// A right-aligned amount cell, red when negative and green when positive.
pub fn money_cell(amount: Money) -> Html {
    html! { <td class={classes!("money", money_class(amount))}>{ amount.to_string() }</td> }
}

/// An empty table, list or panel's text with one button per page it points
/// to (core's [`EmptyState`]; a filter-hidden state has no pages, so the
/// page's own clear-filter control stays beside it).
pub fn empty_note(ctx: &Ctx, state: EmptyState) -> Html {
    html! {
        <span class="empty-note">
            { state.text }
            { for state.pages.iter().map(|&start| {
                let page = Page::from(start);
                html! {
                    <button onclick={ctx.on_go.reform(move |_: MouseEvent| page)}>
                        { messages::go_to_page(start) }
                    </button>
                }
            }) }
        </span>
    }
}

/// A table row holding [`empty_note`] across `columns` columns.
pub fn empty_row(ctx: &Ctx, columns: usize, state: EmptyState) -> Html {
    html! { <tr><td colspan={columns.to_string()} class="empty">{ empty_note(ctx, state) }</td></tr> }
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
            <td>{ account_cell(&txn.from.name, txn.from_cleared) }</td>
            <td>{ account_cell(&txn.to.name, txn.to_cleared) }</td>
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

/// Props of [`NameInput`].
#[derive(Properties, PartialEq)]
struct NameInputProps {
    /// Id of the suggestion list, unique on the page.
    list_id: AttrValue,
    /// The text in the input.
    value: AttrValue,
    /// Names offered for `value`.
    suggestions: Vec<AttrValue>,
    /// Receives the new text, typed or picked.
    onchange: Callback<String>,
}

/// A free-text input with its own suggestion list underneath (a
/// `<datalist>` barely works on phones). See `state::suggest`.
#[component]
fn NameInput(props: &NameInputProps) -> Html {
    let suggest = use_state(Suggest::default);
    let count = props.suggestions.len();
    let pick = {
        let (suggest, onchange) = (suggest.clone(), props.onchange.clone());
        let suggestions = props.suggestions.clone();
        move |index: usize| {
            if let Some(name) = suggestions.get(index) {
                suggest.set(Suggest::closed());
                onchange.emit(name.to_string());
            }
        }
    };
    let oninput = {
        let (suggest, onchange) = (suggest.clone(), props.onchange.clone());
        Callback::from(move |event: InputEvent| {
            suggest.set(Suggest::opened());
            onchange.emit(super::input_value(&event));
        })
    };
    let onfocus = {
        let suggest = suggest.clone();
        Callback::from(move |_: FocusEvent| suggest.set(Suggest::opened()))
    };
    let onblur = {
        let suggest = suggest.clone();
        Callback::from(move |_: FocusEvent| suggest.set(Suggest::closed()))
    };
    let onkeydown = {
        let (suggest, pick) = (suggest.clone(), pick.clone());
        Callback::from(move |event: KeyboardEvent| {
            let Some(key) = Key::from_name(&event.key()) else {
                return;
            };
            let outcome = suggest.key(key, count);
            if outcome.handled {
                event.prevent_default();
            }
            suggest.set(outcome.state);
            if let Some(index) = outcome.picked {
                pick(index);
            }
        })
    };
    let open = suggest.is_open() && count > 0;
    let option_id = |index: usize| format!("{}-{index}", props.list_id);
    let items = props.suggestions.iter().enumerate().map(|(index, name)| {
        let selected = suggest.highlight() == Some(index);
        // Keep focus in the input so its blur doesn't close the list first.
        let onmousedown = Callback::from(|event: MouseEvent| event.prevent_default());
        let onclick = {
            let pick = pick.clone();
            Callback::from(move |_: MouseEvent| pick(index))
        };
        html! {
            <li id={option_id(index)} role="option" aria-selected={selected.to_string()}
                class={classes!(selected.then_some("highlight"))} {onmousedown} {onclick}>
                { name.clone() }
            </li>
        }
    });
    html! {
        <span class="suggest">
            <input type="text" value={props.value.clone()} {oninput} {onfocus} {onblur} {onkeydown}
                autocomplete="off" role="combobox" aria-autocomplete="list"
                aria-expanded={open.to_string()} aria-controls={props.list_id.clone()}
                aria-activedescendant={suggest.highlight().filter(|_| open).map(option_id)} />
            if open {
                <ul id={props.list_id.clone()} role="listbox">{ for items }</ul>
            }
        </span>
    }
}

/// A [`NameInput`] suggesting names from `items` that match `value`
/// (leaving out a name typed exactly). A name that does not exist yet is
/// created by the server on save.
fn name_input<T: Named>(
    items: &[T],
    list_id: &str,
    value: &str,
    onchange: Callback<String>,
) -> Html {
    let suggestions: Vec<AttrValue> = completions(items, value, SUGGESTION_LIMIT)
        .into_iter()
        .map(|item| AttrValue::from(item.name().to_owned()))
        .collect();
    html! {
        <NameInput list_id={list_id.to_owned()} value={value.to_owned()} {suggestions} {onchange} />
    }
}

/// A free-text account input suggesting existing account names.
pub fn account_input(ctx: &Ctx, list_id: &str, value: &str, onchange: Callback<String>) -> Html {
    name_input(&ctx.data.accounts, list_id, value, onchange)
}

/// An account input suggesting only tracked accounts (the Reconcile dialog).
pub fn tracked_account_input(
    ctx: &Ctx,
    list_id: &str,
    value: &str,
    onchange: Callback<String>,
) -> Html {
    let tracked: Vec<_> = ctx
        .data
        .accounts
        .iter()
        .filter(|a| a.tracked)
        .cloned()
        .collect();
    name_input(&tracked, list_id, value, onchange)
}

/// A free-text category input suggesting existing category names; blank
/// saves as "Other".
pub fn category_input(ctx: &Ctx, list_id: &str, value: &str, onchange: Callback<String>) -> Html {
    name_input(&ctx.data.categories, list_id, value, onchange)
}

/// A category group name input suggesting the user's groups (the
/// Categories page's Group… dialog).
pub fn group_input(ctx: &Ctx, list_id: &str, value: &str, onchange: Callback<String>) -> Html {
    name_input(&ctx.data.category_groups, list_id, value, onchange)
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
    /// Shared app context (categories, accounts, repeats).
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
    /// Extra content between the fields and the buttons.
    #[prop_or_default]
    pub children: Html,
}

/// Repeat, Every and Until rows plus a note saying what Save creates.
fn repeat_rows(state: &EntryState, send: &Callback<EntryAction>, today: NaiveDate) -> Html {
    let form = &state.form;
    let options = std::iter::once(("", "Never"))
        .chain(Interval::ALL.map(|i| (i.label(), i.label())))
        .map(|(value, label)| {
            let selected = form.repeat.map_or("", Interval::label) == value;
            html! { <option value={value} {selected}>{ label }</option> }
        });
    let detail = form.repeat.map(|interval| {
        let unit = interval.label().to_lowercase();
        let plural = if form.repeat_every.trim() == "1" {
            ""
        } else {
            "s"
        };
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
                            { format!(" {}", messages::REPEAT_UNTIL_HINT) }
                        </small>
                    </td>
                </tr>
            </>
        }
    });
    let summary = form.repeat_note(today).map(|result| match result {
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

/// The "Cleared on <account>" checkbox rows of the edit dialog; a side
/// without an account name has none.
fn cleared_rows(state: &EntryState, send: &Callback<EntryAction>) -> Html {
    let form = &state.form;
    let row = |name: &str, cleared: bool, make: fn(bool) -> EntryAction| {
        let name = name.trim();
        (!name.is_empty()).then(|| {
            let onchange = send.reform(move |event: Event| make(super::input_checked(&event)));
            html! {
                <tr>
                    <th></th>
                    <td><label class="apply-matching">
                        <input type="checkbox" checked={cleared} {onchange} />
                        <span>{ messages::cleared_on(name) }</span>
                    </label></td>
                </tr>
            }
        })
    };
    html! {
        <>
            { for row(&form.from_account, form.from_cleared, EntryAction::FromCleared) }
            { for row(&form.to_account, form.to_cleared, EntryAction::ToCleared) }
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
                        &form.category, send.reform(EntryAction::Category)) }</td>
                </tr>
                <tr>
                    <th>{ "From" }</th>
                    <td>{ account_input(&props.ctx, &format!("{}-from", props.id_prefix),
                        &form.from_account, send.reform(EntryAction::From)) }</td>
                </tr>
                <tr>
                    <th>{ "To" }</th>
                    <td>{ account_input(&props.ctx, &format!("{}-to", props.id_prefix),
                        &form.to_account, send.reform(EntryAction::To)) }</td>
                </tr>
                if props.state.editing.is_some() {
                    { cleared_rows(&props.state, send) }
                }
                if props.repeatable {
                    { repeat_rows(&props.state, send, props.ctx.today) }
                }
            </table>
            { props.children.clone() }
            <div class="buttons">
                <button type="submit" class="primary" disabled={!can_save}>{ "Save" }</button>
                { for clear }
                { for cancel }
                { save_hint(form.save_hint()) }
            </div>
        </form>
    }
}

/// The element id of a Summary section, the target of the jump bar.
pub fn section_id(section: SummarySection) -> String {
    format!("summary-{}", section.key())
}

/// A Summary section's heading with its fold button (`aria-expanded`, the
/// mark and the title). Clicking it saves the toggled fold through `on_edit`.
/// `extra` sits at the heading's right edge.
pub fn fold_heading(
    section: SummarySection,
    folded: bool,
    title: &str,
    extra: Html,
    on_edit: &Callback<SettingsEdit>,
) -> Html {
    let mark = if folded {
        messages::FOLDED_MARK
    } else {
        messages::UNFOLDED_MARK
    };
    let onclick = on_edit.reform(move |_: MouseEvent| SettingsEdit::Fold(section, !folded));
    html! {
        <h2>
            <button class="fold" aria-expanded={(!folded).to_string()}
                aria-controls={section_id(section)} title={messages::fold_toggle(folded)} {onclick}>
                <span class="fold-mark" aria-hidden="true">{ mark }</span>
                { title.to_owned() }
            </button>
            { extra }
        </h2>
    }
}
