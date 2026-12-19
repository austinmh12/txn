//! Import page: choose a CSV file, set how it is read and which columns
//! fill which fields, load the rows, fix the ones that could not be read,
//! pick a default account, answer for rows still missing an account (or
//! skip them to use their descriptions), then import. Also Export
//! transactions: every transaction between optional From and Until dates
//! offered as a CSV download.
//!
//! The page state lives in the app shell so it survives switching pages,
//! and is kept in browser storage under the signed-in user's own key (see
//! [`load_draft`]) so it survives closing the page.

use txn_core::api::ImportResponse;
use txn_core::export::ExportField;
use txn_core::format_date;
use txn_core::import::{Field, Filled, FilledCategory, ImportSession, Side};
use txn_core::import_profiles::{ImportProfile, ProfileSaved};
use txn_core::messages::{self, FROM_HISTORY, import_finished, plural};
use wasm_bindgen_futures::spawn_local;
use web_sys::wasm_bindgen::closure::Closure;
use web_sys::wasm_bindgen::{JsCast, JsValue};
use web_sys::{HtmlInputElement, HtmlSelectElement};
use yew::prelude::*;

use super::widgets::{Modal, account_input, category_input};
use super::{Ctx, confirm, on_input};
use crate::http;
use crate::state::export::{ExportState, exported_message};
use crate::state::import::{DraftChange, ImportAction, ImportState, RELOAD_PROMPT, RowField};
use crate::state::status::Status;

/// MIME type of the CSV downloads.
const CSV_MIME: &str = "text/csv;charset=utf-8";

/// How many records the mapping step previews.
const PREVIEW_RECORDS: usize = 5;

