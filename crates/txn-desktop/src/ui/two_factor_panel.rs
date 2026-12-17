//! The "Two-factor sign-in" panel on the Settings page, and its dialogs.
//!
//! The panel shows the status ("On · 8 recovery codes left" or "Off"), the
//! buttons that fit it and the remembered devices (this one marked, each with
//! Forget, plus Forget all). It talks to the server itself through the
//! [`Backend`] it is given; what the rest of the app must know goes out as a
//! [`TwoFactorEvent`] (status-bar text, a lost session, a forgotten local
//! device token).
//!
//! - **Set up…** asks for the password ([`PasswordDialog`]), then shows a
//!   [`SetupDialog`] (QR code drawn from [`QrMatrix`] as boxes, the key, the
//!   code box) and finally a [`CodesDialog`] with the ten recovery codes,
//!   shown once, with Copy, Save to file… and "I've saved them".
//! - **Turn off…** and **New recovery codes…** ask for the password.
//!
//! The password, the key and the codes are never kept after their dialog
//! closes.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    AppContext as _, ClipboardItem, Context, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Styled as _, Subscription, Window, black, div, px,
    white,
};
use txn_core::api::{TwoFactorSetup, TwoFactorStatus};
use txn_core::messages::{
    ALL_DEVICES_FORGOTTEN, CONFIRM_TURN_OFF_TWO_FACTOR, COPY_CODES_BUTTON,
    FORGET_ALL_DEVICES_BUTTON, FORGET_DEVICE_BUTTON, NEW_RECOVERY_CODES_BUTTON,
    NO_REMEMBERED_DEVICES, RECOVERY_CODES_FILE_NAME, RECOVERY_CODES_HINT, RECOVERY_CODES_REPLACED,
    RECOVERY_CODES_TITLE, REMEMBERED_DEVICES_TITLE, SAVE_CODES_BUTTON, SAVED_CODES_BUTTON,
    SCAN_QR_HINT, SECRET_KEY_LABEL, SET_UP_TWO_FACTOR_BUTTON, SETUP_CODE_HINT, SETUP_PASSWORD_HINT,
    TURN_OFF_TWO_FACTOR_BUTTON, TWO_FACTOR_DISABLED, TWO_FACTOR_ENABLED, TWO_FACTOR_TITLE,
    device_forgotten,
};
use txn_core::model::DeviceId;
use txn_core::two_factor::{QrMatrix, format_secret};

use crate::backend::Backend;
use crate::backup_flow::{Rejection, classify, start_directory};
use crate::two_factor_flow::{
    CODES_COPIED, DeviceRow, MAKE_CODES_BUTTON, NEW_CODES_PROMPT, QR_BORDER, Run, TURN_ON_BUTTON,
    codes_text, device_rows, is_current, qr_rows, setup_code, status_text, write_codes,
};
use crate::ui::password_dialog::{PasswordDialog, PasswordEvent, PasswordPrompt};
use crate::ui::row_id;
use crate::ui::style::panel;

/// Width of the panel (as the other Settings panels).
const PANEL_WIDTH: f32 = 560.;

/// Side of one QR module in pixels.
const MODULE: f32 = 5.;

/// What the panel tells the Settings page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TwoFactorEvent {
    /// Show a success message in the status bar.
    Notice(String),
    /// Show an error in the status bar.
    Error(String),
    /// The server no longer knows the session.
    SessionEnded,
    /// This computer's remembered-device token is no longer valid; forget it.
    DeviceForgotten,
}

/// What the password dialog is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Start the set-up.
    SetUp,
    /// Turn two-factor sign-in off.
    TurnOff,
    /// Replace the recovery codes.
    NewCodes,
}

impl Action {
    fn prompt(self) -> PasswordPrompt {
        let (text, confirm, danger) = match self {
            Self::SetUp => (SETUP_PASSWORD_HINT, "Continue", false),
            Self::TurnOff => (CONFIRM_TURN_OFF_TWO_FACTOR, "Turn off", true),
            Self::NewCodes => (NEW_CODES_PROMPT, MAKE_CODES_BUTTON, false),
        };
        PasswordPrompt {
            text: text.to_owned(),
            confirm,
            danger,
            back_up_first: false,
        }
    }
}

/// The dialog that is open.
enum Content {
    Password(Entity<PasswordDialog>),
    Setup(Entity<SetupDialog>),
    Codes,
}

