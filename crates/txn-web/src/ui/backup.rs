//! Settings page: Back up, Restore, Undo, Automatic backups and Delete all
//! data.
//!
//! Back up downloads the server's backup. Restore reads a chosen file, then
//! asks for the password in a dialog, as Delete all data does (which also
//! offers "Back up first"). The flow is in [`crate::state::backup`].

use chrono::Local;
use txn_core::Backup;
use txn_core::api::{DataReset, RestoreSummary};
use txn_core::auto_backup::{AutoBackup, AutoBackupId};
use txn_core::messages::{
    AUTO_BACKUPS_BUTTON, AUTO_BACKUPS_HINT, AUTO_BACKUPS_TITLE, BACK_UP_BUTTON, DOWNLOAD_BUTTON,
    PASSWORD_LABEL, RESTORE, RESTORE_BUTTON, UNDO, UNDO_BUTTON, data_reset,
};
use txn_core::undo::{UndoPoint, UndoSummary};
use wasm_bindgen_futures::spawn_local;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use super::import::download;
use super::widgets::Modal;
use super::{Ctx, input_value};
use crate::http;
use crate::state::api::ApiRequest;
use crate::state::auto_backups::{
    AutoBackupAction, AutoBackupDialog, download_file, list_request as auto_list_request,
};
use crate::state::backup::{
    BACKUP_MIME, DialogKind, PasswordDialog, backup_file, read_backup, restored_status,
};
use crate::state::status::Status;
use crate::state::undo::{UndoDialog, list_request as undo_list_request, undone_status};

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
    let undo = use_state(|| None::<UndoDialog>);
    let automatic = use_state(|| None::<AutoBackupDialog>);
    // Bumped when the automatic backups dialog opens or closes so a late
    // answer is dropped.
    let auto_generation = use_mut_ref(|| 0_u32);
    // Bumped when the undo dialog opens or closes so a late list is dropped.
    let generation = use_mut_ref(|| 0_u32);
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

    let on_open_undo = {
        let (undo, generation, ctx) = (undo.clone(), generation.clone(), ctx.clone());
        Callback::from(move |_: MouseEvent| {
            *generation.borrow_mut() += 1;
            let ticket = *generation.borrow();
            undo.set(Some(UndoDialog::loading()));
            let (undo, generation, ctx) = (undo.clone(), generation.clone(), ctx.clone());
            spawn_local(async move {
                let result = http::fetch_json::<Vec<UndoPoint>>(&undo_list_request()).await;
                if *generation.borrow() != ticket {
                    return;
                }
                match result {
                    Ok(points) => {
                        let mut loaded = UndoDialog::loading();
                        loaded.loaded(points);
                        undo.set(Some(loaded));
                    }
                    Err(error) => {
                        undo.set(None);
                        ctx.failed(&error);
                    }
                }
            });
        })
    };
    let on_undo_close = {
        let (undo, generation) = (undo.clone(), generation);
        Callback::from(move |()| {
            if undo.as_ref().is_some_and(|open| !open.busy) {
                *generation.borrow_mut() += 1;
                undo.set(None);
            }
        })
    };
    let on_undo_back = {
        let undo = undo.clone();
        Callback::from(move |_: MouseEvent| {
            if let Some(open) = &*undo {
                let mut next = open.clone();
                next.back();
                undo.set(Some(next));
            }
        })
    };
    let on_undo_confirm = {
        let (undo, ctx) = (undo.clone(), ctx.clone());
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let Some(mut next) = (*undo).clone() else {
                return;
            };
            let request = next.begin();
            undo.set(Some(next.clone()));
            let Some(request) = request else {
                return;
            };
            let (undo, ctx) = (undo.clone(), ctx.clone());
            spawn_local(async move {
                match http::fetch_json::<UndoSummary>(&request).await {
                    Ok(summary) => {
                        undo.set(None);
                        ctx.notify.emit(undone_status(&summary));
                        ctx.reload.emit(());
                    }
                    Err(error) => {
                        if next.failed(&error) {
                            undo.set(None);
                            ctx.session_lost.emit(());
                        } else {
                            undo.set(Some(next));
                        }
                    }
                }
            });
        })
    };
    let undo_modal = undo.as_ref().map(|open| {
        let now = Local::now().fixed_offset();
        let body = if let Some(question) = open.confirm_text(now) {
            html! {
                <form onsubmit={on_undo_confirm.clone()}>
                    <p>{ question }</p>
                    if let Some(error) = &open.error {
                        <p class="note error" role="alert">{ error.clone() }</p>
                    }
                    <fieldset disabled={open.busy}>
                        <div class="buttons">
                            <button type="submit" class="primary" aria-busy={open.busy.to_string()}>
                                { UNDO }
                            </button>
                            <button type="button" onclick={on_undo_back.clone()}>{ "Cancel" }</button>
                        </div>
                    </fieldset>
                </form>
            }
        } else {
            let rows = open.rows(now).into_iter().map(|row| {
                let id = row.id;
                let on_choose = {
                    let undo = undo.clone();
                    Callback::from(move |_: MouseEvent| {
                        if let Some(open) = &*undo {
                            let mut next = open.clone();
                            next.choose(id);
                            undo.set(Some(next));
                        }
                    })
                };
                html! {
                    <li class="undo-row">
                        <span class="undo-what">
                            <strong>{ row.label }</strong>
                            <small>
                                { row.time }
                                if let Some(since) = row.since {
                                    { format!(" · {since}") }
                                }
                            </small>
                        </span>
                        <button type="button" onclick={on_choose}>{ UNDO }</button>
                    </li>
                }
            });
            html! {
                <>
                    if open.is_loading() {
                        <p class="note">{ "Loading…" }</p>
                    }
                    if let Some(note) = open.empty_note() {
                        <p class="note">{ note }</p>
                    }
                    if let Some(error) = &open.error {
                        <p class="note error" role="alert">{ error.clone() }</p>
                    }
                    <ul class="undo-list">{ for rows }</ul>
                    <div class="buttons">
                        <button type="button" onclick={on_undo_close.reform(|_: MouseEvent| ())}>
                            { "Close" }
                        </button>
                    </div>
                </>
            }
        };
        html! {
            <Modal label={UNDO} on_close={on_undo_close.clone()}>
                <div class="panel">
                    <h2>{ UNDO }</h2>
                    { body }
                </div>
            </Modal>
        }
    });

    let on_open_automatic = {
        let (automatic, generation, ctx) =
            (automatic.clone(), auto_generation.clone(), ctx.clone());
        Callback::from(move |_: MouseEvent| {
            *generation.borrow_mut() += 1;
            let ticket = *generation.borrow();
            automatic.set(Some(AutoBackupDialog::loading()));
            let (automatic, generation, ctx) = (automatic.clone(), generation.clone(), ctx.clone());
            spawn_local(async move {
                let result = http::fetch_json::<Vec<AutoBackup>>(&auto_list_request()).await;
                if *generation.borrow() != ticket {
                    return;
                }
                match result {
                    Ok(backups) => {
                        let mut loaded = AutoBackupDialog::loading();
                        loaded.loaded(backups);
                        automatic.set(Some(loaded));
                    }
                    Err(error) => {
                        automatic.set(None);
                        ctx.failed(&error);
                    }
                }
            });
        })
    };
    let on_automatic_close = {
        let (automatic, generation) = (automatic.clone(), auto_generation.clone());
        Callback::from(move |()| {
            if automatic.as_ref().is_some_and(|open| open.busy.is_none()) {
                *generation.borrow_mut() += 1;
                automatic.set(None);
            }
        })
    };
    let on_automatic_action = {
        let (automatic, generation, dialog, ctx) = (
            automatic.clone(),
            auto_generation,
            dialog.clone(),
            ctx.clone(),
        );
        Callback::from(move |(id, action): (AutoBackupId, AutoBackupAction)| {
            let Some(mut next) = (*automatic).clone() else {
                return;
            };
            let Some(request) = next.begin(id, action) else {
                return;
            };
            let Some(listed) = next.backup(id).copied() else {
                return;
            };
            automatic.set(Some(next.clone()));
            let ticket = *generation.borrow();
            let (automatic, generation, dialog, ctx) = (
                automatic.clone(),
                generation.clone(),
                dialog.clone(),
                ctx.clone(),
            );
            spawn_local(async move {
                let result = http::fetch_json::<Backup>(&request).await;
                if *generation.borrow() != ticket {
                    return;
                }
                match result {
                    Ok(backup) => {
                        next.finished();
                        match action {
                            AutoBackupAction::Download => {
                                let offset = *Local::now().offset();
                                let file = download_file(&backup, &listed, offset);
                                match download(&file.file_name, BACKUP_MIME, &file.json) {
                                    Ok(()) => ctx.notify.emit(Status::success(file.message)),
                                    Err(error) => ctx.notify.emit(Status::error(&error)),
                                }
                                automatic.set(Some(next));
                            }
                            AutoBackupAction::Restore => {
                                *generation.borrow_mut() += 1;
                                automatic.set(None);
                                dialog.set(Some(PasswordDialog::restore(backup, &ctx.data)));
                            }
                        }
                    }
                    Err(error) => {
                        if next.failed(&error) {
                            automatic.set(None);
                            ctx.session_lost.emit(());
                        } else {
                            automatic.set(Some(next));
                        }
                    }
                }
            });
        })
    };
    let automatic_modal = automatic.as_ref().map(|open| {
        let offset = *Local::now().offset();
        let busy = open.busy;
        let rows = open.rows(offset).into_iter().map(|row| {
            let id = row.id;
            let on_download = on_automatic_action.reform(move |_: MouseEvent| (id, AutoBackupAction::Download));
            let on_restore = on_automatic_action.reform(move |_: MouseEvent| (id, AutoBackupAction::Restore));
            let is = |action| (busy == Some((id, action))).to_string();
            html! {
                <li class="undo-row">
                    <span class="undo-what">{ row.line }</span>
                    <button type="button" onclick={on_download} disabled={busy.is_some()}
                        aria-busy={is(AutoBackupAction::Download)}>{ DOWNLOAD_BUTTON }</button>
                    <button type="button" onclick={on_restore} disabled={busy.is_some()}
                        aria-busy={is(AutoBackupAction::Restore)}>{ RESTORE }</button>
                </li>
            }
        });
        html! {
            <Modal label={AUTO_BACKUPS_TITLE} on_close={on_automatic_close.clone()}>
                <div class="panel">
                    <h2>{ AUTO_BACKUPS_TITLE }</h2>
                    <p class="note">{ AUTO_BACKUPS_HINT }</p>
                    if open.is_loading() {
                        <p class="note">{ "Loading…" }</p>
                    }
                    if let Some(note) = open.empty_note() {
                        <p class="note">{ note }</p>
                    }
                    if let Some(error) = &open.error {
                        <p class="note error" role="alert">{ error.clone() }</p>
                    }
                    <ul class="undo-list">{ for rows }</ul>
                    <div class="buttons">
                        <button type="button" onclick={on_automatic_close.reform(|_: MouseEvent| ())}>
                            { "Close" }
                        </button>
                    </div>
                </div>
            </Modal>
        }
    });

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
                    <button onclick={on_open_undo}>{ UNDO_BUTTON }</button>
                    <button onclick={on_open_automatic}>{ AUTO_BACKUPS_BUTTON }</button>
                </div>
                <p class="note">
                    { "Undo reverses a recent bulk change, such as a merge, a rename or an import." }
                </p>
                <p class="note">{ AUTO_BACKUPS_HINT }</p>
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
            { for undo_modal }
            { for automatic_modal }
        </>
    }
}
