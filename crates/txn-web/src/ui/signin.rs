//! The sign-in page: server address, username, password and "Remember me".
//!
//! The logic lives in [`crate::state::signin`]. On success the server has
//! set the session cookie; the remembered address and username are saved
//! (or forgotten) and the app is shown.

use txn_core::{Credentials, SignInField, SignInFocus};
use wasm_bindgen_futures::spawn_local;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use super::settings::{forget, store, stored};
use super::{input_checked, input_value};
use crate::http;
use crate::state::api::ApiRequest;
use crate::state::signin::{
    SIGN_IN_STORAGE_KEY, SignInEdit, SignInState, parse_remembered, remembered_json,
};
use crate::state::status::Status;

/// Props of the sign-in page.
#[derive(Properties, Clone, PartialEq)]
pub struct SignInProps {
    /// Why the page is showing ("Signed out", "Not signed in"), if known.
    pub notice: Option<Status>,
    /// Called with the credentials once the server accepted them.
    pub on_signed_in: Callback<Credentials>,
}

/// The sign-in page.
#[component]
pub fn SignInPage(props: &SignInProps) -> Html {
    let state = use_state(|| {
        let remembered = parse_remembered(stored(SIGN_IN_STORAGE_KEY).as_deref());
        SignInState::new(remembered, props.notice.clone())
    });
    let host_ref = use_node_ref();
    let username_ref = use_node_ref();
    let password_ref = use_node_ref();
    {
        // Start in the first blank field (Password when the rest is
        // remembered).
        let refs = (host_ref.clone(), username_ref.clone(), password_ref.clone());
        let focus = state.form.first_empty_field();
        use_effect_with((), move |()| {
            let target = match focus {
                SignInFocus::Host => &refs.0,
                SignInFocus::Username => &refs.1,
                SignInFocus::Password | SignInFocus::Remember => &refs.2,
            };
            if let Some(input) = target.cast::<HtmlInputElement>() {
                // Failing to focus only costs a click.
                let _ = input.focus();
            }
        });
    }

    let edit = {
        let state = state.clone();
        Callback::from(move |change: SignInEdit| {
            let mut next = (*state).clone();
            next.edit(change);
            state.set(next);
        })
    };
    let onsubmit = {
        let state = state.clone();
        let on_signed_in = props.on_signed_in.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let mut next = (*state).clone();
            let credentials = next.submit();
            state.set(next.clone());
            let Some(credentials) = credentials else {
                return;
            };
            let (state, on_signed_in) = (state.clone(), on_signed_in.clone());
            spawn_local(async move {
                let result = match ApiRequest::sign_in(&credentials) {
                    Ok(request) => http::execute(&request).await,
                    Err(error) => Err(error),
                };
                match result {
                    Ok(()) => {
                        match remembered_json(&next.form, &credentials) {
                            Some(json) => store(SIGN_IN_STORAGE_KEY, &json),
                            None => forget(SIGN_IN_STORAGE_KEY),
                        }
                        on_signed_in.emit(credentials);
                    }
                    Err(error) => {
                        next.failed(&error);
                        state.set(next);
                    }
                }
            });
        })
    };

    let form = &state.form;
    let invalid = |field| state.is_invalid(field);
    let notice = state.notice.as_ref().map(|notice| {
        html! {
            <div class={classes!("sign-in-notice", notice.kind.css_class())} role="status">
                { notice.text.clone() }
            </div>
        }
    });
    html! {
        <main class="sign-in">
            <form class="panel sign-in-panel" {onsubmit} novalidate=true>
                <h2>{ "Sign in" }</h2>
                <fieldset disabled={state.busy}>
                    <label for="sign-in-host">{ "Server" }</label>
                    <input id="sign-in-host" type="text" ref={host_ref}
                        placeholder="localhost" autocomplete="url" spellcheck="false"
                        class={classes!(invalid(SignInField::Host).then_some("invalid"))}
                        aria-invalid={invalid(SignInField::Host).to_string()}
                        value={form.host.clone()}
                        oninput={edit.reform(|e: InputEvent| SignInEdit::Host(input_value(&e)))} />
                    <label for="sign-in-username">{ "Username" }</label>
                    <input id="sign-in-username" type="text" ref={username_ref}
                        autocomplete="username" spellcheck="false"
                        class={classes!(invalid(SignInField::Username).then_some("invalid"))}
                        aria-invalid={invalid(SignInField::Username).to_string()}
                        value={form.username.clone()}
                        oninput={edit.reform(|e: InputEvent| SignInEdit::Username(input_value(&e)))} />
                    <label for="sign-in-password">{ "Password" }</label>
                    <input id="sign-in-password" type="password" ref={password_ref}
                        autocomplete="current-password"
                        value={form.password.clone()}
                        oninput={edit.reform(|e: InputEvent| SignInEdit::Password(input_value(&e)))} />
                    <label class="remember">
                        <input type="checkbox" checked={form.remember}
                            onchange={edit.reform(|e: Event| SignInEdit::Remember(input_checked(&e)))} />
                        { "Remember me" }
                    </label>
                    <p class="note">{ "Remembers the server and username, never the password." }</p>
                    if let Some(error) = state.error_text() {
                        <p class="note error" role="alert">{ error }</p>
                    }
                    { for notice }
                    <button type="submit" class="primary" aria-busy={state.busy.to_string()}>
                        { "Sign in" }
                    </button>
                </fieldset>
            </form>
        </main>
    }
}