struct OpenDialog {
    /// Tells a dialog's `on_close` apart from a newer dialog's.
    id: u64,
    content: Content,
    _subscription: Option<Subscription>,
}

/// The Two-factor sign-in panel.
pub struct TwoFactorPanel {
    backend: Option<Backend>,
    status: Option<TwoFactorStatus>,
    /// Why the status couldn't be loaded.
    error: Option<String>,
    open: Option<OpenDialog>,
    dialogs_opened: u64,
}

impl EventEmitter<TwoFactorEvent> for TwoFactorPanel {}

impl TwoFactorPanel {
    /// A panel with nothing loaded; give it a backend with
    /// [`Self::set_backend`].
    pub fn new() -> Self {
        Self {
            backend: None,
            status: None,
            error: None,
            open: None,
            dialogs_opened: 0,
        }
    }

    /// Connects the panel to the server and loads the status.
    pub fn set_backend(&mut self, backend: Backend, window: &mut Window, cx: &mut Context<Self>) {
        self.backend = Some(backend);
        self.refresh(window, cx);
    }

    /// The status shown.
    #[cfg(test)]
    pub fn status(&self) -> Option<&TwoFactorStatus> {
        self.status.as_ref()
    }

    /// Shows `status` (what a finished load does).
    pub fn set_status(&mut self, status: TwoFactorStatus, cx: &mut Context<Self>) {
        self.status = Some(status);
        self.error = None;
        cx.notify();
    }

