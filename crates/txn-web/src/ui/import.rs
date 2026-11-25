//! Import page: choose a CSV file, pick a default account, answer for rows
//! still missing an account (or skip them to use their descriptions), then
//! import.

use txn_core::api::ImportResponse;
use txn_core::format_date;
use txn_core::import::{Filled, ImportSession, Side};
use txn_core::messages::{import_finished, plural};
use wasm_bindgen_futures::spawn_local;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use super::widgets::account_input;
use super::{PageProps, on_input};
use crate::http;
use crate::state::import::{ImportAction, ImportState};
use crate::state::status::Status;

/// The Import page.
#[component]
pub fn ImportPage(props: &PageProps) -> Html {
    let ctx = &props.ctx;
    let state = use_state(ImportState::default);
    let send = {
        let state = state.clone();
        let notify = ctx.notify.clone();
        Callback::from(move |action: ImportAction| {
            let mut next = (*state).clone();
            if let Err(message) = next.apply(action) {
                notify.emit(Status::error(&message));
            }
            state.set(next);
        })
    };
    let click = |action: ImportAction| send.reform(move |_: MouseEvent| action.clone());

    let on_file = {
        let send = send.clone();
        Callback::from(move |event: Event| {
            let Some(input) = event.target_dyn_into::<HtmlInputElement>() else {
                return;
            };
            let Some(file) = input.files().and_then(|files| files.get(0)) else {
                return;
            };
            // Clear the input so choosing the same file again reloads it.
            input.set_value("");
            let name = file.name();
            let send = send.clone();
            spawn_local(async move {
                send.emit(match http::read_text(&file).await {
                    Ok(text) => ImportAction::Loaded { name, text },
                    Err(error) => ImportAction::ReadFailed { name, error },
                });
            });
        })
    };
    let on_answer = send.reform(|event: SubmitEvent| {
        event.prevent_default();
        ImportAction::UseAnswer
    });
    let on_import = {
        let state = state.clone();
        let ctx = ctx.clone();
        Callback::from(move |_: MouseEvent| {
            let mut next = (*state).clone();
            let result = next.import_request(&ctx.data);
            state.set(next);
            match result {
                Ok((request, duplicates)) => {
                    let state = state.clone();
                    ctx.submit(request, move |response: ImportResponse| {
                        let mut done = (*state).clone();
                        let _ = done.apply(ImportAction::Imported);
                        state.set(done);
                        import_finished(response.imported, duplicates)
                    });
                }
                Err(message) => ctx.notify.emit(Status::error(&message)),
            }
        })
    };

    let file_note = state.file_name.clone().unwrap_or_else(|| {
        "Needs Date, Description (or Memo) and Amount columns; Category, From and To are optional."
            .to_owned()
    });
    let controls = state.session.as_ref().map(|session| {
        let missing = session.missing_count();
        let question = session.next_question().map(|(index, side)| {
            html! {
                <form class="question" onsubmit={on_answer.clone()}>
                    <strong>{ session.question(index, side) }</strong>
                    <div class="question-row">
                        { account_input(ctx, "import-answer", &state.answer,
                            on_input(&send, ImportAction::SetAnswer)) }
                        <button type="submit" class="primary">{ "Use account" }</button>
                        <button type="button" title="Use the description as the account"
                            onclick={click(ImportAction::Skip)}>{ "Skip" }</button>
                        <button type="button" title="Use descriptions for every remaining missing account"
                            onclick={click(ImportAction::SkipAll)}>{ "Skip all" }</button>
                    </div>
                </form>
            }
        });
        html! {
            <>
                <div class="import-row">
                    <label>
                        <span>{ "Default account" }</span>
                        { account_input(ctx, "import-default", &state.default_account,
                            on_input(&send, ImportAction::SetDefault)) }
                    </label>
                    <span class="note">{ "Fills From on negative amounts and To on positive ones." }</span>
                </div>
                { question.unwrap_or_else(|| html! {
                    <p class="all-filled">{ "Every row has both accounts." }</p>
                }) }
                <div class="import-row">
                    <button class="primary" disabled={missing > 0} onclick={on_import}>
                        { format!("Import {}", plural(session.rows().len(), "transaction")) }
                    </button>
                    if missing > 0 {
                        <span class="note">{ format!("{} still needed", plural(missing, "account")) }</span>
                    }
                </div>
            </>
        }
    });

    html! {
        <div class="import">
            <section class="panel">
                <h2>{ "Import CSV" }</h2>
                <div class="import-form">
                    <div class="import-row">
                        <label class="file-button">
                            { "Choose CSV file…" }
                            <input type="file" accept=".csv,text/csv" onchange={on_file} />
                        </label>
                        <span class="note">{ file_note }</span>
                    </div>
                    { for controls }
                </div>
            </section>
            if !state.problems.is_empty() {
                <ul class="problems">
                    { for state.problems.iter().map(|problem| html! { <li>{ problem.clone() }</li> }) }
                </ul>
            }
            { for state.session.as_ref().map(preview) }
        </div>
    }
}

/// Line | Date | Description | Amount | Category | From | To for every row.
fn preview(session: &ImportSession) -> Html {
    let question = session.next_question();
    let account = |index: usize, side: Side| {
        let asked = question == Some((index, side));
        match session.account(index, side) {
            Filled::Missing => html! {
                <td class={classes!("missing", asked.then_some("asked"))}>{ "?" }</td>
            },
            Filled::Memo(name) => html! { <td class="from-memo">{ name }</td> },
            Filled::File(name) | Filled::Default(name) | Filled::Typed(name) => {
                html! { <td>{ name }</td> }
            }
        }
    };
    html! {
        <section class="panel">
            <h2>{ format!("Preview · {}", plural(session.rows().len(), "row")) }</h2>
            <table class="sheet">
                <tr>
                    <th class="money">{ "Line" }</th>
                    <th>{ "Date" }</th>
                    <th>{ "Description" }</th>
                    <th class="money">{ "Amount" }</th>
                    <th>{ "Category" }</th>
                    <th>{ "From" }</th>
                    <th>{ "To" }</th>
                </tr>
                { for session.rows().iter().enumerate().map(|(index, row)| html! {
                    <tr>
                        <td class="money">{ row.line }</td>
                        <td>{ format_date(row.date) }</td>
                        <td>{ row.memo.clone() }</td>
                        <td class="money">{ row.amount.to_string() }</td>
                        <td>{ row.category.clone() }</td>
                        { account(index, Side::From) }
                        { account(index, Side::To) }
                    </tr>
                }) }
            </table>
        </section>
    }
}
