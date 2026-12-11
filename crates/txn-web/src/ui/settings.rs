//! Settings page: colour theme, start page, sync interval, custom colours,
//! signing out and deleting all data.
//!
//! Also reads, stores and applies these choices for the app shell. Browser
//! storage can be missing or refuse access (private windows, blocked site
//! data); every such failure quietly falls back to the default or leaves
//! the choice unsaved for this visit.

use txn_core::api::DataReset;
use txn_core::colors::{ColorRole, Palette, Rgb};
use txn_core::sync::{MAX_MINUTES, MIN_MINUTES};
use web_sys::wasm_bindgen::JsCast;
use yew::prelude::*;

use super::{Ctx, confirm, input_value, select_value};
use crate::state::api::ApiRequest;
use crate::state::colors::{
    COLORS_STORAGE_KEY, palette_json, palette_properties, parse_palette, picker_value,
};
use crate::state::pages::{Page, START_PAGE_STORAGE_KEY};
use crate::state::settings::reset_prompt;
use crate::state::sync::{SYNC_MINUTES_STORAGE_KEY, SyncSetting};
use crate::state::theme::{THEME_STORAGE_KEY, Theme};

/// The theme saved in browser storage, or [`Theme::System`].
pub fn load_theme() -> Theme {
    Theme::parse(stored(THEME_STORAGE_KEY).as_deref())
}

/// Saves `theme` in browser storage, if available.
pub fn store_theme(theme: Theme) {
    store(THEME_STORAGE_KEY, theme.value());
}

/// The start page saved in browser storage, or [`Page::Summary`].
pub fn load_start_page() -> Page {
    Page::from_key(stored(START_PAGE_STORAGE_KEY).as_deref())
}

/// Saves `page` as the start page in browser storage, if available.
pub fn store_start_page(page: Page) {
    store(START_PAGE_STORAGE_KEY, page.key());
}

/// The custom colours saved in browser storage, or none.
pub fn load_palette() -> Palette {
    parse_palette(stored(COLORS_STORAGE_KEY).as_deref())
}

/// Saves `palette` in browser storage, if available.
pub fn store_palette(palette: &Palette) {
    store(COLORS_STORAGE_KEY, &palette_json(palette));
}

/// The sync interval saved in browser storage, or the default.
pub fn load_sync_setting() -> SyncSetting {
    SyncSetting::loaded(stored(SYNC_MINUTES_STORAGE_KEY).as_deref())
}

/// Saves the minutes between automatic syncs in browser storage, if
/// available.
pub fn store_sync_minutes(minutes: u32) {
    store(SYNC_MINUTES_STORAGE_KEY, &minutes.to_string());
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
    /// The current theme.
    pub theme: Theme,
    /// Chooses a theme.
    pub on_theme: Callback<Theme>,
    /// Whether the dark palette is showing (for the colour pickers' defaults).
    pub dark: bool,
    /// The page the app opens on.
    pub start_page: Page,
    /// Chooses the start page.
    pub on_start_page: Callback<Page>,
    /// The "Sync every … minutes" input and the minutes in use.
    pub sync: SyncSetting,
    /// Text typed in the "Sync every … minutes" input.
    pub on_sync_minutes: Callback<String>,
    /// The custom colours.
    pub palette: Palette,
    /// Sets a role's colour, or with `None` resets it to the theme default.
    pub on_color: Callback<(ColorRole, Option<Rgb>)>,
    /// Signs out and returns to the sign-in page.
    pub on_sign_out: Callback<()>,
}

/// The Settings page.
#[component]
pub fn SettingsPage(props: &SettingsProps) -> Html {
    let options = Theme::ALL.iter().map(|&theme| {
        let onchange = props.on_theme.reform(move |_: Event| theme);
        html! {
            <label class="toggle">
                <input type="radio" name="theme" value={theme.value()}
                    checked={props.theme == theme} {onchange} />
                { theme.label() }
            </label>
        }
    });
    let start_options = Page::ALL.iter().map(|&page| {
        html! {
            <option value={page.key()} selected={props.start_page == page}>{ page.label() }</option>
        }
    });
    let on_start_page = props
        .on_start_page
        .reform(|event: Event| Page::from_key(Some(&select_value(&event))));
    let on_sync_minutes = props
        .on_sync_minutes
        .reform(|event: InputEvent| input_value(&event));
    let sync_error = props.sync.error_text();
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
                    { "Reloads everything from the database, so changes made in the other apps show up.                        Sync in the tab bar reloads now." }
                </p>
                <label class="sync-minutes">
                    { "Sync every " }
                    <input type="number" min={MIN_MINUTES.to_string()} max={MAX_MINUTES.to_string()}
                        step="1" class={classes!(sync_error.is_some().then_some("invalid"))}
                        aria-invalid={sync_error.is_some().to_string()}
                        value={props.sync.text.clone()} oninput={on_sync_minutes} />
                    { " minutes" }
                </label>
                if let Some(error) = sync_error {
                    <p class="note error">{ error }</p>
                }
            </section>
            <section class="panel">
                <h2>{ "Colours" }</h2>
                <p class="note">{ "Reset returns a colour to the light or dark theme default." }</p>
                <table class="color-choice"><tbody>{ for colors }</tbody></table>
            </section>
            <section class="panel">
                <h2>{ "Sign out" }</h2>
                <p class="note">
                    { "Closes the connection to the database and returns to the sign-in page." }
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

/// A colour picker with its label, description and reset button.
fn color_row(props: &SettingsProps, role: ColorRole) -> Html {
    let id = format!("color-{}", role.key());
    // An unreadable value is ignored rather than resetting the colour.
    let oninput = {
        let on_color = props.on_color.clone();
        Callback::from(move |event: InputEvent| {
            if let Ok(color) = input_value(&event).parse::<Rgb>() {
                on_color.emit((role, Some(color)));
            }
        })
    };
    let onreset = props.on_color.reform(move |_: MouseEvent| (role, None));
    let custom = props.palette.get(role).is_some();
    html! {
        <tr>
            <td><label for={id.clone()}>{ role.label() }</label></td>
            <td>
                <input type="color" {id} value={picker_value(&props.palette, role, props.dark)}
                    {oninput} />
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
