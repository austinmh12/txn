//! Settings page: the "Two-factor sign-in" panel.
//!
//! Shows whether two-factor sign-in is on, the Set up… / Turn off… / New
//! recovery codes… buttons (one password dialog, see
//! [`crate::state::two_factor`]) and the remembered devices with Forget and
//! Forget all. The device list and status are fetched when the panel mounts
//! and again after every change.

use txn_core::DeviceId;
use txn_core::api::{RecoveryCodes, TwoFactorSetup, TwoFactorStatus};
use txn_core::messages::{
    ALL_DEVICES_FORGOTTEN, CODE_LABEL, COPY_CODES_BUTTON, FORGET_ALL_DEVICES_BUTTON,
    FORGET_DEVICE_BUTTON, NEW_RECOVERY_CODES_BUTTON, NO_REMEMBERED_DEVICES, PASSWORD_LABEL,
    RECOVERY_CODES_FILE_NAME, REMEMBERED_DEVICES_TITLE, SAVE_CODES_BUTTON, SAVED_CODES_BUTTON,
    SECRET_KEY_LABEL, SET_UP_TWO_FACTOR_BUTTON, SETUP_CODE_HINT, TURN_OFF_TWO_FACTOR_BUTTON,
    TWO_FACTOR_TITLE,
};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use yew::prelude::*;

use super::import::download;
use super::widgets::Modal;
use super::{Ctx, input_value};
use crate::http;
use crate::state::api::ApiRequest;
use crate::state::status::Status;
use crate::state::two_factor::{
    CODES_COPIED, Flow, QrImage, Reply, TwoFactorDialog, device_rows, forget_all_request,
    forget_request, forgot_status, status_line,
};

/// Props of [`TwoFactorSection`].
#[derive(Properties, Clone, PartialEq)]
pub struct TwoFactorProps {
    /// Shared app context.
    pub ctx: Ctx,
    /// The signed-in user's name (for the recovery codes file).
    pub username: AttrValue,
}

/// The QR code as an inline SVG: black modules on a white square, so the
/// light border stays light in the dark theme.
fn qr_view(image: &QrImage) -> Html {
    let size = image.size.to_string();
    html! {
        <svg class="qr" viewBox={format!("0 0 {size} {size}")} role="img"
            aria-label="QR code for your authenticator app" shape-rendering="crispEdges">
            <rect width={size.clone()} height={size} fill="#fff" />
            <path d={image.path.clone()} fill="#000" />
        </svg>
    }
}

/// Puts `text` on the clipboard.
async fn copy_to_clipboard(text: &str) -> Result<(), String> {
    let clipboard = web_sys::window()
        .map(|window| window.navigator().clipboard())
        .ok_or("Could not copy: no window")?;
    JsFuture::from(clipboard.write_text(text))
        .await
        .map(drop)
        .map_err(|error| format!("Could not copy: {error:?}"))
}

