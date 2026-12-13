//! Settings page: colour theme, start page, sync interval, custom colours,
//! changing the password, signing out and deleting all data.
//!
//! The settings belong to the user and are kept on the server; the app
//! shell loads them at sign-in and saves each change (see
//! [`crate::state::settings`]). This module also applies them to the page
//! and keeps the browser's copy of the theme and colours for `index.html`.
//! Browser storage can be missing or refuse access (private windows,
//! blocked site data); every such failure is quietly ignored.

use txn_core::api::DataReset;
use txn_core::colors::{ColorRole, Palette, Rgb};
use txn_core::details::{MAX_PIE_SLICES, MIN_PIE_SLICES};
use txn_core::settings::UserSettings;
use txn_core::sync::{MAX_MINUTES, MIN_MINUTES, parse_minutes};
use wasm_bindgen_futures::spawn_local;
use web_sys::wasm_bindgen::JsCast;
use yew::prelude::*;

use super::{Ctx, confirm, input_value, select_value};
use crate::http;
use crate::state::api::ApiRequest;
use crate::state::colors::{palette_properties, picker_value};
use crate::state::pages::Page;
use crate::state::settings::{
    LEGACY_STORAGE_KEYS, PasswordEdit, PasswordField, PasswordForm, PasswordOutcome,
    PieSlicesCommit, PieSlicesSetting, SettingsEdit, appearance_cache, pie_slices_commit,
    reset_prompt,
};
use crate::state::status::Status;
use crate::state::sync::SyncSetting;
use crate::state::theme::Theme;

/// Copies `settings`' theme and colours to browser storage for
/// `index.html`'s pre-paint script.
pub fn cache_appearance(settings: &UserSettings) {
    for (key, value) in appearance_cache(settings) {
        store(key, &value);
    }
}

/// Removes what earlier versions kept on the device but the server now
/// holds (start page, sync interval) and the old shared import draft.
pub fn forget_legacy_storage() {
    for key in LEGACY_STORAGE_KEYS {
        forget(key);
    }
}

/// Sets `<html data-theme="...">`, which selects the palette in `style.css`.
pub fn apply_theme(theme: Theme) {
    if let Some(root) = root_element() {
        // Failing leaves the previous palette, which is still usable.
        let _ = root.set_attribute("data-theme", theme.value());
    }
}

/// Sets the custom colours as CSS custom properties on `<html>`, removing
/// those of roles without one so the theme default shows.
pub fn apply_palette(palette: &Palette) {
    let Some(style) = root_element()
        .and_then(|root| root.dyn_into::<web_sys::HtmlElement>().ok())
        .map(|root| root.style())
    else {
        return;
    };
    for property in palette_properties(palette) {
        // Failing leaves the theme default, which is still readable.
        let _ = match property.value {
            Some(value) => style.set_property(property.name, &value),
            None => style.remove_property(property.name).map(drop),
        };
    }
}

/// Whether the browser prefers a dark colour scheme.
pub fn prefers_dark() -> bool {
    web_sys::window()
        .and_then(|window| window.match_media("(prefers-color-scheme: dark)").ok())
        .flatten()
        .is_some_and(|query| query.matches())
}

