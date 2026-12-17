//! The sign-in page: username, password and "Remember me". There is no
//! server field: the app signs in to the server that served it.
//!
//! An account with two-factor sign-in gets a second step: the authentication
//! code and "Remember this device for 30 days" (the server keeps that device
//! in an `HttpOnly` cookie, so nothing is stored here).
//!
//! The logic lives in [`crate::state::signin`]. On success the server has
//! set the session cookie; the remembered username is saved (or forgotten),
//! the user's settings are loaded and the app is shown.

use txn_core::api::{
    SessionResponse, SettingsResponse, SignInResponse, TwoFactorChallenge, TwoFactorVerify,
};
use txn_core::messages::{
    BACK_BUTTON, CODE_HINT, CODE_LABEL, REMEMBER_DEVICE_LABEL, TWO_FACTOR_TITLE,
};
use txn_core::{Credentials, SignInField, SignInFocus};
use wasm_bindgen_futures::spawn_local;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use super::settings::{forget, store, stored};
use super::{input_checked, input_value};
use crate::http;
use crate::state::api::{ApiError, ApiRequest};
use crate::state::signin::{
    CodeEdit, SIGN_IN_STORAGE_KEY, SignInEdit, SignInState, parse_remembered, remembered_json,
};
use crate::state::status::Status;

/// Props of the sign-in page.
#[derive(Properties, Clone, PartialEq)]
pub struct SignInProps {
    /// Why the page is showing ("Signed out", "Not signed in"), if known.
    pub notice: Option<Status>,
    /// Called with the username (as the server knows it), the user's
    /// settings (with their version) and the recovery codes left (when a
    /// recovery code was used) once the server accepted the sign-in.
    pub on_signed_in: Callback<(String, SettingsResponse, Option<u32>)>,
}

/// What the password step led to.
enum PasswordStep {
    /// Signed in.
    Done(SignedIn),
    /// The account needs a code.
    Code(TwoFactorChallenge),
}

/// A finished sign-in: username, settings and recovery codes left.
type SignedIn = (String, SettingsResponse, Option<u32>);

/// Loads the user's settings once `session` exists. Failing to load them
/// fails the sign-in, so the app never runs (and saves) on settings that
/// aren't the user's.
async fn finish(session: SessionResponse) -> Result<SignedIn, ApiError> {
    let settings = http::fetch_json(&ApiRequest::settings()).await?;
    Ok((session.username, settings, session.recovery_codes_left))
}

/// Signs in with the form's credentials: a session (then the settings are
/// loaded) or a request for a code.
async fn sign_in(credentials: &Credentials) -> Result<PasswordStep, ApiError> {
    match http::fetch_json(&ApiRequest::sign_in(credentials)?).await? {
        SignInResponse::Session(session) => finish(session).await.map(PasswordStep::Done),
        SignInResponse::TwoFactor { two_factor } => Ok(PasswordStep::Code(two_factor)),
    }
}

/// Answers the code step, then loads the settings.
async fn verify(request: &TwoFactorVerify) -> Result<SignedIn, ApiError> {
    let session = http::fetch_json(&ApiRequest::verify_two_factor(request)?).await?;
    finish(session).await
}

