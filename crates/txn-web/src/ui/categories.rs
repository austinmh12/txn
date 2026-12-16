//! Categories page: list, add, rename and delete ("Other" is locked).

use txn_core::api::{BudgetChange, BudgetSaved, DeleteCategoryResponse};
use txn_core::budgets;
use txn_core::empty;
use txn_core::{Category, filter_by_name, messages};
use yew::prelude::*;

use super::month_picker::MonthPicker;
use super::widgets::{Modal, empty_note, empty_row, rename_modal};
use super::{PageProps, confirm, input_value};
use crate::state::api::ApiRequest;
use crate::state::budgets::{BudgetCall, BudgetDialog};
use crate::state::categories::{CategoryEditor, delete_prompt};
use crate::state::month::MonthAction;

/// The Categories page.
#[component]
pub fn CategoriesPage(props: &PageProps) -> Html {
    let ctx = &props.ctx;
    let editor = use_state(CategoryEditor::default);
    let filter = use_state(String::new);
    let on_filter = {
        let filter = filter.clone();
        Callback::from(move |event: InputEvent| filter.set(input_value(&event)))
    };

    let update = |change: fn(&mut CategoryEditor, String)| {
        let editor = editor.clone();
        Callback::from(move |event: InputEvent| {
            let mut next = (*editor).clone();
            change(&mut next, input_value(&event));
            editor.set(next);
        })
    };
    let on_new_name = update(|e, text| e.new_name = text);
    let on_rename_text = update(CategoryEditor::set_rename_text);

    let on_create = {
        let editor = editor.clone();
        let ctx = ctx.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            if !editor.can_create() {
                return;
            }
            let editor = editor.clone();
            ctx.submit(editor.create_request(), move |category: Category| {
                let mut next = (*editor).clone();
                next.new_name.clear();
                editor.set(next);
                messages::category_created(&category)
            });
        })
    };
    let on_rename = {
        let editor = editor.clone();
        let ctx = ctx.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let (Some(rename), Some(request)) = (editor.renaming.clone(), editor.rename_request())
            else {
                return;
            };
            let editor = editor.clone();
            ctx.submit(request, move |category: Category| {
                let mut next = (*editor).clone();
                next.cancel_rename();
                editor.set(next);
                messages::category_renamed(&rename.original, &category)
            });
        })
    };
    let start_rename = |category: &Category| {
        let editor = editor.clone();
        let category = category.clone();
        Callback::from(move |_: MouseEvent| {
            let mut next = (*editor).clone();
            next.start_rename(&category);
            editor.set(next);
        })
    };
    let cancel_rename = {
        let editor = editor.clone();
        Callback::from(move |()| {
            let mut next = (*editor).clone();
            next.cancel_rename();
            editor.set(next);
        })
    };
    let delete = |category: &Category| {
        let ctx = ctx.clone();
        let category = category.clone();
        Callback::from(move |_: MouseEvent| {
            if !confirm(&delete_prompt(&ctx.data, &category)) {
                return;
            }
            let category = category.clone();
            ctx.submit(
                Ok(ApiRequest::delete_category(category.id)),
                move |deleted: DeleteCategoryResponse| {
                    messages::with_undo_hint(&messages::category_deleted(&category, deleted.moved))
                },
            );
        })
    };

    let start_budget = |category: &Category| {
        let editor = editor.clone();
        let category = category.clone();
        let (data, today) = (ctx.data.clone(), ctx.today);
        Callback::from(move |_: MouseEvent| {
            let mut next = (*editor).clone();
            next.start_budget(&category, &data, today);
            editor.set(next);
        })
    };
    let close_budget = {
        let editor = editor.clone();
        Callback::from(move |()| {
            let mut next = (*editor).clone();
            next.close_budget();
            editor.set(next);
        })
    };
    let on_budget_amount = {
        let editor = editor.clone();
        Callback::from(move |event: InputEvent| {
            let mut next = (*editor).clone();
            if let Some(dialog) = &mut next.budgeting {
                dialog.set_amount(input_value(&event));
            }
            editor.set(next);
        })
    };
    let on_budget_month = {
        let editor = editor.clone();
        Callback::from(move |action: MonthAction| {
            let mut next = (*editor).clone();
            if let Some(dialog) = &mut next.budgeting {
                dialog.pick_month(action);
            }
            editor.set(next);
        })
    };
    // Sends a Save or Remove; only Save closes the dialog.
    let send_budget = {
        let editor = editor.clone();
        let ctx = ctx.clone();
        move |call: BudgetCall, close: bool| {
            let editor = editor.clone();
            ctx.submit(Ok(call.request), move |_: BudgetSaved| {
                if close {
                    let mut next = (*editor).clone();
                    next.close_budget();
                    editor.set(next);
                }
                call.message
            });
        }
    };
    let on_budget_save = {
        let editor = editor.clone();
        let send = send_budget.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let Some(dialog) = &editor.budgeting else {
                return;
            };
            match dialog.save() {
                Ok(call) => send(call, true),
                Err(error) => {
                    let mut next = (*editor).clone();
                    if let Some(dialog) = &mut next.budgeting {
                        dialog.refuse(&error);
                    }
                    editor.set(next);
                }
            }
        })
    };
    let remove_budget = |removal: BudgetChange| {
        let editor = editor.clone();
        let send = send_budget.clone();
        Callback::from(move |_: MouseEvent| {
            let Some(dialog) = &editor.budgeting else {
                return;
            };
            match dialog.call(removal) {
                Ok(call) => send(call, false),
                Err(error) => {
                    let mut next = (*editor).clone();
                    if let Some(dialog) = &mut next.budgeting {
                        dialog.refuse(&error);
                    }
                    editor.set(next);
                }
            }
        })
    };

    let renaming_id = editor.renaming.as_ref().map(|rename| rename.id);
    let row = |category: &Category| {
        let budget = budgets::current(&ctx.data.budgets, category.id, ctx.today)
            .map(|amount| amount.to_string())
            .unwrap_or_default();
        let budget_button = budgets::can_budget(category).then(|| {
            html! { <button onclick={start_budget(category)}>{ messages::BUDGET_BUTTON }</button> }
        });
        if category.is_protected {
            html! {
                <tr class="locked">
                    <td>{ category.name.clone() }</td>
                    <td class="money">{ budget }</td>
                    <td class="actions">
                        { for budget_button }
                        <span class="lock">{ "Locked" }</span>
                    </td>
                </tr>
            }
        } else {
            html! {
                <tr class={classes!((renaming_id == Some(category.id)).then_some("selected"))}>
                    <td>{ category.name.clone() }</td>
                    <td class="money">{ budget }</td>
                    <td class="actions">
                        { for budget_button }
                        <button onclick={start_rename(category)}>{ "Rename" }</button>
                        <button class="danger" onclick={delete(category)}>{ "Delete" }</button>
                    </td>
                </tr>
            }
        }
    };
    let budget_dialog = editor.budgeting.as_ref().map(|dialog| {
        let title = dialog.title();
        html! {
            <Modal label={title.clone()} on_close={close_budget.clone()}>
                <form class="panel" onsubmit={on_budget_save.clone()}>
                    <h2>{ title }</h2>
                    <table class="form">
                        <tr>
                            <th>{ messages::BUDGET_AMOUNT_LABEL }</th>
                            <td>
                                <input type="text" class="money" inputmode="decimal"
                                    value={dialog.form.amount.clone()}
                                    oninput={on_budget_amount.clone()} />
                                <p class="note">{ messages::BUDGET_AMOUNT_HINT }</p>
                            </td>
                        </tr>
                        <tr>
                            <th>{ messages::BUDGET_FROM_LABEL }</th>
                            <td>
                                <MonthPicker month={dialog.form.month} today={ctx.today}
                                    on_action={on_budget_month.clone()} />
                            </td>
                        </tr>
                    </table>
                    if let Some(error) = &dialog.error {
                        <p class="note error" role="alert">{ error.clone() }</p>
                    }
                    <div class="buttons">
                        <button type="submit" class="primary">{ "Save" }</button>
                        <button type="button" onclick={close_budget.reform(|_: MouseEvent| ())}>
                            { "Close" }
                        </button>
                    </div>
                    <h3 class="budget-history-title">{ messages::BUDGET_HISTORY_LABEL }</h3>
                    { budget_history(dialog, &ctx.data, &remove_budget) }
                </form>
            </Modal>
        }
    });
    let shown = filter_by_name(&ctx.data.categories, &filter);
    let rename_dialog = editor.renaming.as_ref().map(|rename| {
        rename_modal(
            "Rename Category",
            rename,
            on_rename_text.clone(),
            on_rename.clone(),
            &cancel_rename,
            None,
        )
    });

    html! {
        <section class="panel narrow">
            <h2>{ "Categories" }</h2>
            <form class="inline" onsubmit={on_create}>
                <input type="text" placeholder="New category" value={editor.new_name.clone()}
                    oninput={on_new_name} />
                <button type="submit" class="primary" disabled={!editor.can_create()}>{ "Add" }</button>
            </form>
            <input type="search" class="list-filter" placeholder="Filter categories"
                value={(*filter).clone()} oninput={on_filter} />
            <div class="table-scroll"><table class="sheet">
                <tr><th>{ "Name" }</th><th class="money">{ messages::BUDGET_COLUMN }</th><th></th></tr>
                { for shown.iter().copied().map(row) }
                if shown.is_empty() {
                    { empty_row(ctx, 3, empty::categories()) }
                }
            </table></div>
            if let Some(note) = empty::own_categories(&ctx.data) {
                <p class="note">{ empty_note(ctx, note) }</p>
            }
            { for rename_dialog }
            { for budget_dialog }
        </section>
    }
}

/// The dialog's history: one line per entry with Remove, or a note.
fn budget_history(
    dialog: &BudgetDialog,
    data: &txn_core::Snapshot,
    remove: &impl Fn(BudgetChange) -> Callback<MouseEvent>,
) -> Html {
    let rows = dialog.history(data);
    if rows.is_empty() {
        return html! { <p class="note">{ messages::NO_BUDGET_HISTORY }</p> };
    }
    html! {
        <ul class="budget-history">
            { for rows.into_iter().map(|row| html! {
                <li>
                    <span>{ row.label }</span>
                    <button type="button" class="danger" onclick={remove(row.removal)}>
                        { messages::BUDGET_REMOVE }
                    </button>
                </li>
            }) }
        </ul>
    }
}