fn root_element() -> Option<web_sys::Element> {
    web_sys::window()?.document()?.document_element()
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

/// The value stored under `key`, or `None` if there is none or storage is
/// unavailable.
pub fn stored(key: &str) -> Option<String> {
    storage()?.get_item(key).ok().flatten()
}

/// Stores `value` under `key`, if storage is available.
pub fn store(key: &str, value: &str) {
    if let Some(storage) = storage() {
        // An unsaved choice still applies for this visit.
        let _ = storage.set_item(key, value);
    }
}

/// Removes what is stored under `key`, if storage is available.
pub fn forget(key: &str) {
    if let Some(storage) = storage() {
        // Failing leaves the old value, which is only a convenience.
        let _ = storage.remove_item(key);
    }
}

/// Props of the Settings page.
#[derive(Properties, Clone, PartialEq)]
pub struct SettingsProps {
    /// Shared app context.
    pub ctx: Ctx,
    /// The signed-in user's name.
    pub username: AttrValue,
    /// The user's settings as shown.
    pub settings: UserSettings,
    /// Applies a change and saves the settings on the server.
    pub on_edit: Callback<SettingsEdit>,
    /// Applies a change without saving yet (a colour being picked).
    pub on_preview: Callback<SettingsEdit>,
    /// Whether the dark palette is showing (for the colour pickers' defaults).
    pub dark: bool,
    /// The "Sync every … minutes" input and the minutes in use.
    pub sync: SyncSetting,
    /// Text typed in the "Sync every … minutes" input.
    pub on_sync_minutes: Callback<String>,
    /// Signs out and returns to the sign-in page.
    pub on_sign_out: Callback<()>,
}

/// The Settings page.
#[component]
pub fn SettingsPage(props: &SettingsProps) -> Html {
    let theme = Theme::from(props.settings.theme);
    let options = Theme::ALL.iter().map(|&choice| {
        let onchange = props
            .on_edit
            .reform(move |_: Event| SettingsEdit::Theme(choice));
        html! {
            <label class="toggle">
                <input type="radio" name="theme" value={choice.value()}
                    checked={theme == choice} {onchange} />
                { choice.label() }
            </label>
        }
    });
    let start_page = Page::from(props.settings.start_page);
    let start_options = Page::ALL.iter().map(|&page| {
        html! {
            <option value={page.key()} selected={start_page == page}>{ page.label() }</option>
        }
    });
    let on_start_page = props.on_edit.reform(|event: Event| {
        SettingsEdit::StartPage(Page::from_key(Some(&select_value(&event))))
    });
    let on_sync_minutes = props
        .on_sync_minutes
        .reform(|event: InputEvent| input_value(&event));
    // Saved when the input is committed (Enter, leaving it, or the
    // arrows), not on every keystroke; invalid text is not saved.
    let on_sync_commit = {
        let on_edit = props.on_edit.clone();
        Callback::from(move |event: Event| {
            if let Ok(minutes) = parse_minutes(&input_value(&event)) {
                on_edit.emit(SettingsEdit::SyncMinutes(minutes));
            }
        })
    };
    let sync_error = props.sync.error_text();
    let pie_setting = use_state(|| PieSlicesSetting::new(props.settings.pie_slices));
    let on_pie_slices = {
        let pie_setting = pie_setting.clone();
        Callback::from(move |event: InputEvent| {
            let mut next = (*pie_setting).clone();
            next.set_text(input_value(&event));
            pie_setting.set(next);
        })
    };
    // Like the sync input: committed on Enter, leaving it or the arrows.
    let on_pie_commit = {
        let (on_edit, notify) = (props.on_edit.clone(), props.ctx.notify.clone());
        let current = props.settings.pie_slices;
        Callback::from(
            move |event: Event| match pie_slices_commit(&input_value(&event), current) {
                PieSlicesCommit::Save(n) => on_edit.emit(SettingsEdit::PieSlices(n)),
                PieSlicesCommit::Unchanged => {}
                PieSlicesCommit::Invalid(error) => notify.emit(Status::error(&error)),
            },
        )
    };
    let pie_error = pie_setting.error_text();
    let colors = ColorRole::ALL.iter().map(|&role| color_row(props, role));
    let delete_all = {
        let ctx = props.ctx.clone();
        Callback::from(move |_: MouseEvent| {
            if !confirm(&reset_prompt()) {
                return;
            }
            ctx.submit(Ok(ApiRequest::delete_all_data()), |removed: DataReset| {
                txn_core::messages::data_reset(&removed)
            });
        })
    };

    html! {
        <div class="settings narrow">
            <p class="note">
                { "Settings are saved to your account, so the terminal and desktop apps use them too." }
            </p>
            <section class="panel">
                <h2>{ "Theme" }</h2>
                <fieldset class="theme-choice">
                    <legend class="note">{ "System follows your browser's light or dark setting." }</legend>
                    { for options }
                </fieldset>
            </section>
            <section class="panel">
                <h2>{ "Startup tab" }</h2>
                <label class="start-page">
                    { "Open on " }
                    <select onchange={on_start_page}>{ for start_options }</select>
                </label>
            </section>
            <section class="panel">
                <h2>{ "Sync" }</h2>
                <p class="note">
                    { "Reloads everything from the server, so changes made in the other apps show up. \
                       Sync in the tab bar reloads now." }
                </p>
                <label class="sync-minutes">
                    { "Sync every " }
                    <input type="number" min={MIN_MINUTES.to_string()} max={MAX_MINUTES.to_string()}
                        step="1" class={classes!(sync_error.is_some().then_some("invalid"))}
                        aria-invalid={sync_error.is_some().to_string()}
                        value={props.sync.text.clone()} oninput={on_sync_minutes}
                        onchange={on_sync_commit} />
                    { " minutes" }
                </label>
                if let Some(error) = sync_error {
                    <p class="note error">{ error }</p>
                }
            </section>
            <section class="panel">
                <h2>{ "Details pie charts" }</h2>
                <label class="sync-minutes">
                    { "Pie charts show the top " }
                    <input type="number" min={MIN_PIE_SLICES.to_string()} max={MAX_PIE_SLICES.to_string()}
                        step="1" class={classes!(pie_error.is_some().then_some("invalid"))}
                        aria-invalid={pie_error.is_some().to_string()}
                        value={pie_setting.text.clone()} oninput={on_pie_slices}
                        onchange={on_pie_commit} />
                    { " categories or accounts" }
                </label>
                if let Some(error) = pie_error {
                    <p class="note error">{ error }</p>
                }
            </section>
            <section class="panel">
                <h2>{ "Colours" }</h2>
                <p class="note">{ "Reset returns a colour to the light or dark theme default." }</p>
                <table class="color-choice"><tbody>{ for colors }</tbody></table>
            </section>
            <ChangePassword ctx={props.ctx.clone()} />
            <section class="panel">
                <h2>{ "Sign out" }</h2>
                <p class="note">
                    { format!("Signed in as {}. Signing out returns to the sign-in page.", props.username) }
                </p>
                <div class="panel-actions">
                    <button onclick={props.on_sign_out.reform(|_: MouseEvent| ())}>
                        { "Sign out" }
                    </button>
                </div>
            </section>
            <section class="panel danger-zone">
                <h2>{ "Delete all data" }</h2>
                <p>
                    { "Permanently deletes every transaction, bill, category and account. \
                       The built-in \"Other\" and \"Start\" categories are kept. This cannot be undone." }
                </p>
                <button class="danger solid" onclick={delete_all}>{ "Delete all data" }</button>
            </section>
        </div>
    }
}

/// Props of [`ChangePassword`].
#[derive(Properties, Clone, PartialEq)]
pub struct ChangePasswordProps {
    /// Shared app context (status line and lost sessions).
    pub ctx: Ctx,
}

/// The Change password section: current, new and confirm. This session
/// stays signed in; the user's other sessions are signed out by the server.
#[component]
pub fn ChangePassword(props: &ChangePasswordProps) -> Html {
    let form = use_state(PasswordForm::default);
    let edit = {
        let form = form.clone();
        Callback::from(move |change: PasswordEdit| {
            let mut next = (*form).clone();
            next.edit(change);
            form.set(next);
        })
    };
    let onsubmit = {
        let form = form.clone();
        let ctx = props.ctx.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let mut next = (*form).clone();
            let change = next.submit();
            form.set(next.clone());
            let Some(change) = change else {
                return;
            };
            let (form, ctx) = (form.clone(), ctx.clone());
            spawn_local(async move {
                let result = match ApiRequest::change_password(&change) {
                    Ok(request) => http::execute(&request).await,
                    Err(error) => Err(error),
                };
                match next.finished(result.as_ref().copied()) {
                    PasswordOutcome::Changed(status) | PasswordOutcome::Failed(status) => {
                        ctx.notify.emit(status);
                    }
                    PasswordOutcome::SessionLost => {
                        ctx.session_lost.emit(());
                        return;
                    }
                }
                form.set(next);
            });
        })
    };
    let field = |id: &'static str,
                 label: &'static str,
                 which: PasswordField,
                 value: &str,
                 autocomplete: &'static str,
                 make: fn(String) -> PasswordEdit| {
        let invalid = form.is_invalid(which);
        html! {
            <label for={id}>
                { label }
                <input {id} type="password" {autocomplete} value={value.to_owned()}
                    class={classes!(invalid.then_some("invalid"))}
                    aria-invalid={invalid.to_string()}
                    oninput={edit.reform(move |e: InputEvent| make(input_value(&e)))} />
            </label>
        }
    };

    html! {
        <section class="panel">
            <h2>{ "Change password" }</h2>
            <form class="change-password" {onsubmit} novalidate=true>
                <fieldset disabled={form.busy}>
                    { field("password-current", "Current password", PasswordField::Current,
                        &form.current, "current-password", PasswordEdit::Current) }
                    { field("password-new", "New password", PasswordField::New,
                        &form.new, "new-password", PasswordEdit::New) }
                    { field("password-confirm", "Confirm new password", PasswordField::Confirm,
                        &form.confirm, "new-password", PasswordEdit::Confirm) }
                    if let Some(error) = form.error_text() {
                        <p class="note error" role="alert">{ error }</p>
                    }
                    <p class="note">{ "Your other devices will need to sign in again." }</p>
                    <button type="submit" class="primary" aria-busy={form.busy.to_string()}>
                        { "Change password" }
                    </button>
                </fieldset>
            </form>
        </section>
    }
}

