//! Settings page: colour theme, start page, sync interval, custom colours,
//! changing the password and signing out; backing up, restoring and deleting
//! all data are in [`super::backup`].
//!
//! The settings belong to the user and are kept on the server; the app
//! shell loads them at sign-in and saves each change (see
//! [`crate::state::settings`]). This module also applies them to the page
//! and keeps the browser's copy of the theme and colours for `index.html`.
//! Browser storage can be missing or refuse access (private windows,
//! blocked site data); every such failure is quietly ignored.

use txn_core::colors::{ColorRole, Palette, Rgb};
use txn_core::details::{MAX_PIE_SLICES, MIN_PIE_SLICES};
use txn_core::messages::{
    AMOUNT_WORDS_HINT, AMOUNT_WORDS_LABEL, TRACK_NEW_ACCOUNTS_HINT, TRACK_NEW_ACCOUNTS_LABEL,
    UPCOMING_DAYS_HINT, UPCOMING_DAYS_LABEL, UPCOMING_DAYS_UNIT,
};
use txn_core::settings::MAX_UPCOMING_DAYS;
use txn_core::settings::{StartPage, UserSettings};
use wasm_bindgen_futures::spawn_local;
use web_sys::wasm_bindgen::JsCast;
use yew::prelude::*;

use super::backup::DataSection;
use super::sessions::SessionsSection;
use super::two_factor::TwoFactorSection;
use super::{Ctx, input_checked, input_value, select_value};
use crate::http;
use crate::state::api::ApiRequest;
use crate::state::colors::{palette_properties, picker_value};
use crate::state::pages::Page;
use crate::state::settings::{
    AmountWordsCommit, AmountWordsSetting, LEGACY_STORAGE_KEYS, PasswordEdit, PasswordField,
    PasswordForm, PasswordOutcome, PieSlicesCommit, PieSlicesSetting, SettingsEdit,
    UpcomingDaysCommit, UpcomingDaysSetting, amount_words_commit, appearance_cache,
    pie_slices_commit, upcoming_days_commit,
};
use crate::state::status::Status;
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
    /// Signs out and returns to the sign-in page.
    pub on_sign_out: Callback<()>,
    /// Reloads the user's settings after a restore replaced them.
    pub on_restored: Callback<()>,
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
    let start_options = StartPage::ALL.into_iter().map(Page::from).map(|page| {
        html! {
            <option value={page.key()} selected={start_page == page}>{ page.label() }</option>
        }
    });
    let on_start_page = props.on_edit.reform(|event: Event| {
        SettingsEdit::StartPage(Page::from_key(Some(&select_value(&event))))
    });
    let pie_setting = use_state(|| PieSlicesSetting::new(props.settings.pie_slices));
    // While the input has focus, a count changed on another device must not
    // overwrite what is being typed.
    let pie_editing = use_mut_ref(|| false);
    let on_pie_focus = {
        let pie_editing = pie_editing.clone();
        Callback::from(move |_: FocusEvent| *pie_editing.borrow_mut() = true)
    };
    let on_pie_blur = {
        let pie_editing = pie_editing.clone();
        Callback::from(move |_: FocusEvent| *pie_editing.borrow_mut() = false)
    };
    {
        let pie_setting = pie_setting.clone();
        use_effect_with(props.settings.pie_slices, move |&slices| {
            let mut next = (*pie_setting).clone();
            if next.follow(slices, *pie_editing.borrow()) {
                pie_setting.set(next);
            }
        });
    }
    let on_pie_slices = {
        let pie_setting = pie_setting.clone();
        Callback::from(move |event: InputEvent| {
            let mut next = (*pie_setting).clone();
            next.set_text(input_value(&event));
            pie_setting.set(next);
        })
    };
    // Committed on Enter, leaving it or the arrows.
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
    let words_setting = use_state(|| AmountWordsSetting::new(&props.settings.amount_words));
    // As with the pie count: words changed on another device must not
    // overwrite what is being typed.
    let words_editing = use_mut_ref(|| false);
    let on_words_focus = {
        let words_editing = words_editing.clone();
        Callback::from(move |_: FocusEvent| *words_editing.borrow_mut() = true)
    };
    let on_words_blur = {
        let words_editing = words_editing.clone();
        Callback::from(move |_: FocusEvent| *words_editing.borrow_mut() = false)
    };
    {
        let words_setting = words_setting.clone();
        use_effect_with(props.settings.amount_words.clone(), move |words| {
            let mut next = (*words_setting).clone();
            if next.follow(words, *words_editing.borrow()) {
                words_setting.set(next);
            }
        });
    }
    let on_words_input = {
        let words_setting = words_setting.clone();
        Callback::from(move |event: InputEvent| {
            let mut next = (*words_setting).clone();
            next.set_text(input_value(&event));
            words_setting.set(next);
        })
    };
    // Committed when the box changes (Enter or leaving it).
    let on_words_commit = {
        let (on_edit, notify) = (props.on_edit.clone(), props.ctx.notify.clone());
        let current = props.settings.amount_words.clone();
        Callback::from(move |event: Event| {
            match amount_words_commit(&input_value(&event), &current) {
                AmountWordsCommit::Save(words) => on_edit.emit(SettingsEdit::AmountWords(words)),
                AmountWordsCommit::Unchanged => {}
                AmountWordsCommit::Invalid(error) => notify.emit(Status::error(&error)),
            }
        })
    };
    let days_setting = use_state(|| UpcomingDaysSetting::new(props.settings.upcoming_days));
    // As with the pie count: days changed on another device must not
    // overwrite what is being typed.
    let days_editing = use_mut_ref(|| false);
    let on_days_focus = {
        let days_editing = days_editing.clone();
        Callback::from(move |_: FocusEvent| *days_editing.borrow_mut() = true)
    };
    let on_days_blur = {
        let days_editing = days_editing.clone();
        Callback::from(move |_: FocusEvent| *days_editing.borrow_mut() = false)
    };
    {
        let days_setting = days_setting.clone();
        use_effect_with(props.settings.upcoming_days, move |&days| {
            let mut next = (*days_setting).clone();
            if next.follow(days, *days_editing.borrow()) {
                days_setting.set(next);
            }
        });
    }
    let on_days_input = {
        let days_setting = days_setting.clone();
        Callback::from(move |event: InputEvent| {
            let mut next = (*days_setting).clone();
            next.set_text(input_value(&event));
            days_setting.set(next);
        })
    };
    // Committed when the box changes (Enter, leaving it or the arrows).
    let on_days_commit = {
        let (on_edit, notify) = (props.on_edit.clone(), props.ctx.notify.clone());
        let current = props.settings.upcoming_days;
        Callback::from(move |event: Event| {
            match upcoming_days_commit(&input_value(&event), current) {
                UpcomingDaysCommit::Save(days) => on_edit.emit(SettingsEdit::UpcomingDays(days)),
                UpcomingDaysCommit::Unchanged => {}
                UpcomingDaysCommit::Invalid(error) => notify.emit(Status::error(&error)),
            }
        })
    };
    let days_error = days_setting.error_text();
    let on_track_new_accounts = props
        .on_edit
        .reform(|event: Event| SettingsEdit::TrackNewAccounts(input_checked(&event)));
    let words_error = words_setting.error_text();
    let pie_error = pie_setting.error_text();
    let colors = ColorRole::ALL.iter().map(|&role| color_row(props, role));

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
                    { "Changes made in the other apps show up within about 30 seconds. \
                       Sync in the tab bar reloads everything now." }
                </p>
            </section>
            <section class="panel">
                <h2>{ "Details pie charts" }</h2>
                <label class="sync-minutes">
                    { "Pie charts show the top " }
                    <input type="number" min={MIN_PIE_SLICES.to_string()} max={MAX_PIE_SLICES.to_string()}
                        step="1" class={classes!(pie_error.is_some().then_some("invalid"))}
                        aria-invalid={pie_error.is_some().to_string()}
                        value={pie_setting.text.clone()} oninput={on_pie_slices} onfocus={on_pie_focus} onblur={on_pie_blur}
                        onchange={on_pie_commit} />
                    { " categories or accounts" }
                </label>
                if let Some(error) = pie_error {
                    <p class="note error">{ error }</p>
                }
            </section>
            <section class="panel">
                <h2>{ "Matching transactions" }</h2>
                <label class="amount-words">
                    { AMOUNT_WORDS_LABEL }
                    <input type="text" placeholder="PayPal, Venmo"
                        class={classes!(words_error.is_some().then_some("invalid"))}
                        aria-invalid={words_error.is_some().to_string()}
                        value={words_setting.text.clone()} oninput={on_words_input}
                        onfocus={on_words_focus} onblur={on_words_blur}
                        onchange={on_words_commit} />
                </label>
                <p class="note">{ AMOUNT_WORDS_HINT }</p>
                if let Some(error) = words_error {
                    <p class="note error">{ error }</p>
                }
            </section>
            <section class="panel">
                <h2>{ "Upcoming Transactions" }</h2>
                <label class="upcoming-days">
                    { format!("{UPCOMING_DAYS_LABEL} ") }
                    <input type="number" min="1" max={MAX_UPCOMING_DAYS.to_string()} step="1"
                        placeholder="all"
                        class={classes!(days_error.is_some().then_some("invalid"))}
                        aria-invalid={days_error.is_some().to_string()}
                        value={days_setting.text.clone()} oninput={on_days_input}
                        onfocus={on_days_focus} onblur={on_days_blur}
                        onchange={on_days_commit} />
                    { format!(" {UPCOMING_DAYS_UNIT}") }
                </label>
                <p class="note">{ UPCOMING_DAYS_HINT }</p>
                if let Some(error) = days_error {
                    <p class="note error">{ error }</p>
                }
            </section>
            <section class="panel">
                <h2>{ "New accounts" }</h2>
                <label class="track-new-accounts">
                    <input type="checkbox" checked={props.settings.track_new_accounts}
                        onchange={on_track_new_accounts} />
                    { TRACK_NEW_ACCOUNTS_LABEL }
                </label>
                <p class="note">{ TRACK_NEW_ACCOUNTS_HINT }</p>
            </section>
            <section class="panel">
                <h2>{ "Colours" }</h2>
                <p class="note">{ "Reset returns a colour to the light or dark theme default." }</p>
                <table class="color-choice"><tbody>{ for colors }</tbody></table>
            </section>
            <ChangePassword ctx={props.ctx.clone()} />
            <TwoFactorSection ctx={props.ctx.clone()} username={props.username.clone()} />
            <SessionsSection ctx={props.ctx.clone()} />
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
            <DataSection ctx={props.ctx.clone()} on_restored={props.on_restored.clone()} />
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
