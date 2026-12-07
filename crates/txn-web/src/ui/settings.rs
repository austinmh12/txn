//! Settings page: colour theme and deleting all data.
//!
//! Also reads, stores and applies the theme for the app shell. Browser
//! storage can be missing or refuse access (private windows, blocked site
//! data); every such failure quietly falls back to [`Theme::System`] or
//! leaves the choice unsaved.

use txn_core::api::DataReset;
use yew::prelude::*;

use super::{Ctx, confirm};
use crate::state::api::ApiRequest;
use crate::state::settings::reset_prompt;
use crate::state::theme::{THEME_STORAGE_KEY, Theme};

/// The theme saved in browser storage, or [`Theme::System`].
pub fn load_theme() -> Theme {
    let stored = storage().and_then(|storage| storage.get_item(THEME_STORAGE_KEY).ok().flatten());
    Theme::parse(stored.as_deref())
}

/// Saves `theme` in browser storage, if available.
pub fn store_theme(theme: Theme) {
    if let Some(storage) = storage() {
        // An unsaved choice still applies for this visit.
        let _ = storage.set_item(THEME_STORAGE_KEY, theme.value());
    }
}

/// Sets `<html data-theme="...">`, which selects the palette in `style.css`.
pub fn apply_theme(theme: Theme) {
    let root = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.document_element());
    if let Some(root) = root {
        // Failing leaves the previous palette, which is still usable.
        let _ = root.set_attribute("data-theme", theme.value());
    }
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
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
