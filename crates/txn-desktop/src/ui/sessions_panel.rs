//! The "Signed-in devices" panel on the Settings page.
//!
//! Lists every live session of the user (this one first and marked, then
//! the most recently used) and has **Sign out other devices**, which asks for
//! a confirmation ([`sessions_flow::confirmation`]) before ending every
//! other session. Like the Two-factor panel it talks to the server through
//! the [`Backend`] it is given and tells the Settings page what the rest of
//! the app must know as a [`SessionsEvent`].

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    Context, EventEmitter, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div, px,
};
use txn_core::api::SignedInDevice;
use txn_core::messages::{
    NO_OTHER_DEVICES, SIGN_OUT_OTHERS_BUTTON, SIGNED_IN_DEVICES_HINT, SIGNED_IN_DEVICES_TITLE,
    signed_out_others,
};

use crate::backend::Backend;
use crate::backup_flow::{Rejection, classify};
use crate::sessions_flow::{self, device_lines, has_others};
use crate::ui::style::panel;

/// Width of the panel (as the other Settings panels).
const PANEL_WIDTH: f32 = 560.;

/// What the panel tells the Settings page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionsEvent {
    /// Show a success message in the status bar.
    Notice(String),
    /// Show an error in the status bar.
    Error(String),
    /// The server no longer knows the session.
    SessionEnded,
}

/// The Signed-in devices panel.
pub struct SessionsPanel {
    backend: Option<Backend>,
    devices: Option<Vec<SignedInDevice>>,
    /// Why the list couldn't be loaded.
    error: Option<String>,
    /// A sign-out of the others is on its way.
    busy: bool,
}

impl EventEmitter<SessionsEvent> for SessionsPanel {}

impl SessionsPanel {
    /// A panel with nothing loaded; give it a backend with
    /// [`Self::set_backend`].
    pub fn new() -> Self {
        Self {
            backend: None,
            devices: None,
            error: None,
            busy: false,
        }
    }

    /// Connects the panel to the server and loads the list.
    pub fn set_backend(&mut self, backend: Backend, window: &mut Window, cx: &mut Context<Self>) {
        self.backend = Some(backend);
        self.refresh(window, cx);
    }

    /// The devices shown.
    #[cfg(test)]
    pub fn devices(&self) -> Option<&[SignedInDevice]> {
        self.devices.as_deref()
    }

    /// Shows `devices` (what a finished load does).
    pub fn set_devices(&mut self, devices: Vec<SignedInDevice>, cx: &mut Context<Self>) {
        self.devices = Some(devices);
        self.error = None;
        cx.notify();
    }

    /// Runs `task` on tokio and hands its sorted result to `done`.
    fn call<T: 'static>(
        task: tokio::task::JoinHandle<Result<T, txn_client::ClientError>>,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<T, Rejection>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let result = classify(task.await);
            let _ = this.update_in(cx, |this, window, cx| done(this, result, window, cx));
        })
        .detach();
    }

    /// Loads the list again.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = &self.backend else {
            return;
        };
        let task = backend.signed_in_devices();
        Self::call(task, window, cx, |this, result, _, cx| match result {
            Ok(devices) => this.set_devices(devices, cx),
            Err(Rejection::SessionEnded) => cx.emit(SessionsEvent::SessionEnded),
            Err(Rejection::Dialog(message)) => {
                this.error = Some(message);
                cx.notify();
            }
        });
    }

    /// Asks before signing out the other devices (nothing to ask when
    /// this is the only one).
    pub fn ask_sign_out_others(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(description) = self
            .devices
            .as_deref()
            .and_then(sessions_flow::confirmation)
        else {
            return;
        };
        let panel = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let panel = panel.clone();
            alert
                .title(SIGNED_IN_DEVICES_TITLE)
                .description(description.clone())
                .show_cancel(true)
                .ok_text(SIGN_OUT_OTHERS_BUTTON)
                .on_ok(move |_, window, cx| {
                    panel
                        .update(cx, |panel, cx| panel.sign_out_others(window, cx))
                        .is_ok()
                })
        });
    }

    /// Signs out every other device (after the confirmation), then shows
    /// how many in the status bar and reloads the list.
    pub fn sign_out_others(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = &self.backend else {
            return;
        };
        if self.busy {
            return;
        }
        self.busy = true;
        cx.notify();
        let task = backend.sign_out_other_devices();
        Self::call(task, window, cx, |this, result, window, cx| {
            this.busy = false;
            match result {
                Ok(ended) => {
                    cx.emit(SessionsEvent::Notice(signed_out_others(ended)));
                    this.refresh(window, cx);
                }
                Err(Rejection::SessionEnded) => cx.emit(SessionsEvent::SessionEnded),
                Err(Rejection::Dialog(message)) => cx.emit(SessionsEvent::Error(message)),
            }
            cx.notify();
        });
    }

    fn render_list(&self, devices: &[SignedInDevice], cx: &mut Context<Self>) -> impl IntoElement {
        let others = has_others(devices);
        let mut list = v_flex().gap_1().children(
            device_lines(devices)
                .into_iter()
                .map(|line| div().text_sm().child(line)),
        );
        if !others {
            list = list.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(NO_OTHER_DEVICES),
            );
        }
        v_flex().gap_2().child(list).child(
            h_flex().child(
                Button::new("sign-out-other-devices")
                    .flex_shrink_0()
                    .danger()
                    .label(SIGN_OUT_OTHERS_BUTTON)
                    .disabled(!others || self.busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.ask_sign_out_others(window, cx);
                    })),
            ),
        )
    }
}

