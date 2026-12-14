//! Settings page: Back up, Restore and Delete all data.
//!
//! Back up downloads the server's backup. Restore reads a chosen file, then
//! asks for the password in a dialog, as Delete all data does (which also
//! offers "Back up first"). The flow is in [`crate::state::backup`].

use txn_core::Backup;
use txn_core::api::{DataReset, RestoreSummary};
use txn_core::messages::{BACK_UP_BUTTON, PASSWORD_LABEL, RESTORE_BUTTON, data_reset};
use wasm_bindgen_futures::spawn_local;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use super::import::download;
use super::widgets::Modal;
use super::{Ctx, input_value};
use crate::http;
use crate::state::api::ApiRequest;
use crate::state::backup::{
    BACKUP_MIME, DialogKind, PasswordDialog, backup_file, read_backup, restored_status,
};
use crate::state::status::Status;

/// Props of [`DataSection`].
#[derive(Properties, Clone, PartialEq)]
pub struct DataSectionProps {
    /// Shared app context.
    pub ctx: Ctx,
    /// Reloads the user's settings after a restore replaced them.
    pub on_restored: Callback<()>,
}

/// Fetches the backup and offers it as a download, reporting in the status line.
fn back_up(ctx: &Ctx) {
    let ctx = ctx.clone();
    spawn_local(async move {
        match http::fetch_json::<Backup>(&ApiRequest::backup()).await {
            Ok(backup) => {
                let file = backup_file(&backup, ctx.today);
                match download(&file.file_name, BACKUP_MIME, &file.json) {
                    Ok(()) => ctx.notify.emit(Status::success(file.message)),
                    Err(error) => ctx.notify.emit(Status::error(&error)),
                }
            }
            Err(error) => ctx.failed(&error),
        }
    });
}

/// The Back up and restore panel, the Delete all data panel and their dialog.
#[component]
pub fn DataSection(props: &DataSectionProps) -> Html {
    let dialog = use_state(|| None::<PasswordDialog>);
    let ctx = &props.ctx;

    let on_back_up = {
        let ctx = ctx.clone();
        Callback::from(move |_: MouseEvent| back_up(&ctx))
    };
    let on_file = {
        let (dialog, ctx) = (dialog.clone(), ctx.clone());
        Callback::from(move |event: Event| {
            let Some(input) = event.target_dyn_into::<HtmlInputElement>() else {
                return;
            };
            let Some(file) = input.files().and_then(|files| files.get(0)) else {
                return;
            };
            // Clear the input so choosing the same file again works.
            input.set_value("");
            let (dialog, ctx) = (dialog.clone(), ctx.clone());
            spawn_local(async move {
                let read = match http::read_text(&file).await {
                    Ok(text) => read_backup(&text),
                    Err(error) => Err(format!("Could not read the file: {error}")),
                };
                match read {
                    Ok(backup) => dialog.set(Some(PasswordDialog::restore(backup, &ctx.data))),
                    Err(error) => ctx.notify.emit(Status::error(&error)),
                }
            });
        })
    };
    let on_delete = {
        let (dialog, ctx) = (dialog.clone(), ctx.clone());
        Callback::from(move |_: MouseEvent| dialog.set(Some(PasswordDialog::delete_all(&ctx.data))))
    };
    let on_cancel = {
        let dialog = dialog.clone();
        Callback::from(move |()| {
            if dialog.as_ref().is_some_and(|open| !open.busy) {
                dialog.set(None);
            }
        })
    };
    let on_password = {
        let dialog = dialog.clone();
        Callback::from(move |event: InputEvent| {
            if let Some(open) = &*dialog {
                let mut next = open.clone();
                next.edit(input_value(&event));
                dialog.set(Some(next));
            }
        })
    };
    let on_submit = {
        let (dialog, ctx, on_restored) = (dialog.clone(), ctx.clone(), props.on_restored.clone());
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let Some(mut next) = (*dialog).clone() else {
                return;
            };
            let request = next.begin();
            dialog.set(Some(next.clone()));
            let Some(request) = request else {
                return;
            };
            let (dialog, ctx, on_restored) = (dialog.clone(), ctx.clone(), on_restored.clone());
            spawn_local(async move {
                let result = match &next.kind {
                    DialogKind::Restore(backup) => http::fetch_json::<RestoreSummary>(&request)
                        .await
                        .map(|summary| restored_status(backup, &summary)),
                    DialogKind::DeleteAll => http::fetch_json::<DataReset>(&request)
                        .await
                        .map(|removed| Status::success(data_reset(&removed))),
                };
                match result {
                    Ok(status) => {
                        dialog.set(None);
                        ctx.notify.emit(status);
                        ctx.reload.emit(());
                        if matches!(next.kind, DialogKind::Restore(_)) {
                            on_restored.emit(());
                        }
                    }
                    Err(error) => {
                        if next.failed(&error) {
                            dialog.set(None);
                            ctx.session_lost.emit(());
                        } else {
                            dialog.set(Some(next));
                        }
                    }
                }
            });
        })
    };
    let on_back_up_first = {
        let (dialog, ctx) = (dialog.clone(), ctx.clone());
        Callback::from(move |_: MouseEvent| {
            if dialog.as_ref().is_some_and(|open| !open.busy) {
                back_up(&ctx);
            }
        })
    };

    let modal = dialog.as_ref().map(|open| {
        let label = open.confirm_label();
        html! {
            <Modal {label} on_close={on_cancel.clone()}>
                <form class="panel" onsubmit={on_submit}>
                    <h2>{ label }</h2>
                    <p>{ open.prompt.clone() }</p>
                    <fieldset disabled={open.busy}>
                        <label for="data-password">
                            { PASSWORD_LABEL }
                            <input id="data-password" type="password" autocomplete="current-password"
                                value={open.password.clone()} oninput={on_password}
                                class={classes!(open.error.is_some().then_some("invalid"))}
                                aria-invalid={open.error.is_some().to_string()} />
                        </label>
                        if let Some(error) = &open.error {
                            <p class="note error" role="alert">{ error.clone() }</p>
                        }
                        <div class="buttons">
                            <button type="submit"
                                class={classes!(if open.offers_backup() { "danger solid" } else { "primary" })}
                                disabled={!open.can_confirm()} aria-busy={open.busy.to_string()}>
                                { label }
                            </button>
                            if open.offers_backup() {
                                <button type="button" onclick={on_back_up_first}>
                                    { PasswordDialog::backup_label() }
                                </button>
                            }
                            <button type="button" onclick={on_cancel.reform(|_: MouseEvent| ())}>
                                { "Cancel" }
                            </button>
                        </div>
                    </fieldset>
                </form>
            </Modal>
        }
    });

    html! {
        <>
            <section class="panel">
                <h2>{ "Back up and restore" }</h2>
                <p class="note">
                    { "A backup is a file with all your transactions, repeats, accounts, categories and \
                       settings. Restoring replaces everything with the file's contents." }
                </p>
                <div class="panel-actions">
                    <button onclick={on_back_up}>{ BACK_UP_BUTTON }</button>
                    <label class="file-button">
                        { RESTORE_BUTTON }
                        <input type="file" accept=".json,application/json" onchange={on_file} />
                    </label>
                </div>
            </section>
            <section class="panel danger-zone">
                <h2>{ "Delete all data" }</h2>
                <p>
                    { "Permanently deletes every transaction, category and account. \
                       The built-in \"Other\" and \"Start\" categories are kept. This cannot be undone." }
                </p>
                <button class="danger solid" onclick={on_delete}>{ "Delete all data" }</button>
            </section>
            { for modal }
        </>
    }
}
