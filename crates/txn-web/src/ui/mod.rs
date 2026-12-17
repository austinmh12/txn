//! Yew components. They only render state and forward events; the logic
//! lives in [`crate::state`].

pub mod accounts;
pub mod app;
pub mod backup;
pub mod categories;
pub mod details;
pub mod entry;
pub mod import;
pub mod lookahead;
pub mod month_picker;
pub mod reconcile;
pub mod repeats;
pub mod sessions;
pub mod settings;
pub mod signin;
pub mod summary;
pub mod transactions;
pub mod two_factor;
pub mod widgets;

use std::rc::Rc;

use chrono::NaiveDate;
use serde::de::DeserializeOwned;
use txn_core::Snapshot;
use txn_core::bulk::AmountRule;
use wasm_bindgen_futures::spawn_local;
use web_sys::{HtmlInputElement, HtmlSelectElement};
use yew::prelude::*;

use crate::http;
use crate::state::api::{ApiError, ApiRequest};
use crate::state::error::UiError;
use crate::state::pages::Page;
use crate::state::status::Status;

/// What every page needs from the app shell.
#[derive(Clone, PartialEq)]
pub struct Ctx {
    /// Server data as last loaded.
    pub data: Rc<Snapshot>,
    /// The user's "match the amount too" rule, built from their settings.
    pub rule: Rc<AmountRule>,
    /// The browser's current date.
    pub today: NaiveDate,
    /// Shows a message in the status line.
    pub notify: Callback<Status>,
    /// Reloads all data from the server.
    pub reload: Callback<()>,
    /// Returns to the sign-in page because the server forgot the session.
    pub session_lost: Callback<()>,
    /// Switches to a page (checklist and empty-state buttons).
    pub on_go: Callback<Page>,
}

/// Props of a page component.
#[derive(Properties, Clone, PartialEq)]
pub struct PageProps {
    /// Shared app context.
    pub ctx: Ctx,
}

impl Ctx {
    /// Sends `request` and, on success, reports `on_success(response)` and
    /// reloads; any failure is reported in the status line.
    pub fn submit<T, F>(&self, request: Result<ApiRequest, UiError>, on_success: F)
    where
        T: DeserializeOwned + 'static,
        F: FnOnce(T) -> String + 'static,
    {
        let request = match request {
            Ok(request) => request,
            Err(error) => return self.notify.emit(Status::error(&error)),
        };
        let ctx = self.clone();
        spawn_local(async move {
            match http::fetch_json::<T>(&request).await {
                Ok(value) => ctx.succeeded(on_success(value)),
                Err(error) => ctx.failed(&error),
            }
        });
    }

    /// Like [`Ctx::submit`] for requests answered without a body.
    pub fn submit_no_content(&self, request: ApiRequest, message: String) {
        let ctx = self.clone();
        spawn_local(async move {
            match http::execute(&request).await {
                Ok(()) => ctx.succeeded(message),
                Err(error) => ctx.failed(&error),
            }
        });
    }

    /// Reports a failed request: back to the sign-in page when the session
    /// is gone (401), otherwise the error in the status line.
    pub fn failed(&self, error: &ApiError) {
        if error.is_unauthorized() {
            self.session_lost.emit(());
        } else {
            self.notify.emit(Status::error(error));
        }
    }

    fn succeeded(&self, message: String) {
        self.notify.emit(Status::success(message));
        self.reload.emit(());
    }
}

/// Asks the user to confirm with a browser dialog; `false` if unavailable.
pub fn confirm(message: &str) -> bool {
    web_sys::window()
        .and_then(|window| window.confirm_with_message(message).ok())
        .unwrap_or(false)
}

/// Value of the `<input>` that fired `event`.
pub fn input_value<E: TargetCast>(event: &E) -> String {
    event
        .target_dyn_into::<HtmlInputElement>()
        .map(|input| input.value())
        .unwrap_or_default()
}

/// Checked state of the checkbox that fired `event`.
pub fn input_checked<E: TargetCast>(event: &E) -> bool {
    event
        .target_dyn_into::<HtmlInputElement>()
        .is_some_and(|input| input.checked())
}

/// Value of the `<select>` that fired `event`.
pub fn select_value(event: &Event) -> String {
    event
        .target_dyn_into::<HtmlSelectElement>()
        .map(|select| select.value())
        .unwrap_or_default()
}

/// A callback turning an `<input>` event's value into a message.
pub fn on_input<M: 'static>(send: &Callback<M>, make: fn(String) -> M) -> Callback<InputEvent> {
    send.reform(move |event: InputEvent| make(input_value(&event)))
}

/// A callback turning a `<select>` change into a message.
pub fn on_select<M: 'static>(send: &Callback<M>, make: fn(String) -> M) -> Callback<Event> {
    send.reform(move |event: Event| make(select_value(&event)))
}