/// A colour picker with its label, description and reset button.
fn color_row(props: &SettingsProps, role: ColorRole) -> Html {
    let id = format!("color-{}", role.key());
    // Shown while picking, saved when the picker closes. An unreadable
    // value is ignored rather than resetting the colour.
    let picked = |send: &Callback<SettingsEdit>| {
        let send = send.clone();
        move |value: String| {
            if let Ok(color) = value.parse::<Rgb>() {
                send.emit(SettingsEdit::Color(role, Some(color)));
            }
        }
    };
    let oninput = {
        let preview = picked(&props.on_preview);
        Callback::from(move |event: InputEvent| preview(input_value(&event)))
    };
    let onchange = {
        let save = picked(&props.on_edit);
        Callback::from(move |event: Event| save(input_value(&event)))
    };
    let onreset = props
        .on_edit
        .reform(move |_: MouseEvent| SettingsEdit::Color(role, None));
    let palette: &Palette = &props.settings.colors;
    let custom = palette.get(role).is_some();
    html! {
        <tr>
            <td><label for={id.clone()}>{ role.label() }</label></td>
            <td>
                <input type="color" {id} value={picker_value(palette, role, props.dark)}
                    {oninput} {onchange} />
            </td>
            <td class="note">{ role.description() }</td>
            <td>
                <button onclick={onreset} disabled={!custom}
                    title={format!("Use the theme's {} colour", role.label().to_lowercase())}>
                    { "Reset" }
                </button>
            </td>
        </tr>
    }
}