    /// Whether a dialog is open.
    #[cfg(test)]
    pub fn has_dialog(&self) -> bool {
        self.open.is_some()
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

    /// Loads the status and remembered devices again.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = &self.backend else {
            return;
        };
        let task = backend.two_factor();
        Self::call(task, window, cx, |this, result, _, cx| match result {
            Ok(status) => this.set_status(status, cx),
            Err(Rejection::SessionEnded) => cx.emit(TwoFactorEvent::SessionEnded),
            Err(Rejection::Dialog(message)) => {
                this.error = Some(message);
                cx.notify();
            }
        });
    }

    /// A call outside a dialog failed.
    fn failed(rejection: Rejection, cx: &mut Context<Self>) {
        cx.emit(match rejection {
            Rejection::SessionEnded => TwoFactorEvent::SessionEnded,
            Rejection::Dialog(message) => TwoFactorEvent::Error(message),
        });
    }

    /// A call a dialog made failed: show why in it.
    fn rejected(&mut self, rejection: Rejection, cx: &mut Context<Self>) {
        let Rejection::Dialog(message) = rejection else {
            cx.emit(TwoFactorEvent::SessionEnded);
            return;
        };
        match self.open.as_ref().map(|open| &open.content) {
            Some(Content::Password(dialog)) => {
                dialog.update(cx, |dialog, cx| dialog.rejected(message, cx));
            }
            Some(Content::Setup(dialog)) => {
                dialog.update(cx, |dialog, cx| dialog.rejected(message, cx));
            }
            Some(Content::Codes) | None => cx.emit(TwoFactorEvent::Error(message)),
        }
    }

    /// Shows `content` in a dialog titled `title`, replacing any open one.
    fn show<V: Render>(
        &mut self,
        title: &'static str,
        view: Entity<V>,
        content: Content,
        subscription: Option<Subscription>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close(window, cx);
        self.dialogs_opened += 1;
        let id = self.dialogs_opened;
        self.open = Some(OpenDialog {
            id,
            content,
            _subscription: subscription,
        });
        let panel = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog_box, _, _| {
            let panel = panel.clone();
            dialog_box
                .title(title)
                .w(px(480.))
                .child(view.clone())
                .on_close(move |_, _, cx| {
                    let _ = panel.update(cx, |panel, _| {
                        if panel.open.as_ref().is_some_and(|open| open.id == id) {
                            panel.open = None;
                        }
                    });
                })
        });
    }

    /// Closes the open dialog, if any.
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.take().is_some() {
            window.close_dialog(cx);
        }
    }

    /// Opens the password dialog for `action`.
    pub fn ask_password(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = cx.new(|cx| PasswordDialog::new(action.prompt(), window, cx));
        let subscription = cx.subscribe_in(
            &dialog,
            window,
            move |this, _, event: &PasswordEvent, window, cx| {
                if let PasswordEvent::Submit(password) = event {
                    this.submit_password(action, password.clone(), window, cx);
                }
            },
        );
        dialog.update(cx, |dialog, cx| dialog.focus(window, cx));
        self.show(
            TWO_FACTOR_TITLE,
            dialog.clone(),
            Content::Password(dialog),
            Some(subscription),
            window,
            cx,
        );
    }

    fn submit_password(
        &mut self,
        action: Action,
        password: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = &self.backend else {
            return;
        };
        match action {
            Action::SetUp => {
                let task = backend.start_two_factor_setup(password);
                Self::call(task, window, cx, |this, result, window, cx| match result {
                    Ok(setup) => this.open_setup(&setup, window, cx),
                    Err(rejection) => this.rejected(rejection, cx),
                });
            }
            Action::TurnOff => {
                let task = backend.disable_two_factor(password);
                Self::call(task, window, cx, |this, result, window, cx| match result {
                    Ok(()) => {
                        this.close(window, cx);
                        cx.emit(TwoFactorEvent::Notice(TWO_FACTOR_DISABLED.to_owned()));
                        cx.emit(TwoFactorEvent::DeviceForgotten);
                        this.refresh(window, cx);
                    }
                    Err(rejection) => this.rejected(rejection, cx),
                });
            }
            Action::NewCodes => {
                let task = backend.new_recovery_codes(password);
                Self::call(task, window, cx, |this, result, window, cx| match result {
                    Ok(codes) => {
                        this.open_codes(codes, window, cx);
                        cx.emit(TwoFactorEvent::Notice(RECOVERY_CODES_REPLACED.to_owned()));
                        this.refresh(window, cx);
                    }
                    Err(rejection) => this.rejected(rejection, cx),
                });
            }
        }
    }

    /// Shows the QR code, key and code box for a pending set-up.
    fn open_setup(&mut self, setup: &TwoFactorSetup, window: &mut Window, cx: &mut Context<Self>) {
        let qr = QrMatrix::new(&setup.uri)
            .map(|matrix| qr_rows(&matrix, QR_BORDER))
            .map_err(|error| error.to_string());
        let key = format_secret(&setup.secret);
        let dialog = cx.new(|cx| SetupDialog::new(qr, key, window, cx));
        let subscription = cx.subscribe_in(
            &dialog,
            window,
            |this, _, event: &SetupEvent, window, cx| {
                let SetupEvent::Confirm(code) = event;
                this.confirm_setup(code.clone(), window, cx);
            },
        );
        dialog.update(cx, |dialog, cx| dialog.focus(window, cx));
        self.show(
            TWO_FACTOR_TITLE,
            dialog.clone(),
            Content::Setup(dialog),
            Some(subscription),
            window,
            cx,
        );
    }

    fn confirm_setup(&mut self, code: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = &self.backend else {
            return;
        };
        let task = backend.enable_two_factor(code);
        Self::call(task, window, cx, |this, result, window, cx| match result {
            Ok(codes) => {
                this.open_codes(codes, window, cx);
                cx.emit(TwoFactorEvent::Notice(TWO_FACTOR_ENABLED.to_owned()));
                this.refresh(window, cx);
            }
            Err(rejection) => this.rejected(rejection, cx),
        });
    }

    /// Shows the recovery codes, once.
    fn open_codes(&mut self, codes: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let username = self
            .backend
            .as_ref()
            .map(|backend| backend.username().to_owned())
            .unwrap_or_default();
        let dialog = cx.new(|_| CodesDialog::new(username, codes));
        self.show(
            RECOVERY_CODES_TITLE,
            dialog,
            Content::Codes,
            None,
            window,
            cx,
        );
    }

    /// Forgets one remembered device.
    pub fn forget(&mut self, id: DeviceId, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(backend), Some(status)) = (&self.backend, &self.status) else {
            return;
        };
        let current = is_current(status, id);
        let label = status
            .devices
            .iter()
            .find(|device| device.id == id)
            .map(|device| device.label.clone())
            .unwrap_or_default();
        let task = backend.forget_device(id);
        Self::call(
            task,
            window,
            cx,
            move |this, result, window, cx| match result {
                Ok(()) => {
                    if current {
                        cx.emit(TwoFactorEvent::DeviceForgotten);
                    }
                    cx.emit(TwoFactorEvent::Notice(device_forgotten(&label)));
                    this.refresh(window, cx);
                }
                Err(rejection) => Self::failed(rejection, cx),
            },
        );
    }

    /// Forgets every remembered device.
    pub fn forget_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = &self.backend else {
            return;
        };
        let task = backend.forget_all_devices();
        Self::call(task, window, cx, |this, result, window, cx| match result {
            Ok(()) => {
                cx.emit(TwoFactorEvent::DeviceForgotten);
                cx.emit(TwoFactorEvent::Notice(ALL_DEVICES_FORGOTTEN.to_owned()));
                this.refresh(window, cx);
            }
            Err(rejection) => Self::failed(rejection, cx),
        });
    }

    fn render_device(row: &DeviceRow, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let id = row.id;
        h_flex()
            .gap_3()
            .justify_between()
            .child(div().flex_1().min_w_0().text_sm().child(row.text.clone()))
            .child(
                Button::new(row_id("forget-device", id))
                    .flex_shrink_0()
                    .small()
                    .label(FORGET_DEVICE_BUTTON)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.forget(id, window, cx);
                    })),
            )
            .into_any_element()
    }

    fn render_devices(status: &TwoFactorStatus, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = device_rows(status);
        let mut list = v_flex().gap_1().child(
            h_flex()
                .gap_3()
                .justify_between()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui_kit::FontWeight::BOLD)
                        .child(REMEMBERED_DEVICES_TITLE),
                )
                .child(
                    Button::new("forget-all-devices")
                        .flex_shrink_0()
                        .small()
                        .label(FORGET_ALL_DEVICES_BUTTON)
                        .disabled(rows.is_empty())
                        .on_click(cx.listener(|this, _, window, cx| this.forget_all(window, cx))),
                ),
        );
        if rows.is_empty() {
            list = list.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(NO_REMEMBERED_DEVICES),
            );
        }
        list.children(rows.iter().map(|row| Self::render_device(row, cx)))
    }
}