/// The unfinished import saved in browser storage under `key` (see
/// [`crate::state::import::draft_storage_key`]), and the status line
/// message saying it was restored (or why it could not be; the damaged
/// draft is then removed). A fresh page when nothing is stored.
pub fn load_draft(key: &str) -> (ImportState, Option<Status>) {
    let Some(json) = storage().and_then(|s| s.get_item(key).ok().flatten()) else {
        return (ImportState::default(), None);
    };
    match ImportState::restore(&json) {
        Ok((state, message)) => (state, Some(Status::success(message))),
        Err(error) => {
            remove_draft(key);
            (ImportState::default(), Some(Status::error(&error)))
        }
    }
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

/// Stores `state`'s draft (or removes it without a file); `false` if
/// storage is unavailable or full.
fn store_draft(key: &str, state: &ImportState) -> bool {
    let Some(draft) = state.draft() else {
        remove_draft(key);
        return true;
    };
    storage().is_some_and(|s| s.set_item(key, &draft.to_json()).is_ok())
}

fn remove_draft(key: &str) {
    if let Some(storage) = storage() {
        // A leftover draft is only offered again on the next visit.
        let _ = storage.remove_item(key);
    }
}

/// Saves or removes the draft after a change, warning once per import when
/// it can't be stored.
fn persist(key: &str, state: &mut ImportState, change: DraftChange, notify: &Callback<Status>) {
    match change {
        DraftChange::Keep => {}
        DraftChange::Remove => remove_draft(key),
        DraftChange::Save => {
            if !store_draft(key, state)
                && let Some(warning) = state.storage_failed()
            {
                notify.emit(Status::error(&warning));
            }
        }
    }
}

/// Offers `text` as a download named `file_name` of type `mime_type` (e.g.
/// `text/csv;charset=utf-8`), so the browser saves it where the user
/// chooses. Also used by Back up on the Settings page.
pub fn download(file_name: &str, mime_type: &str, text: &str) -> Result<(), String> {
    let fail = |error: JsValue| format!("Could not save the file: {error:?}");
    let window = web_sys::window().ok_or("Could not save the file: no window")?;
    let document = window
        .document()
        .ok_or("Could not save the file: no document")?;
    let parts = web_sys::js_sys::Array::of1(&JsValue::from_str(text));
    let options = web_sys::BlobPropertyBag::new();
    options.set_type(mime_type);
    let blob = web_sys::Blob::new_with_str_sequence_and_options(&parts, &options).map_err(fail)?;
    let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(fail)?;
    let link: web_sys::HtmlAnchorElement =
        document
            .create_element("a")
            .map_err(fail)?
            .dyn_into()
            .map_err(|_| "Could not save the file: no link element".to_owned())?;
    link.set_href(&url);
    link.set_download(file_name);
    link.click();
    // Revoked later: some browsers start the download after `click` returns.
    let revoke = Closure::once_into_js(move || {
        let _ = web_sys::Url::revoke_object_url(&url);
    });
    // If the timer can't be set the URL lives until the page closes.
    let _ = window
        .set_timeout_with_callback_and_timeout_and_arguments_0(revoke.unchecked_ref(), 60_000);
    Ok(())
}

/// Props of the Import page.
#[derive(Properties, Clone, PartialEq)]
pub struct ImportProps {
    /// Shared app context.
    pub ctx: Ctx,
    /// The page state, kept by the app shell.
    pub state: UseStateHandle<ImportState>,
    /// Export transactions' state, kept by the app shell.
    pub export: UseStateHandle<ExportState>,
    /// Browser storage key of the signed-in user's unfinished import.
    pub draft_key: AttrValue,
}

/// The Import page.
#[component]
pub fn ImportPage(props: &ImportProps) -> Html {
    let ctx = &props.ctx;
    let state = &props.state;
    let send = {
        let state = state.clone();
        let notify = ctx.notify.clone();
        let key = props.draft_key.clone();
        let data = ctx.data.clone();
        let rule = ctx.rule.clone();
        Callback::from(move |action: ImportAction| {
            let change = action.draft_change();
            let mut next = (*state).clone();
            match next.apply_with_history(action, &data.transactions, &rule) {
                Ok(Some(message)) => notify.emit(Status::success(message)),
                Ok(None) => {}
                Err(message) => notify.emit(Status::error(&message)),
            }
            persist(&key, &mut next, change, &notify);
            state.set(next);
        })
    };
    let click = |action: ImportAction| send.reform(move |_: MouseEvent| action.clone());

    let on_file = {
        let send = send.clone();
        let prompt = state.replace_prompt();
        Callback::from(move |event: Event| {
            let Some(input) = event.target_dyn_into::<HtmlInputElement>() else {
                return;
            };
            let Some(file) = input.files().and_then(|files| files.get(0)) else {
                return;
            };
            // Clear the input so choosing the same file again reloads it.
            input.set_value("");
            if prompt.as_deref().is_some_and(|prompt| !confirm(prompt)) {
                return;
            }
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
    let on_rename = {
        let state = state.clone();
        let notify = ctx.notify.clone();
        let key = props.draft_key.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let mut next = (*state).clone();
            match next.rename_rows() {
                Ok(message) => {
                    notify.emit(Status::success(message));
                    persist(&key, &mut next, DraftChange::Save, &notify);
                }
                Err(message) => notify.emit(Status::error(&message)),
            }
            state.set(next);
        })
    };
    let rename_panel = state.renaming.as_ref().map(|rename| {
        let note = match state.rename_note() {
            None => html! { <p class="note">{ "The whole description must match, ignoring case." }</p> },
            Some(Ok(text)) => html! { <p class="note">{ text }</p> },
            Some(Err(text)) => html! { <p class="note error">{ text }</p> },
        };
        let close = send.reform(|()| ImportAction::ToggleRename);
        html! {
            <Modal label="Rename Descriptions" on_close={close.clone()}>
            <form class="panel rename-panel" onsubmit={on_rename.clone()}>
                <h2>{ "Rename Descriptions" }</h2>
                <div class="rename-row">
                    <label>
                        <span>{ "Pattern (regular expression)" }</span>
                        <input type="text" placeholder="e.g. Amazon.*" value={rename.pattern.clone()}
                            oninput={on_input(&send, ImportAction::RenamePattern)} />
                    </label>
                    <label>
                        <span>{ "New description" }</span>
                        <input type="text" placeholder="e.g. Amazon" value={rename.description.clone()}
                            oninput={on_input(&send, ImportAction::RenameDescription)} />
                    </label>
                </div>
                { note }
                <div class="buttons">
                    <button type="submit" class="primary">{ "Change descriptions" }</button>
                    <button type="button" onclick={close.reform(|_: MouseEvent| ())}>{ "Cancel" }</button>
                </div>
            </form>
            </Modal>
        }
    });
    let on_answer = send.reform(|event: SubmitEvent| {
        event.prevent_default();
        ImportAction::UseAnswer
    });
    let on_import = {
        let state = state.clone();
        let ctx = ctx.clone();
        let key = props.draft_key.clone();
        Callback::from(move |_: MouseEvent| {
            let mut next = (*state).clone();
            let result = next.import_request(&ctx.data);
            state.set(next);
            match result {
                Ok((request, duplicates)) => {
                    let (state, key) = (state.clone(), key.clone());
                    ctx.submit(request, move |response: ImportResponse| {
                        let mut done = (*state).clone();
                        let _ = done.apply(ImportAction::Imported);
                        remove_draft(&key);
                        state.set(done);
                        let text = import_finished(response.imported, duplicates);
                        if response.imported > 0 {
                            txn_core::messages::with_undo_hint(&text)
                        } else {
                            text
                        }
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
        let bad = session.bad_rows().len();
        let question = session.next_question().map(|(index, side)| {
            html! {
                <form class="question" onsubmit={on_answer.clone()}>
                    <strong>{ session.question(index, side) }</strong>
                    <div class="question-row">
                        { account_input(ctx, "import-answer", &state.answer,
                            send.reform(ImportAction::SetAnswer)) }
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
                            send.reform(ImportAction::SetDefault)) }
                    </label>
                    <span class="note">{ "Fills From on negative amounts and To on positive ones." }</span>
                </div>
                { question.unwrap_or_else(|| html! {
                    <p class="all-filled">{ "Every row has both accounts." }</p>
                }) }
                <div class="import-row">
                    <button onclick={click(ImportAction::ToggleRename)}>{ "Rename descriptions…" }</button>
                    <button class="primary" disabled={missing > 0 || bad > 0} onclick={on_import}>
                        { format!("Import {}", plural(session.rows().len(), "transaction")) }
                    </button>
                    if let Some(note) = state.bad_rows_note() {
                        <span class="note error">{ note }</span>
                    }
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
                <h2>
                    { "Import CSV" }
                    if state.file_name.is_some() {
                        <button onclick={click(ImportAction::Close)}>{ "Close import" }</button>
                    }
                </h2>
                <div class="import-form">
                    <div class="import-row">
                        <label class="file-button">
                            { "Choose CSV file…" }
                            <input type="file" accept=".csv,text/csv" onchange={on_file} />
                        </label>
                        <span class="note">{ file_note }</span>
                    </div>
                    { for state.source.is_some().then(|| profile_picker(ctx, state, &send, &props.draft_key)) }
                    { for state.source.is_some().then(|| read_options(state, &send)) }
                    { for state.table.as_ref().map(|_| column_mapping(state, &send)) }
                    { for controls }
                </div>
            </section>
            { export_section(ctx, &props.export) }
            if !state.problems.is_empty() {
                <ul class="problems">
                    { for state.problems.iter().map(|problem| html! { <li>{ problem.clone() }</li> }) }
                </ul>
            }
            { for state.session.as_ref().map(|session| bad_rows(state, session, &send)) }
            { for state.session.as_ref().map(|session| transfers(session, &send)) }
            { for bad_row_editor(ctx, state, &send) }
            { for rename_panel }
            { for row_editor(ctx, state, &send) }
            { for state.session.as_ref().map(|session| preview(session, &send)) }
            if state.closing {
                { close_choice(ctx, state, &send) }
            }
        </div>
    }
}

/// Export transactions: optional From and Until dates and "Export", which
/// offers the transactions in that range as a CSV download. Works with or
/// without an import in progress.
fn export_section(ctx: &Ctx, export: &UseStateHandle<ExportState>) -> Html {
    let edit = |set: fn(&mut ExportState, String)| {
        let export = export.clone();
        Callback::from(move |event: InputEvent| {
            let mut next = (*export).clone();
            set(&mut next, super::input_value(&event));
            export.set(next);
        })
    };
    let on_export = {
        let export = export.clone();
        let ctx = ctx.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let mut next = (*export).clone();
            let status = match next.export(&ctx.data.transactions) {
                Ok(file) => match download(&file.file_name, CSV_MIME, &file.csv) {
                    Ok(()) => Status::success(exported_message(&file)),
                    Err(error) => Status::error(&error),
                },
                Err(error) => Status::error(&error),
            };
            export.set(next);
            ctx.notify.emit(status);
        })
    };
    let date_class = |field: ExportField| classes!(export.is_invalid(field).then_some("invalid"));
    html! {
        <form class="panel export" onsubmit={on_export}>
            <h2>{ "Export Transactions" }</h2>
            <div class="import-row">
                <label>
                    <span>{ "From" }</span>
                    <input type="date" class={date_class(ExportField::From)}
                        value={export.form.from.clone()} oninput={edit(ExportState::set_from)} />
                </label>
                <label>
                    <span>{ "Until" }</span>
                    <input type="date" class={date_class(ExportField::Until)}
                        value={export.form.until.clone()} oninput={edit(ExportState::set_until)} />
                </label>
                <button type="submit" class="primary">{ "Export" }</button>
                <span class="note">{ "Leave a date blank for no limit. The CSV can be imported again." }</span>
            </div>
            if let Some(error) = export.error_message() {
                <p class="note error">{ error }</p>
            }
        </form>
    }
}

/// A callback sending the action `make` returns for an event, if any.
fn maybe<E: 'static>(
    send: &Callback<ImportAction>,
    make: impl Fn(E) -> Option<ImportAction> + 'static,
) -> Callback<E> {
    let send = send.clone();
    Callback::from(move |event: E| {
        if let Some(action) = make(event) {
            send.emit(action);
        }
    })
}

/// The Profile picker (reads the file with a saved profile and loads the
/// rows), "Save as profile…" with its name box, and "Delete profile".
fn profile_picker(
    ctx: &Ctx,
    state: &UseStateHandle<ImportState>,
    send: &Callback<ImportAction>,
    draft_key: &AttrValue,
) -> Html {
    let loaded = state.rows_loaded();
    let picked = state.picked.clone();
    let on_pick = maybe(send, move |event: Event| {
        let select = event.target_dyn_into::<HtmlSelectElement>()?;
        let value = select.value();
        let name = (!value.is_empty()).then_some(value);
        if loaded && name.is_some() && !confirm(RELOAD_PROMPT) {
            select.set_value(picked.as_deref().unwrap_or_default());
            return None;
        }
        Some(ImportAction::UseProfile(name))
    });
    let on_save = {
        let state = state.clone();
        let ctx = ctx.clone();
        let key = draft_key.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let call = match state.save_profile_call() {
                Ok(call) => call,
                Err(message) => return ctx.notify.emit(Status::error(&message)),
            };
            if call
                .confirm
                .as_deref()
                .is_some_and(|prompt| !confirm(prompt))
            {
                return;
            }
            let (state, key, notify) = (state.clone(), key.clone(), ctx.notify.clone());
            ctx.submit(call.request, move |saved: ProfileSaved| {
                let mut next = (*state).clone();
                let message = next.profile_saved(&saved);
                persist(&key, &mut next, DraftChange::Keep, &notify);
                state.set(next);
                message
            });
        })
    };
    let on_delete = {
        let state = state.clone();
        let ctx = ctx.clone();
        Callback::from(move |_: MouseEvent| {
            let Some(call) = state.delete_profile_call() else {
                return;
            };
            if confirm(&call.confirm) {
                let message = call.message;
                ctx.submit(Ok(call.request), move |_: ImportProfile| message);
            }
        })
    };
    let picked = state.picked.clone().unwrap_or_default();
    let name_box = state.profile_name.as_ref().map(|name| {
        html! {
            <form class="import-row profile-save" onsubmit={on_save}>
                <label>
                    <span>{ messages::PROFILE_NAME_LABEL }</span>
                    <input type="text" placeholder="e.g. Chase checking" value={name.clone()}
                        oninput={on_input(send, ImportAction::ProfileName)} />
                </label>
                <button type="submit" class="primary">{ messages::SAVE_PROFILE }</button>
                <button type="button" onclick={send.reform(|_: MouseEvent| ImportAction::CancelSaveProfile)}>
                    { "Cancel" }
                </button>
            </form>
        }
    });
    html! {
        <>
            <div class="import-row">
                <label>
                    <span>{ messages::PROFILE_LABEL }</span>
                    <select class="profile-picker" onchange={on_pick}>
                        <option value="" selected={picked.is_empty()}>{ messages::NO_PROFILE }</option>
                        { for state.profiles.iter().map(|profile| html! {
                            <option value={profile.name.clone()}
                                selected={txn_core::names_match(&profile.name, &picked)}>
                                { profile.name.clone() }
                            </option>
                        }) }
                    </select>
                </label>
                <button onclick={send.reform(|_: MouseEvent| ImportAction::OpenSaveProfile)}>
                    { messages::SAVE_PROFILE_BUTTON }
                </button>
                if state.picked.is_some() {
                    <button class="danger" onclick={on_delete}>{ messages::DELETE_PROFILE_BUTTON }</button>
                }
                <span class="note">
                    { if state.profiles.is_empty() { messages::NO_PROFILES_YET } else { messages::PROFILE_HINT } }
                </span>
            </div>
            { for name_box }
        </>
    }
}

/// "First row is a header" and "Skip rows", plus why the file can't be read.
fn read_options(state: &ImportState, send: &Callback<ImportAction>) -> Html {
    let loaded = state.rows_loaded();
    let on_header = maybe(send, move |event: Event| {
        let input = event.target_dyn_into::<HtmlInputElement>()?;
        if loaded && !confirm(RELOAD_PROMPT) {
            input.set_checked(!input.checked());
            return None;
        }
        Some(ImportAction::SetHeader(input.checked()))
    });
    let skip_value = move |input: &HtmlInputElement| {
        // A number box reports text it can't read as ""; send something
        // the state rejects so the error shows instead of meaning 0.
        if input.validity().bad_input() {
            "-".to_owned()
        } else {
            input.value()
        }
    };
    let skip_text = state.skip_text.clone();
    let on_skip_change = maybe(send, move |event: Event| {
        let input = event.target_dyn_into::<HtmlInputElement>()?;
        if !confirm(RELOAD_PROMPT) {
            input.set_value(&skip_text);
            return None;
        }
        Some(ImportAction::SetSkip(skip_value(&input)))
    });
    let on_skip_input = maybe(send, move |event: InputEvent| {
        let input = event.target_dyn_into::<HtmlInputElement>()?;
        Some(ImportAction::SetSkip(skip_value(&input)))
    });
    // Before the rows are loaded every keystroke applies; after, only a
    // finished change does, so the confirmation is asked once.
    let (oninput, onchange) = if loaded {
        (None, Some(on_skip_change))
    } else {
        (Some(on_skip_input), None)
    };
    let skip_error = state.skip_error();
    html! {
        <>
            <div class="import-row">
                <label class="toggle">
                    <input type="checkbox" checked={state.options.has_header} onchange={on_header} />
                    { "First row is a header" }
                </label>
                <label>
                    <span>{ "Skip rows" }</span>
                    <input type="number" min="0" class={classes!("skip-rows", skip_error.is_some().then_some("invalid"))}
                        placeholder="0" value={state.skip_text.clone()} {oninput} {onchange} />
                </label>
                <span class="note">{ "Rows to skip after the header, e.g. a bank's preamble." }</span>
            </div>
            if let Some(error) = skip_error {
                <p class="note error">{ error }</p>
            }
            if let Some(error) = &state.file_error {
                <p class="note error">{ error.clone() }</p>
            }
        </>
    }
}

/// A column choice per field, a preview of the first records and "Load
/// rows".
fn column_mapping(state: &ImportState, send: &Callback<ImportAction>) -> Html {
    let Some(table) = &state.table else {
        return Html::default();
    };
    let names = table.column_names();
    let loaded = state.rows_loaded();
    let choices = Field::ALL.map(|field| {
        let current = state.columns.get(field);
        let current_value = current.map(|c| c.to_string()).unwrap_or_default();
        let onchange = maybe(send, move |event: Event| {
            let select = event.target_dyn_into::<HtmlSelectElement>()?;
            if loaded && !confirm(RELOAD_PROMPT) {
                select.set_value(&current_value);
                return None;
            }
            Some(ImportAction::SetColumn(field, select.value().parse().ok()))
        });
        let placeholder = if field.is_required() {
            html! { <option value="" disabled=true selected={current.is_none()}>{ "Choose a column…" }</option> }
        } else {
            html! { <option value="" selected={current.is_none()}>{ "(none)" }</option> }
        };
        let missing = field.is_required() && current.is_none();
        html! {
            <label class={classes!(missing.then_some("missing"))}>
                <span>{ field.label() }{ if field.is_required() { "" } else { " (optional)" } }</span>
                <select {onchange}>
                    { placeholder }
                    { for names.iter().enumerate().map(|(column, name)| html! {
                        <option value={column.to_string()} selected={current == Some(column)}>
                            { name.clone() }
                        </option>
                    }) }
                </select>
            </label>
        }
    });
    let records = table.preview(PREVIEW_RECORDS);
    let preview = (!loaded).then(|| {
        html! {
            <div class="mapping-preview">
                <div class="table-scroll"><table class="sheet">
                    <tr>
                        <th class="money">{ "Line" }</th>
                        { for names.iter().enumerate().map(|(column, name)| html! {
                            <th>
                                { name.clone() }
                                { for state.columns.field_of(column).map(|field| html! {
                                    <small class="mapped">{ field.label() }</small>
                                }) }
                            </th>
                        }) }
                    </tr>
                    { for records.iter().map(|record| html! {
                        <tr>
                            <td class="money">{ record.line }</td>
                            { for (0..names.len()).map(|column| html! { <td>{ record.cell(column) }</td> }) }
                        </tr>
                    }) }
                </table></div>
                <p class="note">
                    { format!("Showing {} of {}", records.len(), plural(table.records().len(), "record")) }
                </p>
            </div>
        }
    });
    html! {
        <>
            <div class="column-map">{ for choices }</div>
            { for preview }
            <div class="import-row">
                if !loaded {
                    <button class="primary" onclick={send.reform(|_: MouseEvent| ImportAction::LoadRows)}>
                        { "Load rows" }
                    </button>
                }
                if let Some(error) = &state.mapping_error {
                    <span class="note error">{ error.clone() }</span>
                }
            </div>
        </>
    }
}

/// Label of `field` in the row editors.
const fn field_label(field: RowField) -> &'static str {
    match field {
        RowField::Date => "Date",
        RowField::Memo => "Description",
        RowField::Amount => "Amount",
        RowField::Category => "Category",
        RowField::From => "From",
        RowField::To => "To",
    }
}

/// The input for `field` in a row editor: a name input with suggestions for
/// Category, From and To, plain text otherwise. `onchange` gets the new text.
fn row_field_input(
    ctx: &Ctx,
    id_prefix: &str,
    field: RowField,
    value: &str,
    onchange: Callback<String>,
) -> Html {
    let list_id = format!("{id_prefix}-{}", field_label(field).to_lowercase());
    match field {
        RowField::Category => category_input(ctx, &list_id, value, onchange),
        RowField::From | RowField::To => account_input(ctx, &list_id, value, onchange),
        RowField::Date | RowField::Memo | RowField::Amount => {
            let oninput = onchange.reform(|event: InputEvent| super::input_value(&event));
            let class = classes!((field == RowField::Amount).then_some("money"));
            html! { <input type="text" {class} value={value.to_owned()} {oninput} /> }
        }
    }
}

/// The rows that could not be read, each fixable (in a dialog) or removable.
fn bad_rows(state: &ImportState, session: &ImportSession, send: &Callback<ImportAction>) -> Html {
    if session.bad_rows().is_empty() {
        return Html::default();
    }
    let editing = state.editing_bad.as_ref().map(|(index, _)| *index);
    let rows = session.bad_rows().iter().enumerate().map(|(index, bad)| {
        let cell_class = |field: RowField| classes!(bad.has_problem(field.field()).then_some("problem"));
        let problems = bad
            .problems
            .iter()
            .map(|p| p.message.clone())
            .collect::<Vec<_>>()
            .join("; ");
        let remove = send.reform(move |_: MouseEvent| ImportAction::RemoveBadRow(index));
        html! {
            <tr class={classes!((editing == Some(index)).then_some("selected"))}>
                <td class="money">{ bad.line }</td>
                { for RowField::ALL.into_iter().map(|field| html! {
                    <td class={cell_class(field)}>{ field.text(&bad.form).to_owned() }</td>
                }) }
                <td>{ problems }</td>
                <td class="actions">
                    <button onclick={send.reform(move |_: MouseEvent| ImportAction::EditBadRow(index))}>
                        { "Fix" }
                    </button>
                    <button class="danger" onclick={remove}>{ "Remove" }</button>
                </td>
            </tr>
        }
    });
    html! {
        <section class="panel bad-rows">
            <h2>{ state.bad_rows_note().unwrap_or_default() }</h2>
            <div class="table-scroll"><table class="sheet">
                <tr>
                    <th class="money">{ "Line" }</th>
                    <th>{ "Date" }</th>
                    <th>{ "Description" }</th>
                    <th class="money">{ "Amount" }</th>
                    <th>{ "Category" }</th>
                    <th>{ "From" }</th>
                    <th>{ "To" }</th>
                    <th>{ "Problems" }</th>
                    <th></th>
                </tr>
                { for rows }
            </table></div>
        </section>
    }
}

/// The possible transfers: the hint, Keep one transfer for all, then each
/// offer with Keep one transfer / Keep both (or the kept label).
fn transfers(session: &ImportSession, send: &Callback<ImportAction>) -> Html {
    let offers = session.transfer_offers();
    if offers.is_empty() {
        return Html::default();
    }
    let open = offers.iter().any(|offer| !offer.keep_one);
    let items = offers.iter().map(|offer| {
        let key = offer.key;
        let keep = if offer.keep_one {
            html! { <span class="kept">{ messages::TRANSFER_KEPT }</span> }
        } else {
            html! {
                <button class="primary"
                    onclick={send.reform(move |_: MouseEvent| ImportAction::KeepOneTransfer(key))}>
                    { messages::KEEP_ONE_TRANSFER }
                </button>
            }
        };
        html! {
            <li>
                <span class="offer">{ offer.text() }</span>
                <span class="actions">
                    { keep }
                    <button onclick={send.reform(move |_: MouseEvent| ImportAction::KeepBoth(key))}>
                        { messages::KEEP_BOTH }
                    </button>
                </span>
            </li>
        }
    });
    html! {
        <section class="panel transfers">
            <h2>{ format!("{} · {}", messages::TRANSFERS_TITLE, plural(offers.len(), "offer")) }</h2>
            <p class="hint">{ messages::TRANSFERS_HINT }</p>
            if open {
                <div class="buttons">
                    <button onclick={send.reform(|_: MouseEvent| ImportAction::KeepAllTransfers)}>
                        { messages::KEEP_ALL_TRANSFERS }
                    </button>
                </div>
            }
            <ul class="transfer-list">{ for items }</ul>
        </section>
    }
}

/// The Fix Row dialog for the bad row being edited: its fields (those with a
/// problem outlined), the problems, and Save, Remove and Cancel.
fn bad_row_editor(ctx: &Ctx, state: &ImportState, send: &Callback<ImportAction>) -> Option<Html> {
    let (index, form) = state.editing_bad.as_ref()?;
    let index = *index;
    let bad = state.session.as_ref()?.bad_rows().get(index)?;
    let title = format!("Fix Row {}", bad.line);
    let onsubmit = send.reform(|event: SubmitEvent| {
        event.prevent_default();
        ImportAction::SaveBadRow
    });
    let close = send.reform(|()| ImportAction::CancelBadRow);
    let fields = RowField::ALL.into_iter().map(|field| {
        let onchange = send.reform(move |text: String| ImportAction::BadRowField(field, text));
        let class = classes!(bad.has_problem(field.field()).then_some("problem"));
        html! {
            <tr {class}>
                <th>{ field_label(field) }</th>
                <td>{ row_field_input(ctx, "bad", field, field.text(form), onchange) }</td>
            </tr>
        }
    });
    Some(html! {
        <Modal label={title.clone()} on_close={close.clone()}>
            <form class="panel bad-row-editor" {onsubmit}>
                <h2>{ title }</h2>
                <ul class="problems">
                    { for bad.problems.iter().map(|p| html! { <li>{ p.message.clone() }</li> }) }
                </ul>
                <table class="form">{ for fields }</table>
                <div class="buttons">
                    <button type="submit" class="primary">{ "Save" }</button>
                    <button type="button" class="danger"
                        onclick={send.reform(move |_: MouseEvent| ImportAction::RemoveBadRow(index))}>
                        { "Remove" }
                    </button>
                    <button type="button" onclick={close.reform(|_: MouseEvent| ())}>{ "Cancel" }</button>
                </div>
            </form>
        </Modal>
    })
}

/// "Close import": save a copy to a file, discard, or keep working.
fn close_choice(ctx: &Ctx, state: &ImportState, send: &Callback<ImportAction>) -> Html {
    let on_save = {
        let copy = state.export_copy();
        let send = send.clone();
        let notify = ctx.notify.clone();
        Callback::from(move |_: MouseEvent| {
            let Some(copy) = &copy else {
                return;
            };
            match download(&copy.file_name, CSV_MIME, &copy.text) {
                Ok(()) => {
                    send.emit(ImportAction::SavedCopy);
                    notify.emit(Status::success(copy.message.clone()));
                }
                Err(error) => notify.emit(Status::error(&error)),
            }
        })
    };
    let on_discard = send.reform(|_: MouseEvent| ImportAction::Discard);
    let on_cancel = send.reform(|_: MouseEvent| ImportAction::CancelClose);
    let name = state.file_name.clone().unwrap_or_default();
    html! {
        <Modal label="Close Import" on_close={send.reform(|()| ImportAction::CancelClose)}>
            <section class="panel">
                <h2>{ "Close Import" }</h2>
                <p>
                    { format!("Save a copy of the unfinished import of \"{name}\" as a CSV file to finish later, or discard it?") }
                </p>
                <div class="buttons">
                    <button class="primary" onclick={on_save}>{ "Save copy…" }</button>
                    <button class="danger" onclick={on_discard}>{ "Discard" }</button>
                    <button onclick={on_cancel}>{ "Cancel" }</button>
                </div>
            </section>
        </Modal>
    }
}

/// The Edit Row dialog, while a row is being edited before import.
fn row_editor(ctx: &Ctx, state: &ImportState, send: &Callback<ImportAction>) -> Option<Html> {
    let (index, form) = state.editing_row.as_ref()?;
    let line = state.session.as_ref()?.rows().get(*index)?.line;
    let title = format!("Edit Row {line}");
    let onsubmit = send.reform(|event: SubmitEvent| {
        event.prevent_default();
        ImportAction::SaveRow
    });
    let close = send.reform(|()| ImportAction::CancelRow);
    let fields = RowField::ALL.into_iter().map(|field| {
        let onchange = send.reform(move |text: String| ImportAction::RowField(field, text));
        let amount_hint = (field == RowField::Amount)
            .then(|| html! { <small class="note">{ " negative leaves the default account" }</small> });
        html! {
            <tr>
                <th>{ field_label(field) }</th>
                <td>{ row_field_input(ctx, "row", field, field.text(form), onchange) }{ for amount_hint }</td>
            </tr>
        }
    });
    Some(html! {
        <Modal label={title.clone()} on_close={close.clone()}>
            <form class="panel row-editor" {onsubmit}>
                <h2>{ title }</h2>
                <table class="form">{ for fields }</table>
                <div class="buttons">
                    <button type="submit" class="primary">{ "Save row" }</button>
                    <button type="button" onclick={close.reform(|_: MouseEvent| ())}>{ "Cancel" }</button>
                    <span class="hint">{ "Blank accounts are asked about again." }</span>
                </div>
            </form>
        </Modal>
    })
}

/// A preview cell filled in from the user's earlier transactions: the name
/// and the `from history` label.
fn history_cell(name: &str) -> Html {
    html! {
        <td class="from-history">
            { name.to_owned() }
            <small class="note">{ format!(" {FROM_HISTORY}") }</small>
        </td>
    }
}

/// Line | Date | Description | Amount | Category | From | To for every
/// row, each with an Edit button.
fn preview(session: &ImportSession, send: &Callback<ImportAction>) -> Html {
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
            Filled::History(name) => history_cell(&name),
        }
    };
    let category = |index: usize| match session.category(index) {
        FilledCategory::History(name) => history_cell(&name),
        other => html! { <td>{ other.name().to_owned() }</td> },
    };
    html! {
        <section class="panel">
            <h2>{ format!("Preview · {}", plural(session.rows().len(), "row")) }</h2>
            <div class="table-scroll"><table class="sheet">
                <tr>
                    <th class="money">{ "Line" }</th>
                    <th>{ "Date" }</th>
                    <th>{ "Description" }</th>
                    <th class="money">{ "Amount" }</th>
                    <th>{ "Category" }</th>
                    <th>{ "From" }</th>
                    <th>{ "To" }</th>
                    <th></th>
                </tr>
                { for session.rows().iter().enumerate().map(|(index, row)| html! {
                    <tr>
                        <td class="money">{ row.line }</td>
                        <td>{ format_date(row.date) }</td>
                        <td>{ row.memo.clone() }</td>
                        <td class="money">{ row.amount.to_string() }</td>
                        { category(index) }
                        { account(index, Side::From) }
                        { account(index, Side::To) }
                        <td class="actions">
                            <button onclick={send.reform(move |_: MouseEvent| ImportAction::EditRow(index))}>
                                { "Edit" }
                            </button>
                        </td>
                    </tr>
                }) }
            </table></div>
        </section>
    }
}