/// The sign-in page.
#[component]
pub fn SignInPage(props: &SignInProps) -> Html {
    let state = use_state(|| {
        let remembered = parse_remembered(stored(SIGN_IN_STORAGE_KEY).as_deref());
        SignInState::new(remembered, props.notice.clone())
    });
    let username_ref = use_node_ref();
    let password_ref = use_node_ref();
    let code_ref = use_node_ref();
    {
        // Start in the username, or the password when the username is
        // remembered.
        let refs = (username_ref.clone(), password_ref.clone());
        let focus = state.first_focus();
        use_effect_with((), move |()| {
            let target = match focus {
                SignInFocus::Server | SignInFocus::Username => &refs.0,
                SignInFocus::Password | SignInFocus::Remember => &refs.1,
            };
            if let Some(input) = target.cast::<HtmlInputElement>() {
                // Failing to focus only costs a click.
                let _ = input.focus();
            }
        });
    }

    {
        // The code box takes the cursor when the code step appears, the
        // password when it goes away again.
        let (code_ref, password_ref) = (code_ref.clone(), password_ref.clone());
        let coding = state.code_step().is_some();
        use_effect_with(coding, move |&coding| {
            let target = if coding { &code_ref } else { &password_ref };
            if let Some(input) = target.cast::<HtmlInputElement>() {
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
    let edit_code = {
        let state = state.clone();
        Callback::from(move |change: CodeEdit| {
            let mut next = (*state).clone();
            next.edit_code(change);
            state.set(next);
        })
    };
    // Remembers (or forgets) the username, then hands over to the app.
    let finish_sign_in = {
        let on_signed_in = props.on_signed_in.clone();
        move |form: &txn_core::SignInForm, signed_in: SignedIn| {
            match remembered_json(form) {
                Some(json) => store(SIGN_IN_STORAGE_KEY, &json),
                None => forget(SIGN_IN_STORAGE_KEY),
            }
            on_signed_in.emit(signed_in);
        }
    };
    let onsubmit = {
        let state = state.clone();
        let finish_sign_in = finish_sign_in.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let mut next = (*state).clone();
            let credentials = next.submit();
            state.set(next.clone());
            let Some(credentials) = credentials else {
                return;
            };
            let (state, finish_sign_in) = (state.clone(), finish_sign_in.clone());
            spawn_local(async move {
                match sign_in(&credentials).await {
                    Ok(PasswordStep::Done(signed_in)) => finish_sign_in(&next.form, signed_in),
                    Ok(PasswordStep::Code(challenge)) => {
                        next.challenged(challenge);
                        state.set(next);
                    }
                    Err(error) => {
                        next.failed(&error);
                        state.set(next);
                    }
                }
            });
        })
    };
    let on_code_submit = {
        let state = state.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let mut next = (*state).clone();
            let request = next.submit_code();
            state.set(next.clone());
            let Some(request) = request else {
                return;
            };
            let (state, finish_sign_in) = (state.clone(), finish_sign_in.clone());
            spawn_local(async move {
                match verify(&request).await {
                    Ok(signed_in) => finish_sign_in(&next.form, signed_in),
                    Err(error) => {
                        next.code_failed(&error);
                        state.set(next);
                    }
                }
            });
        })
    };
    let on_back = {
        let state = state.clone();
        Callback::from(move |_: MouseEvent| {
            let mut next = (*state).clone();
            next.back();
            state.set(next);
        })
    };

    let notice = state.notice.as_ref().map(|notice| {
        html! {
            <div class={classes!("sign-in-notice", notice.kind.css_class())} role="status">
                { notice.text.clone() }
            </div>
        }
    });
    if let Some(step) = state.code_step() {
        let invalid = step.invalid.is_some();
        return html! {
            <main class="sign-in">
                <form class="panel sign-in-panel" onsubmit={on_code_submit} novalidate=true>
                    <h2>{ TWO_FACTOR_TITLE }</h2>
                    <fieldset disabled={state.busy}>
                        <label for="sign-in-code">{ CODE_LABEL }</label>
                        <input id="sign-in-code" type="text" ref={code_ref}
                            autocomplete="one-time-code" inputmode="numeric"
                            autocapitalize="off" spellcheck="false"
                            class={classes!(invalid.then_some("invalid"))}
                            aria-invalid={invalid.to_string()}
                            value={step.form.code.clone()}
                            oninput={edit_code.reform(|e: InputEvent| CodeEdit::Code(input_value(&e)))} />
                        <p class="note">{ CODE_HINT }</p>
                        <label class="remember">
                            <input type="checkbox" checked={step.form.remember}
                                onchange={edit_code.reform(|e: Event| CodeEdit::Remember(input_checked(&e)))} />
                            { REMEMBER_DEVICE_LABEL }
                        </label>
                        if let Some(error) = state.code_error_text() {
                            <p class="note error" role="alert">{ error }</p>
                        }
                        { for notice }
                        <div class="buttons">
                            <button type="submit" class="primary" aria-busy={state.busy.to_string()}>
                                { "Sign in" }
                            </button>
                            <button type="button" onclick={on_back}>{ BACK_BUTTON }</button>
                        </div>
                    </fieldset>
                </form>
            </main>
        };
    }

    let form = &state.form;
    let invalid = |field| state.is_invalid(field);
    html! {
        <main class="sign-in">
            <form class="panel sign-in-panel" {onsubmit} novalidate=true>
                <h2>{ "Sign in" }</h2>
                <fieldset disabled={state.busy}>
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
                        class={classes!(invalid(SignInField::Password).then_some("invalid"))}
                        aria-invalid={invalid(SignInField::Password).to_string()}
                        value={form.password.clone()}
                        oninput={edit.reform(|e: InputEvent| SignInEdit::Password(input_value(&e)))} />
                    <label class="remember">
                        <input type="checkbox" checked={form.remember}
                            onchange={edit.reform(|e: Event| SignInEdit::Remember(input_checked(&e)))} />
                        { "Remember me" }
                    </label>
                    <p class="note">{ "Remembers the username on this browser, never the password." }</p>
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