impl Render for TwoFactorPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex().gap_3().p_2();
        match (&self.status, &self.error) {
            (Some(status), _) => {
                let mut buttons = h_flex().gap_2().flex_shrink_0();
                if status.enabled {
                    buttons = buttons
                        .child(
                            Button::new("new-recovery-codes")
                                .label(NEW_RECOVERY_CODES_BUTTON)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.ask_password(Action::NewCodes, window, cx);
                                })),
                        )
                        .child(
                            Button::new("turn-off-two-factor")
                                .danger()
                                .label(TURN_OFF_TWO_FACTOR_BUTTON)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.ask_password(Action::TurnOff, window, cx);
                                })),
                        );
                } else {
                    buttons = buttons.child(
                        Button::new("set-up-two-factor")
                            .label(SET_UP_TWO_FACTOR_BUTTON)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.ask_password(Action::SetUp, window, cx);
                            })),
                    );
                }
                body = body.child(
                    h_flex()
                        .gap_3()
                        .justify_between()
                        .child(
                            div()
                                .id("two-factor-status")
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .child(status_text(status)),
                        )
                        .child(buttons),
                );
                if status.enabled || !status.devices.is_empty() {
                    body = body.child(Self::render_devices(status, cx));
                }
            }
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
        panel(TWO_FACTOR_TITLE, cx).w(px(PANEL_WIDTH)).child(body)
    }
}

/// What [`SetupDialog`] reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupEvent {
    /// The six digits to confirm the set-up with.
    Confirm(String),
}

/// Step two of Set up…: the QR code, the key and the code box.
pub struct SetupDialog {
    /// The QR code as runs of squares, or why it can't be drawn.
    qr: Result<Vec<Vec<Run>>, String>,
    /// The key as shown, in groups of four.
    key: String,
    input: Entity<InputState>,
    error: Option<String>,
    busy: bool,
    _subscription: Subscription,
}

impl EventEmitter<SetupEvent> for SetupDialog {}

