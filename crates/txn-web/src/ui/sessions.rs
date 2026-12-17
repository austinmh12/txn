//! Settings page: the "Signed-in devices" panel.
//!
//! Lists every live session of the user (this browser first, marked) and
//! signs out the others after a browser confirmation (see
//! [`crate::state::sessions`]). The list is fetched when the panel mounts
//! and again after signing out the others.

use chrono::{Local, Offset};
use txn_core::api::{SessionsEnded, SignedInDevice};
use txn_core::messages::{
    NO_OTHER_DEVICES, SIGN_OUT_OTHERS_BUTTON, SIGNED_IN_DEVICES_HINT, SIGNED_IN_DEVICES_TITLE,
};
use wasm_bindgen_futures::spawn_local;
use yew::prelude::*;

use super::{Ctx, confirm};
use crate::http;
use crate::state::sessions::{
    can_sign_out_others, confirm_text, device_rows, list_request, sign_out_others_request,
    signed_out_status,
};

/// Props of [`SessionsSection`].
#[derive(Properties, Clone, PartialEq)]
pub struct SessionsProps {
    /// Shared app context.
    pub ctx: Ctx,
}

/// The Signed-in devices panel.
#[component]
pub fn SessionsSection(props: &SessionsProps) -> Html {
    let devices = use_state(|| None::<Vec<SignedInDevice>>);
    // Bumped to fetch the list again.
    let refresh = use_state(|| 0_u32);
    let busy = use_state(|| false);
    let ctx = &props.ctx;

    {
        let (devices, ctx) = (devices.clone(), ctx.clone());
        use_effect_with(*refresh, move |_| {
            spawn_local(async move {
                match http::fetch_json::<Vec<SignedInDevice>>(&list_request()).await {
                    Ok(loaded) => devices.set(Some(loaded)),
                    Err(error) => ctx.failed(&error),
                }
            });
        });
    }

    let on_sign_out_others = {
        let (ctx, devices, busy) = (ctx.clone(), devices.clone(), busy.clone());
        Callback::from(move |_: MouseEvent| {
            let Some(text) = devices.as_deref().and_then(confirm_text) else {
                return;
            };
            if !confirm(&text) {
                return;
            }
            let (ctx, refresh, busy) = (ctx.clone(), refresh.clone(), busy.clone());
            busy.set(true);
            spawn_local(async move {
                match http::fetch_json::<SessionsEnded>(&sign_out_others_request()).await {
                    Ok(ended) => ctx.notify.emit(signed_out_status(ended.ended)),
                    Err(error) => ctx.failed(&error),
                }
                busy.set(false);
                refresh.set(*refresh + 1);
            });
        })
    };

    let body = devices.as_deref().map(|loaded| {
        let offset = Local::now().offset().fix();
        let items = device_rows(loaded, offset).into_iter().map(|row| {
            html! {
                <li class={classes!("device-row", row.current.then_some("current"))}>
                    <span class="device-what">{ row.line }</span>
                </li>
            }
        });
        let others = can_sign_out_others(loaded);
        html! {
            <>
                <ul class="device-list">{ for items }</ul>
                if !others {
                    <p class="note">{ NO_OTHER_DEVICES }</p>
                }
                <div class="panel-actions">
                    <button class="danger" onclick={on_sign_out_others}
                        disabled={!others || *busy} aria-busy={busy.to_string()}>
                        { SIGN_OUT_OTHERS_BUTTON }
                    </button>
                </div>
            </>
        }
    });

    html! {
        <section class="panel">
            <h2>{ SIGNED_IN_DEVICES_TITLE }</h2>
            <p class="note">{ SIGNED_IN_DEVICES_HINT }</p>
            { for body }
        </section>
    }
}