impl Render for SessionsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex().id("signed-in-devices").gap_3().p_2().child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(SIGNED_IN_DEVICES_HINT),
        );
        match (self.devices.clone(), &self.error) {
            (Some(devices), _) => body = body.child(self.render_list(&devices, cx)),
            (None, Some(error)) => {
                body = body.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(error.clone()),
                );
            }
            (None, None) => {
                body = body.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("Loading…"),
                );
            }
        }
        panel(SIGNED_IN_DEVICES_TITLE, cx)
            .w(px(PANEL_WIDTH))
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use chrono::{DateTime, Utc};
    use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext, WindowOptions};

    use super::*;

    fn device(label: &str, current: bool) -> SignedInDevice {
        let at = DateTime::parse_from_rfc3339("2026-12-17T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        SignedInDevice {
            label: label.to_owned(),
            created_at: at,
            last_used_at: at,
            current,
        }
    }

    fn mount_panel(
        cx: &mut TestAppContext,
    ) -> (
        Entity<SessionsPanel>,
        Rc<RefCell<Vec<SessionsEvent>>>,
        &mut VisualTestContext,
    ) {
        cx.update(gpui_kit::init);
        let (window, panel) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| SessionsPanel::new())
            })
            .unwrap()
        });
        let cx = VisualTestContext::from_window(window, cx).into_mut();
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        cx.update(|_, cx| {
            cx.subscribe(&panel, move |_, event: &SessionsEvent, _| {
                sink.borrow_mut().push(event.clone());
            })
            .detach();
        });
        (panel, events, cx)
    }

    fn has_dialog(cx: &mut VisualTestContext) -> bool {
        cx.update(gpui_kit::component::WindowExt::has_active_dialog)
    }

    #[gpui_kit::test]
    fn starts_without_devices(cx: &mut TestAppContext) {
        let (panel, _, cx) = mount_panel(cx);
        assert!(panel.read_with(cx, |panel, _| panel.devices().is_none()));
    }

    #[gpui_kit::test]
    fn shows_the_devices_it_is_given(cx: &mut TestAppContext) {
        let (panel, _, cx) = mount_panel(cx);
        let devices = vec![device("A", true), device("B", false)];
        panel.update(cx, |panel, cx| panel.set_devices(devices.clone(), cx));
        cx.run_until_parked();
        assert_eq!(
            panel.read_with(cx, |panel, _| panel.devices().map(<[_]>::to_vec)),
            Some(devices)
        );
    }

    #[gpui_kit::test]
    fn signing_out_the_others_asks_first(cx: &mut TestAppContext) {
        let (panel, events, cx) = mount_panel(cx);
        panel.update(cx, |panel, cx| {
            panel.set_devices(vec![device("A", true), device("B", false)], cx);
        });
        panel.update_in(cx, |panel, window, cx| {
            panel.ask_sign_out_others(window, cx);
        });
        cx.run_until_parked();
        assert_eq!((has_dialog(cx), events.borrow().len()), (true, 0));
    }

    #[gpui_kit::test]
    fn nothing_to_ask_when_this_is_the_only_device(cx: &mut TestAppContext) {
        let (panel, _, cx) = mount_panel(cx);
        panel.update(cx, |panel, cx| {
            panel.set_devices(vec![device("A", true)], cx);
        });
        panel.update_in(cx, |panel, window, cx| {
            panel.ask_sign_out_others(window, cx);
        });
        cx.run_until_parked();
        assert!(!has_dialog(cx));
    }
}