impl SetupDialog {
    /// A dialog for the QR code `qr` and the key `key`.
    pub fn new(
        qr: Result<Vec<Vec<Run>>, String>,
        key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx));
        let subscription =
            cx.subscribe_in(
                &input,
                window,
                |this, _, event: &InputEvent, _, cx| match event {
                    InputEvent::PressEnter { .. } => this.submit(cx),
                    InputEvent::Change | InputEvent::Focus | InputEvent::Blur => {}
                },
            );
        Self {
            qr,
            key,
            input,
            error: None,
            busy: false,
            _subscription: subscription,
        }
    }

    /// Focuses the code box.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// The code box.
    #[cfg(test)]
    pub fn input_for_test(&self) -> Entity<InputState> {
        self.input.clone()
    }

    /// The error shown, if any.
    #[cfg(test)]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The key shown.
    #[cfg(test)]
    pub fn key(&self) -> &str {
        &self.key
    }

    /// Sends the typed code, or shows why it can't be sent.
    pub fn submit(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        match setup_code(self.input.read(cx).value().as_ref()) {
            Ok(code) => {
                self.busy = true;
                self.error = None;
                cx.emit(SetupEvent::Confirm(code));
            }
            Err(message) => self.error = Some(message),
        }
        cx.notify();
    }

    /// The server refused the code: show why and allow another try.
    pub fn rejected(&mut self, message: String, cx: &mut Context<Self>) {
        self.busy = false;
        self.error = Some(message);
        cx.notify();
    }

    fn render_qr(&self, cx: &Context<Self>) -> gpui_kit::AnyElement {
        match &self.qr {
            Ok(rows) => v_flex()
                .id("two-factor-qr")
                .flex_shrink_0()
                .bg(white())
                .children(rows.iter().map(|row| {
                    h_flex().children(row.iter().map(|run| {
                        div()
                            .w(px(MODULE * run_len(run)))
                            .h(px(MODULE))
                            .bg(if run.dark { black() } else { white() })
                    }))
                }))
                .into_any_element(),
            Err(message) => div()
                .text_sm()
                .text_color(cx.theme().danger)
                .child(message.clone())
                .into_any_element(),
        }
    }
}

/// A run's length as a float, for sizing.
#[expect(
    clippy::cast_precision_loss,
    reason = "a QR code has under 200 modules"
)]
fn run_len(run: &Run) -> f32 {
    run.len as f32
}

impl Render for SetupDialog {
    fn render(&mut self, cx_window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = cx_window;
        let mut buttons = h_flex().gap_2().justify_end();
        buttons = buttons
            .child(
                Button::new("setup-cancel")
                    .label("Cancel")
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            )
            .child(
                Button::new("setup-confirm")
                    .primary()
                    .label(TURN_ON_BUTTON)
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
            );
        v_flex()
            .gap_3()
            .child(div().text_sm().child(SCAN_QR_HINT))
            .child(h_flex().justify_center().child(self.render_qr(cx)))
            .child(
                div()
                    .id("two-factor-key")
                    .text_sm()
                    .child(format!("{SECRET_KEY_LABEL}: {}", self.key)),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(SETUP_CODE_HINT),
            )
            .child(Input::new(&self.input).small().disabled(self.busy))
            .children(self.error.clone().map(|error| {
                div()
                    .id("setup-error")
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(error)
            }))
            .child(buttons)
    }
}

/// The last step of Set up… (and of New recovery codes…): the codes, shown
/// once.
pub struct CodesDialog {
    username: String,
    codes: Vec<String>,
    /// The result of the last Copy or Save: `(text, is_error)`.
    message: Option<(String, bool)>,
}

impl CodesDialog {
    /// A dialog for `username`'s new `codes`.
    pub fn new(username: String, codes: Vec<String>) -> Self {
        Self {
            username,
            codes,
            message: None,
        }
    }

    /// The line under the codes.
    #[cfg(test)]
    pub fn message(&self) -> Option<&(String, bool)> {
        self.message.as_ref()
    }

