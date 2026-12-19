//! The Repeats page: the "Suggested repeats" list (Make repeat / Dismiss),
//! sortable columns, and Edit (in a modal) and Delete for each repeat.

use txn_core::api::{RepeatDeleted, RepeatSaved, SuggestionAccepted};
use txn_core::empty;
use txn_core::schedule::Interval;
use txn_core::suggest::SuggestionKey;
use txn_core::{Repeat, RepeatColumn, RepeatView, messages};
use yew::prelude::*;

use super::widgets::{Modal, account_input, amount_cell, category_input, empty_row, save_hint};
use super::{Ctx, PageProps, confirm, on_input, on_select};
use crate::state::api::ApiRequest;
use crate::state::repeats::{
    RepeatAction, RepeatEditor, SuggestionRow, accept_request, accepted_status, delete_prompt,
    dismiss_request, dismissed_status, repeat_header, suggestion_rows,
};

/// The fields and buttons of the Edit Repeat form.
fn repeat_form(
    ctx: &Ctx,
    editor: &RepeatEditor,
    on_change: &Callback<RepeatEditor>,
    on_close: &Callback<()>,
) -> Html {
    let send = {
        let (editor, on_change) = (editor.clone(), on_change.clone());
        Callback::from(move |action: RepeatAction| {
            let mut next = editor.clone();
            next.apply(action);
            on_change.emit(next);
        })
    };
    let onsubmit = {
        let editor = editor.clone();
        let ctx = ctx.clone();
        let on_close = on_close.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let on_close = on_close.clone();
            ctx.submit(editor.save_request(), move |saved: RepeatSaved| {
                on_close.emit(());
                messages::with_undo_hint(&messages::repeat_updated(&saved.repeat, saved.created))
            });
        })
    };
    let form = &editor.form;
    let units = Interval::ALL.map(|unit| {
        html! {
            <option value={unit.label()} selected={unit == form.unit}>{ unit.label() }</option>
        }
    });
    let summary = match editor.note(ctx.today) {
        Ok(text) => html! { <p class="repeat-note">{ text }</p> },
        Err(text) => html! { <p class="repeat-note error">{ text }</p> },
    };
    html! {
        <form class="panel" {onsubmit}>
            <h2>{ RepeatEditor::title() }</h2>
            <table class="form">
                <tr>
                    <th>{ "Memo" }</th>
                    <td><input type="text" value={form.memo.clone()}
                        oninput={on_input(&send, RepeatAction::Memo)} /></td>
                </tr>
                <tr>
                    <th>{ "Amount" }</th>
                    <td><input type="text" inputmode="decimal" class="money"
                        value={form.amount.clone()}
                        oninput={on_input(&send, RepeatAction::Amount)}
                        onblur={send.reform(|_: FocusEvent| RepeatAction::RoundAmount)} /></td>
                </tr>
                <tr>
                    <th>{ "Category" }</th>
                    <td>{ category_input(ctx, "edit-repeat-category", &form.category,
                        send.reform(RepeatAction::Category)) }</td>
                </tr>
                <tr>
                    <th>{ "From" }</th>
                    <td>{ account_input(ctx, "edit-repeat-from", &form.from_account,
                        send.reform(RepeatAction::From)) }</td>
                </tr>
                <tr>
                    <th>{ "To" }</th>
                    <td>{ account_input(ctx, "edit-repeat-to", &form.to_account,
                        send.reform(RepeatAction::To)) }</td>
                </tr>
                <tr>
                    <th>{ "Every" }</th>
                    <td class="every">
                        <input type="number" min="1" value={form.every.clone()}
                            oninput={on_input(&send, RepeatAction::Every)} />
                        <select onchange={on_select(&send, RepeatAction::Unit)}>{ for units }</select>
                    </td>
                </tr>
                <tr>
                    <th>{ "Until" }</th>
                    <td>
                        <input type="text" placeholder="MM/DD/YYYY" value={form.until.clone()}
                            oninput={on_input(&send, RepeatAction::Until)} />
                        <small class="note">{ format!(" {}", messages::REPEAT_UNTIL_HINT) }</small>
                    </td>
                </tr>
            </table>
            { summary }
            <div class="buttons">
                <button type="submit" class="primary" disabled={!form.can_save()}>{ "Save" }</button>
                <button type="button" onclick={on_close.reform(|_: MouseEvent| ())}>{ "Cancel" }</button>
                { save_hint(form.save_hint()) }
            </div>
        </form>
    }
}