/// The Two-factor sign-in panel and its dialog.
#[component]
pub fn TwoFactorSection(props: &TwoFactorProps) -> Html {
    let status = use_state(|| None::<TwoFactorStatus>);
    // Bumped to fetch the status again.
    let refresh = use_state(|| 0_u32);
    let dialog = use_state(|| None::<TwoFactorDialog>);
    let ctx = &props.ctx;

    {
        let (status, ctx) = (status.clone(), ctx.clone());
        use_effect_with(*refresh, move |_| {
            spawn_local(async move {
                match http::fetch_json::<TwoFactorStatus>(&ApiRequest::two_factor_status()).await {
                    Ok(loaded) => status.set(Some(loaded)),
                    Err(error) => ctx.failed(&error),
                }
            });
        });
    }
    let reload = Callback::from(move |()| refresh.set(*refresh + 1));

    let open = |flow: Flow| {
        let dialog = dialog.clone();
        Callback::from(move |_: MouseEvent| dialog.set(Some(TwoFactorDialog::new(flow))))
    };
    let on_close = {
        let dialog = dialog.clone();
        Callback::from(move |()| {
            // The recovery codes are shown once: only "I've saved them" closes
            // that step.
            if dialog
                .as_ref()
                .is_some_and(|open| !open.busy && open.codes().is_none())
            {
                dialog.set(None);
            }
        })
    };
    let on_done = {
        let dialog = dialog.clone();
        Callback::from(move |_: MouseEvent| dialog.set(None))
    };
    let on_password = {
        let dialog = dialog.clone();
        Callback::from(move |event: InputEvent| {
            if let Some(open) = &*dialog {
                let mut next = open.clone();
                next.edit_password(input_value(&event));
                dialog.set(Some(next));
            }
        })
    };
    let on_code = {
        let dialog = dialog.clone();
        Callback::from(move |event: InputEvent| {
            if let Some(open) = &*dialog {
                let mut next = open.clone();
                next.edit_code(input_value(&event));
                dialog.set(Some(next));
            }
        })
    };
    let on_submit =
        {
            let (dialog, ctx, reload) = (dialog.clone(), ctx.clone(), reload.clone());
            Callback::from(move |event: SubmitEvent| {
                event.prevent_default();
                let Some(mut next) = (*dialog).clone() else {
                    return;
                };
                let call = next.begin();
                dialog.set(Some(next.clone()));
                let Some(call) = call else {
                    return;
                };
                let (dialog, ctx, reload) = (dialog.clone(), ctx.clone(), reload.clone());
                spawn_local(async move {
                    // `Ok(true)`: the dialog goes on (next step); `Ok(false)`: done.
                    let result =
                        match call.reply {
                            Reply::Setup => http::fetch_json::<TwoFactorSetup>(&call.request)
                                .await
                                .map(|setup| {
                                    next.setup_received(&setup);
                                    true
                                }),
                            Reply::Codes => http::fetch_json::<RecoveryCodes>(&call.request)
                                .await
                                .map(|codes| {
                                    ctx.notify.emit(next.codes_received(&codes));
                                    true
                                }),
                            Reply::Nothing => http::execute(&call.request).await.map(|()| {
                                ctx.notify.emit(next.turned_off());
                                false
                            }),
                        };
                    match result {
                        Ok(goes_on) => {
                            dialog.set(goes_on.then_some(next));
                            // Setting up only changes the status once it is on.
                            if call.reply != Reply::Setup {
                                reload.emit(());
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
    let on_copy = {
        let (dialog, ctx) = (dialog.clone(), ctx.clone());
        Callback::from(move |_: MouseEvent| {
            let Some(open) = &*dialog else {
                return;
            };
            let (text, ctx) = (open.copy_text(), ctx.clone());
            spawn_local(async move {
                match copy_to_clipboard(&text).await {
                    Ok(()) => ctx.notify.emit(Status::success(CODES_COPIED)),
                    Err(error) => ctx.notify.emit(Status::error(&error)),
                }
            });
        })
    };
    let on_save = {
        let (dialog, ctx, username) = (dialog.clone(), ctx.clone(), props.username.clone());
        Callback::from(move |_: MouseEvent| {
            let Some(open) = &*dialog else {
                return;
            };
            let text = open.file_text(&username);
            if let Err(error) =
                download(RECOVERY_CODES_FILE_NAME, "text/plain;charset=utf-8", &text)
            {
                ctx.notify.emit(Status::error(&error));
            }
        })
    };

    let forget = |id: DeviceId, label: String| {
        let (ctx, reload) = (ctx.clone(), reload.clone());
        Callback::from(move |_: MouseEvent| {
            let (ctx, reload, label) = (ctx.clone(), reload.clone(), label.clone());
            spawn_local(async move {
                match http::execute(&forget_request(id)).await {
                    Ok(()) => {
                        ctx.notify.emit(forgot_status(&label));
                        reload.emit(());
                    }
                    Err(error) => ctx.failed(&error),
                }
            });
        })
    };
    let on_forget_all = {
        let (ctx, reload) = (ctx.clone(), reload.clone());
        Callback::from(move |_: MouseEvent| {
            let (ctx, reload) = (ctx.clone(), reload.clone());
            spawn_local(async move {
                match http::execute(&forget_all_request()).await {
                    Ok(()) => {
                        ctx.notify.emit(Status::success(ALL_DEVICES_FORGOTTEN));
                        reload.emit(());
                    }
                    Err(error) => ctx.failed(&error),
                }
            });
        })
    };

    let modal = dialog.as_ref().map(|open| {
        let title = open.title();
        let body = if let Some(codes) = open.codes() {
            html! {
                <>
                    <ul class="recovery-codes">
                        { for codes.iter().map(|code| html! { <li><code>{ code.clone() }</code></li> }) }
                    </ul>
                    <div class="buttons">
                        <button type="button" onclick={on_copy.clone()}>{ COPY_CODES_BUTTON }</button>
                        <button type="button" onclick={on_save.clone()}>{ SAVE_CODES_BUTTON }</button>
                        <button type="button" class="primary" onclick={on_done.clone()}>
                            { SAVED_CODES_BUTTON }
                        </button>
                    </div>
                </>
            }
        } else {
            let fields = if let Some(scan) = open.scan() {
                html! {
                    <>
                        { match &scan.qr {
                            Ok(image) => qr_view(image),
                            Err(error) => html! { <p class="note error">{ error.clone() }</p> },
                        } }
                        <p class="secret-key">
                            <span>{ SECRET_KEY_LABEL }</span>
                            <code>{ scan.key.clone() }</code>
                        </p>
                        <label for="two-factor-code">
                            { CODE_LABEL }
                            <input id="two-factor-code" type="text" autocomplete="one-time-code"
                                inputmode="numeric" autocapitalize="off" spellcheck="false"
                                value={open.code.clone()} oninput={on_code.clone()}
                                class={classes!(open.error.is_some().then_some("invalid"))}
                                aria-invalid={open.error.is_some().to_string()} />
                        </label>
                        <p class="note">{ SETUP_CODE_HINT }</p>
                    </>
                }
            } else {
                html! {
                    <label for="two-factor-password">
                        { PASSWORD_LABEL }
                        <input id="two-factor-password" type="password"
                            autocomplete="current-password"
                            value={open.password.clone()} oninput={on_password.clone()}
                            class={classes!(open.error.is_some().then_some("invalid"))}
                            aria-invalid={open.error.is_some().to_string()} />
                    </label>
                }
            };
            html! {
                <fieldset disabled={open.busy}>
                    { fields }
                    if let Some(error) = &open.error {
                        <p class="note error" role="alert">{ error.clone() }</p>
                    }
                    <div class="buttons">
                        <button type="submit"
                            class={classes!(if open.is_danger() { "danger solid" } else { "primary" })}
                            disabled={!open.can_confirm()} aria-busy={open.busy.to_string()}>
                            { open.confirm_label() }
                        </button>
                        <button type="button" onclick={on_close.reform(|_: MouseEvent| ())}>
                            { "Cancel" }
                        </button>
                    </div>
                </fieldset>
            }
        };
        html! {
            <Modal key={open.step_key()} label={title} on_close={on_close.clone()}>
                <form class="panel two-factor-dialog" onsubmit={on_submit.clone()} novalidate=true>
                    <h2>{ title }</h2>
                    <p>{ open.prompt() }</p>
                    { body }
                </form>
            </Modal>
        }
    });

    let details = status.as_ref().map(|loaded| {
        let rows = device_rows(loaded);
        let buttons = if loaded.enabled {
            html! {
                <>
                    <button onclick={open(Flow::NewCodes)}>{ NEW_RECOVERY_CODES_BUTTON }</button>
                    <button class="danger" onclick={open(Flow::TurnOff)}>
                        { TURN_OFF_TWO_FACTOR_BUTTON }
                    </button>
                </>
            }
        } else {
            html! { <button onclick={open(Flow::SetUp)}>{ SET_UP_TWO_FACTOR_BUTTON }</button> }
        };
        let list = if loaded.enabled {
            let items = rows.into_iter().map(|row| {
                let on_forget = forget(row.id, row.label.clone());
                html! {
                    <li class="device-row">
                        <span class="device-what">{ row.line }</span>
                        <button type="button" onclick={on_forget}>{ FORGET_DEVICE_BUTTON }</button>
                    </li>
                }
            });
            html! {
                <>
                    <h3>{ REMEMBERED_DEVICES_TITLE }</h3>
                    if loaded.devices.is_empty() {
                        <p class="note">{ NO_REMEMBERED_DEVICES }</p>
                    } else {
                        <ul class="device-list">{ for items }</ul>
                        <div class="panel-actions">
                            <button onclick={on_forget_all}>{ FORGET_ALL_DEVICES_BUTTON }</button>
                        </div>
                    }
                </>
            }
        } else {
            html! {}
        };
        html! {
            <>
                <p>{ status_line(loaded) }</p>
                <div class="panel-actions">{ buttons }</div>
                { list }
            </>
        }
    });

    html! {
        <section class="panel">
            <h2>{ TWO_FACTOR_TITLE }</h2>
            { for details }
            { for modal }
        </section>
    }
}