    /// Puts the codes on the clipboard.
    pub fn copy(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(codes_text(&self.codes)));
        self.message = Some((CODES_COPIED.to_owned(), false));
        cx.notify();
    }

    /// Asks where to save the codes and writes the file.
    pub fn save(cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_new_path(&start_directory(), Some(RECOVERY_CODES_FILE_NAME));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.message = Some(match write_codes(&path, &this.username, &this.codes) {
                    Ok(text) => (text, false),
                    Err(text) => (text, true),
                });
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for CodesDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .gap_3()
            .child(div().text_sm().child(RECOVERY_CODES_HINT))
            .child(
                v_flex()
                    .id("recovery-codes")
                    .gap_1()
                    .p_2()
                    .border_1()
                    .border_color(cx.theme().border)
                    .children(
                        self.codes
                            .iter()
                            .map(|code| div().text_base().child(code.clone())),
                    ),
            )
            .children(self.message.clone().map(|(text, is_error)| {
                div()
                    .id("codes-message")
                    .text_sm()
                    .text_color(if is_error {
                        cx.theme().danger
                    } else {
                        cx.theme().muted_foreground
                    })
                    .child(text)
            }))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("codes-copy")
                            .label(COPY_CODES_BUTTON)
                            .on_click(cx.listener(|this, _, _, cx| this.copy(cx))),
                    )
                    .child(
                        Button::new("codes-save")
                            .label(SAVE_CODES_BUTTON)
                            .on_click(cx.listener(|_, _, _, cx| Self::save(cx))),
                    )
                    .child(
                        Button::new("codes-done")
                            .primary()
                            .label(SAVED_CODES_BUTTON)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::{TestAppContext, VisualTestContext, WindowOptions};

    use super::*;

    const URI: &str = "otpauth://totp/Transactions:me?secret=JBSWY3DPEHPK3PXP&issuer=Transactions";

    fn setup() -> TwoFactorSetup {
        TwoFactorSetup {
            secret: "JBSWY3DPEHPK3PXP".into(),
            uri: URI.into(),
        }
    }

    fn mount_panel(
        cx: &mut TestAppContext,
    ) -> (
        Entity<TwoFactorPanel>,
        Rc<RefCell<Vec<TwoFactorEvent>>>,
        &mut VisualTestContext,
    ) {
        cx.update(gpui_kit::init);
        let (window, panel) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| TwoFactorPanel::new())
            })
            .unwrap()
        });
        let cx = VisualTestContext::from_window(window, cx).into_mut();
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        cx.update(|_, cx| {
            cx.subscribe(&panel, move |_, event: &TwoFactorEvent, _| {
                sink.borrow_mut().push(event.clone());
            })
            .detach();
        });
        (panel, events, cx)
    }

    fn has_dialog(cx: &mut VisualTestContext) -> bool {
        cx.update(gpui_kit::component::WindowExt::has_active_dialog)
    }

    mod panel {
        use super::*;

        #[gpui_kit::test]
        fn starts_without_a_status(cx: &mut TestAppContext) {
            let (panel, _, cx) = mount_panel(cx);
            assert!(panel.read_with(cx, |panel, _| panel.status().is_none()));
        }

        #[gpui_kit::test]
        fn shows_the_status_it_is_given(cx: &mut TestAppContext) {
            let (panel, _, cx) = mount_panel(cx);
            let status = TwoFactorStatus {
                enabled: true,
                recovery_codes_left: 8,
                devices: vec![],
            };
            panel.update(cx, |panel, cx| panel.set_status(status.clone(), cx));
            assert_eq!(
                panel.read_with(cx, |panel, _| panel.status().cloned()),
                Some(status)
            );
        }

        #[gpui_kit::test]
        fn set_up_asks_for_the_password_first(cx: &mut TestAppContext) {
            let (panel, _, cx) = mount_panel(cx);
            panel.update_in(cx, |panel, window, cx| {
                panel.ask_password(Action::SetUp, window, cx);
            });
            cx.run_until_parked();
            assert!(has_dialog(cx));
        }

        #[gpui_kit::test]
        fn the_setup_dialog_shows_the_key_in_groups(cx: &mut TestAppContext) {
            let (panel, _, cx) = mount_panel(cx);
            panel.update_in(cx, |panel, window, cx| {
                panel.open_setup(&setup(), window, cx);
            });
            cx.run_until_parked();
            let dialog =
                panel.read_with(cx, |panel, _| match &panel.open.as_ref().unwrap().content {
                    Content::Setup(dialog) => dialog.clone(),
                    _ => panic!("the set-up dialog should be open"),
                });
            assert_eq!(
                dialog.read_with(cx, |dialog, _| dialog.key().to_owned()),
                "JBSW Y3DP EHPK 3PXP"
            );
        }

        #[gpui_kit::test]
        fn a_newer_dialog_is_not_dropped_when_the_older_one_closes(cx: &mut TestAppContext) {
            let (panel, _, cx) = mount_panel(cx);
            panel.update_in(cx, |panel, window, cx| {
                panel.ask_password(Action::SetUp, window, cx);
                panel.open_setup(&setup(), window, cx);
            });
            cx.run_until_parked();
            assert!(panel.read_with(cx, |panel, _| panel.has_dialog()));
        }

        #[gpui_kit::test]
        fn a_refused_call_shows_the_reason_in_the_dialog(cx: &mut TestAppContext) {
            let (panel, _, cx) = mount_panel(cx);
            panel.update_in(cx, |panel, window, cx| {
                panel.ask_password(Action::TurnOff, window, cx);
                panel.rejected(Rejection::Dialog("Wrong password".into()), cx);
            });
            cx.run_until_parked();
            let dialog =
                panel.read_with(cx, |panel, _| match &panel.open.as_ref().unwrap().content {
                    Content::Password(dialog) => dialog.clone(),
                    _ => panic!("the password dialog should be open"),
                });
            assert_eq!(
                dialog.read_with(cx, |dialog, _| dialog.error().map(str::to_owned)),
                Some("Wrong password".to_owned())
            );
        }

        #[gpui_kit::test]
        fn a_lost_session_is_reported_to_the_page(cx: &mut TestAppContext) {
            let (panel, events, cx) = mount_panel(cx);
            panel.update(cx, |panel, cx| panel.rejected(Rejection::SessionEnded, cx));
            assert_eq!(events.borrow().as_slice(), [TwoFactorEvent::SessionEnded]);
        }

        #[gpui_kit::test]
        fn a_failed_forget_goes_to_the_status_bar(cx: &mut TestAppContext) {
            let (panel, events, cx) = mount_panel(cx);
            panel.update(cx, |_, cx| {
                TwoFactorPanel::failed(Rejection::Dialog("nope".into()), cx);
            });
            assert_eq!(
                events.borrow().as_slice(),
                [TwoFactorEvent::Error("nope".into())]
            );
        }
    }

    mod setup_dialog {
        use super::*;

        fn mount(
            cx: &mut TestAppContext,
        ) -> (
            Entity<SetupDialog>,
            Rc<RefCell<Vec<SetupEvent>>>,
            &mut VisualTestContext,
        ) {
            cx.update(gpui_kit::init);
            let (dialog, cx) = cx.add_window_view(|window, cx| {
                let qr = QrMatrix::new(URI)
                    .map(|matrix| qr_rows(&matrix, QR_BORDER))
                    .map_err(|error| error.to_string());
                SetupDialog::new(qr, "JBSW Y3DP".into(), window, cx)
            });
            let events = Rc::new(RefCell::new(Vec::new()));
            let sink = events.clone();
            cx.update(|_, cx| {
                cx.subscribe(&dialog, move |_, event: &SetupEvent, _| {
                    sink.borrow_mut().push(event.clone());
                })
                .detach();
            });
            (dialog, events, cx)
        }

        fn type_code(dialog: &Entity<SetupDialog>, cx: &mut VisualTestContext, text: &str) {
            let input = dialog.read_with(cx, |dialog, _| dialog.input_for_test());
            input.update_in(cx, |input, window, cx| input.set_value(text, window, cx));
            cx.run_until_parked();
        }

        #[gpui_kit::test]
        fn six_digits_are_sent(cx: &mut TestAppContext) {
            let (dialog, events, cx) = mount(cx);
            type_code(&dialog, cx, "123 456");
            dialog.update(cx, SetupDialog::submit);
            assert_eq!(
                events.borrow().as_slice(),
                [SetupEvent::Confirm("123456".into())]
            );
        }

        #[gpui_kit::test]
        fn nothing_typed_is_not_sent(cx: &mut TestAppContext) {
            let (dialog, events, cx) = mount(cx);
            dialog.update(cx, SetupDialog::submit);
            assert!(events.borrow().is_empty());
        }

        #[gpui_kit::test]
        fn nothing_typed_says_so(cx: &mut TestAppContext) {
            let (dialog, _, cx) = mount(cx);
            dialog.update(cx, SetupDialog::submit);
            assert_eq!(
                dialog.read_with(cx, |dialog, _| dialog.error().map(str::to_owned)),
                Some(txn_core::messages::CODE_MISSING.to_owned())
            );
        }

        #[gpui_kit::test]
        fn a_recovery_code_does_not_confirm(cx: &mut TestAppContext) {
            let (dialog, events, cx) = mount(cx);
            type_code(&dialog, cx, "abcd-efgh-jk");
            dialog.update(cx, SetupDialog::submit);
            assert!(events.borrow().is_empty());
        }

        #[gpui_kit::test]
        fn a_second_submit_waits_for_the_answer(cx: &mut TestAppContext) {
            let (dialog, events, cx) = mount(cx);
            type_code(&dialog, cx, "123456");
            dialog.update(cx, SetupDialog::submit);
            dialog.update(cx, SetupDialog::submit);
            assert_eq!(events.borrow().len(), 1);
        }

        #[gpui_kit::test]
        fn a_refused_code_shows_why_and_allows_a_retry(cx: &mut TestAppContext) {
            let (dialog, events, cx) = mount(cx);
            type_code(&dialog, cx, "123456");
            dialog.update(cx, SetupDialog::submit);
            dialog.update(cx, |dialog, cx| dialog.rejected("Wrong code".into(), cx));
            dialog.update(cx, SetupDialog::submit);
            assert_eq!(
                (
                    events.borrow().len(),
                    dialog.read_with(cx, |dialog, _| dialog.error().is_none())
                ),
                (2, true)
            );
        }
    }

    mod codes_dialog {
        use super::*;

        fn mount(cx: &mut TestAppContext) -> (Entity<CodesDialog>, &mut VisualTestContext) {
            cx.update(gpui_kit::init);
            cx.add_window_view(|_, _| {
                CodesDialog::new(
                    "alice".into(),
                    vec!["abcd-efgh-jk".into(), "mnpq-rstv-wx".into()],
                )
            })
        }

        #[gpui_kit::test]
        fn copy_puts_one_code_per_line_on_the_clipboard(cx: &mut TestAppContext) {
            let (dialog, cx) = mount(cx);
            dialog.update(cx, CodesDialog::copy);
            assert_eq!(
                cx.read_from_clipboard().and_then(|item| item.text()),
                Some("abcd-efgh-jk\nmnpq-rstv-wx\n".to_owned())
            );
        }

        #[gpui_kit::test]
        fn copy_says_so(cx: &mut TestAppContext) {
            let (dialog, cx) = mount(cx);
            dialog.update(cx, CodesDialog::copy);
            assert_eq!(
                dialog.read_with(cx, |dialog, _| dialog.message().cloned()),
                Some((CODES_COPIED.to_owned(), false))
            );
        }

        #[gpui_kit::test]
        fn save_writes_the_chosen_file(cx: &mut TestAppContext) {
            let (dialog, cx) = mount(cx);
            let dir = tempfile::tempdir().unwrap();
            let out = dir.path().join("codes.txt");
            dialog.update(cx, |_, cx| CodesDialog::save(cx));
            let chosen = out.clone();
            cx.simulate_new_path_selection(move |_| Some(chosen));
            cx.run_until_parked();
            let text = std::fs::read_to_string(&out).unwrap();
            assert!(text.contains("alice") && text.contains("mnpq-rstv-wx"));
        }

        #[gpui_kit::test]
        fn save_offers_the_standard_file_name(cx: &mut TestAppContext) {
            let (dialog, cx) = mount(cx);
            dialog.update(cx, |_, cx| CodesDialog::save(cx));
            assert!(cx.did_prompt_for_new_path());
        }

        #[gpui_kit::test]
        fn cancelling_the_save_dialog_writes_nothing(cx: &mut TestAppContext) {
            let (dialog, cx) = mount(cx);
            dialog.update(cx, |_, cx| CodesDialog::save(cx));
            cx.simulate_new_path_selection(|_| None);
            cx.run_until_parked();
            assert!(dialog.read_with(cx, |dialog, _| dialog.message().is_none()));
        }

        #[gpui_kit::test]
        fn a_failed_write_is_shown_as_an_error(cx: &mut TestAppContext) {
            let (dialog, cx) = mount(cx);
            let dir = tempfile::tempdir().unwrap();
            let bad = dir.path().join("missing").join("codes.txt");
            dialog.update(cx, |_, cx| CodesDialog::save(cx));
            cx.simulate_new_path_selection(move |_| Some(bad));
            cx.run_until_parked();
            let message = dialog.read_with(cx, |dialog, _| dialog.message().cloned());
            assert!(
                message
                    .is_some_and(|(text, is_error)| is_error && text.starts_with("Could not save"))
            );
        }
    }
}