/// The "Suggested repeats" panel; nothing when there are no suggestions.
fn suggestions_panel(ctx: &Ctx) -> Html {
    let rows = suggestion_rows(&ctx.data, ctx.today);
    if rows.is_empty() {
        return Html::default();
    }
    let row = |row: SuggestionRow| {
        let accept = {
            let ctx = ctx.clone();
            let suggestion = row.suggestion.clone();
            Callback::from(move |_: MouseEvent| {
                ctx.submit(accept_request(&suggestion), |saved: SuggestionAccepted| {
                    accepted_status(&saved)
                });
            })
        };
        let dismiss = {
            let ctx = ctx.clone();
            let suggestion = row.suggestion;
            Callback::from(move |_: MouseEvent| {
                let message = dismissed_status(&suggestion);
                ctx.submit(dismiss_request(&suggestion), move |_: SuggestionKey| {
                    message
                });
            })
        };
        html! {
            <li class="suggestion-row">
                <span class="suggestion-text">{ row.text }</span>
                <span class="suggestion-buttons">
                    <button class="primary" onclick={accept}>{ messages::MAKE_REPEAT_BUTTON }</button>
                    <button onclick={dismiss}>{ messages::DISMISS_SUGGESTION_BUTTON }</button>
                </span>
            </li>
        }
    };
    html! {
        <section class="panel suggestions">
            <h2>{ messages::SUGGESTIONS_TITLE }</h2>
            <p class="note">{ messages::SUGGESTIONS_HINT }</p>
            <ul class="suggestion-list">{ for rows.into_iter().map(row) }</ul>
        </section>
    }
}

/// The Repeats page: the suggestions, the repeats table and its Edit Repeat dialog.
#[component]
pub fn RepeatsPage(props: &PageProps) -> Html {
    let ctx = &props.ctx;
    let view = use_state(RepeatView::default);
    let editor = use_state(|| None::<RepeatEditor>);
    let header = |column: RepeatColumn| {
        let label = repeat_header(*view, column);
        let view = view.clone();
        let onclick = Callback::from(move |_: MouseEvent| {
            let mut next = *view;
            next.toggle_sort(column);
            view.set(next);
        });
        html! { <th class="sortable" {onclick}>{ label }</th> }
    };
    let close = {
        let editor = editor.clone();
        Callback::from(move |()| editor.set(None))
    };
    let on_change = {
        let editor = editor.clone();
        Callback::from(move |next: RepeatEditor| editor.set(Some(next)))
    };
    let editing = editor.as_ref().map(|editor| editor.id);
    let edit = |repeat: &Repeat| {
        let editor = editor.clone();
        let repeat = repeat.clone();
        Callback::from(move |_: MouseEvent| editor.set(Some(RepeatEditor::edit(&repeat))))
    };
    let delete = |repeat: &Repeat| {
        let editor = editor.clone();
        let ctx = ctx.clone();
        let repeat = repeat.clone();
        Callback::from(move |_: MouseEvent| {
            if !confirm(&delete_prompt(&ctx.data, &repeat, ctx.today)) {
                return;
            }
            if editor.as_ref().is_some_and(|editor| editor.id == repeat.id) {
                editor.set(None);
            }
            let repeat = repeat.clone();
            ctx.submit(
                Ok(ApiRequest::delete_repeat(repeat.id)),
                move |done: RepeatDeleted| {
                    messages::with_undo_hint(&messages::repeat_deleted(&repeat, done.removed))
                },
            );
        })
    };
    html! {
        <>
        { suggestions_panel(ctx) }
        <section class="panel">
            <h2>{ "Repeats" }</h2>
            <div class="table-scroll"><table class="sheet">
                <tr>
                    { for RepeatColumn::ALL.into_iter().map(header) }
                    <th></th>
                </tr>
                { for view.apply(&ctx.data.repeats, ctx.today).into_iter().map(|repeat| html! {
                    <tr class={classes!((editing == Some(repeat.id)).then_some("selected"))}>
                        { for RepeatColumn::ALL.into_iter().map(|column| match column {
                            RepeatColumn::Amount => amount_cell(repeat.amount),
                            _ => html! { <td>{ column.cell(repeat, ctx.today) }</td> },
                        }) }
                        <td class="actions">
                            <button onclick={edit(repeat)}>{ "Edit" }</button>
                            <button class="danger" onclick={delete(repeat)}>{ "Delete" }</button>
                        </td>
                    </tr>
                }) }
                if ctx.data.repeats.is_empty() {
                    { empty_row(ctx, 9, empty::repeats()) }
                }
            </table></div>
            if let Some(open) = &*editor {
                <Modal label={RepeatEditor::title()} on_close={close.clone()}>
                    { repeat_form(ctx, open, &on_change, &close) }
                </Modal>
            }
        </section>
        </>
    }
}
