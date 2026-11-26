//! Categories page: list, add, rename and delete ("Other" is locked).

use txn_core::api::DeleteCategoryResponse;
use txn_core::{Category, filter_by_name, messages};
use yew::prelude::*;

use super::{PageProps, confirm, input_value};
use crate::state::api::ApiRequest;
use crate::state::categories::{CategoryEditor, delete_prompt};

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
        Callback::from(move |_: MouseEvent| {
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
                    messages::category_deleted(&category, deleted.moved)
                },
            );
        })
    };

    let row = |category: &Category| {
        let renaming = editor
            .renaming
            .as_ref()
            .filter(|rename| rename.id == category.id)
            .map(|rename| rename.text.clone());
        if category.is_protected {
            html! {
                <tr class="locked">
                    <td>{ category.name.clone() }</td>
                    <td class="actions"><span class="lock">{ "Locked" }</span></td>
                </tr>
            }
        } else if let Some(name) = renaming {
            html! {
                <tr class="selected">
                    <td colspan="2">
                        <form class="inline" onsubmit={on_rename.clone()}>
                            <input type="text" value={name} oninput={on_rename_text.clone()} />
                            <button type="submit" class="primary">{ "Save" }</button>
                            <button type="button" onclick={cancel_rename.clone()}>{ "Cancel" }</button>
                        </form>
                    </td>
                </tr>
            }
        } else {
            html! {
                <tr>
                    <td>{ category.name.clone() }</td>
                    <td class="actions">
                        <button onclick={start_rename(category)}>{ "Rename" }</button>
                        <button class="danger" onclick={delete(category)}>{ "Delete" }</button>
                    </td>
                </tr>
            }
        }
    };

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
            <table class="sheet">
                <tr><th>{ "Name" }</th><th></th></tr>
                { for filter_by_name(&ctx.data.categories, &filter).into_iter().map(row) }
            </table>
        </section>
    }
}
