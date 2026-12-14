//! Content of the password dialogs on the Settings page: the confirmation
//! for Restore… and for Delete all data.
//!
//! Shows the confirmation text, a masked Password box, the error from the
//! last attempt (wrong password, too many attempts) and the buttons. The
//! confirm button stays disabled until a password is typed
//! ([`can_submit`]); the dialog only reports [`PasswordEvent`]s, and the
//! Settings page decides what they do.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Styled as _, Subscription, Window, div, px,
};
use txn_core::messages::{BACK_UP_FIRST, PASSWORD_LABEL};

use crate::backup_flow::can_submit;

/// What the dialog is showing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasswordPrompt {
    /// The confirmation text.
    pub text: String,
    /// Label of the confirm button ("Restore", "Delete everything").
    pub confirm: &'static str,
    /// Whether confirming is destructive (red button).
    pub danger: bool,
    /// Whether to offer "Back up first".
    pub back_up_first: bool,
}

/// What the dialog reports to the page that opened it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasswordEvent {
    /// The confirm button (or Enter) was used with this password.
    Submit(String),
    /// "Back up first" was pressed.
    BackUpFirst,
}

/// The dialog's content.
pub struct PasswordDialog {
    prompt: PasswordPrompt,
    input: Entity<InputState>,
    /// The error from the last attempt.
    error: Option<String>,
    /// A submitted password is with the server.
    busy: bool,
    _subscription: Subscription,
}

impl EventEmitter<PasswordEvent> for PasswordDialog {}

impl PasswordDialog {
    /// Creates the dialog for `prompt` with an empty, masked password box.
    pub fn new(prompt: PasswordPrompt, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).masked(true));
        let subscription =
            cx.subscribe_in(
                &input,
                window,
                |this, _, event: &InputEvent, _, cx| match event {
                    InputEvent::PressEnter { .. } => this.submit(cx),
                    InputEvent::Change => cx.notify(),
                    InputEvent::Focus | InputEvent::Blur => {}
                },
            );
        Self {
            prompt,
            input,
            error: None,
            busy: false,
            _subscription: subscription,
        }
    }

    /// Focuses the password box.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// The password box.
    #[cfg(test)]
    pub fn input_for_test(&self) -> Entity<InputState> {
        self.input.clone()
    }

    /// The error shown, if any.
    #[cfg(test)]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Whether the confirm button can be used right now.
    pub fn can_confirm(&self, cx: &Context<Self>) -> bool {
        !self.busy && can_submit(self.input.read(cx).value().as_ref())
    }

    /// Reports the typed password, unless none is typed or an attempt is
    /// already on its way.
    pub fn submit(&mut self, cx: &mut Context<Self>) {
        if !self.can_confirm(cx) {
            return;
        }
        let password = self.input.read(cx).value().to_string();
        self.busy = true;
        self.error = None;
        cx.emit(PasswordEvent::Submit(password));
        cx.notify();
    }

    /// The attempt failed: show why and let the user try again.
    pub fn rejected(&mut self, message: String, cx: &mut Context<Self>) {
        self.busy = false;
        self.error = Some(message);
        cx.notify();
    }
}

impl Render for PasswordDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let can_confirm = self.can_confirm(cx);
        let mut confirm = Button::new("password-confirm")
            .label(self.prompt.confirm)
            .disabled(!can_confirm)
            .on_click(cx.listener(|this, _, _, cx| this.submit(cx)));
        confirm = if self.prompt.danger {
            confirm.danger()
        } else {
            confirm.primary()
        };
        let mut buttons = h_flex().gap_2().justify_end();
        if self.prompt.back_up_first {
            buttons = buttons.child(
                Button::new("password-back-up-first")
                    .label(BACK_UP_FIRST)
                    .outline()
                    .disabled(self.busy)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PasswordEvent::BackUpFirst))),
            );
        }
        buttons = buttons
            .child(
                Button::new("password-cancel")
                    .label("Cancel")
                    .on_click(|_, window, cx| {
                        use gpui_kit::component::WindowExt as _;
                        window.close_dialog(cx);
                    }),
            )
            .child(confirm);
        v_flex()
            .gap_3()
            .child(div().text_sm().child(self.prompt.text.clone()))
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div()
                            .w(px(90.))
                            .flex_shrink_0()
                            .text_sm()
                            .font_weight(FontWeight::BOLD)
                            .child(PASSWORD_LABEL),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.input)
                                .mask_toggle()
                                .small()
                                .disabled(self.busy),
                        ),
                    ),
            )
            .children(self.error.clone().map(|error| {
                div()
                    .id("password-error")
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(error)
            }))
            .child(buttons)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::{TestAppContext, VisualTestContext};

    use super::*;

    fn prompt(back_up_first: bool) -> PasswordPrompt {
        PasswordPrompt {
            text: "Sure?".into(),
            confirm: "Restore",
            danger: false,
            back_up_first,
        }
    }

    fn mount(
        cx: &mut TestAppContext,
    ) -> (
        Entity<PasswordDialog>,
        Rc<RefCell<Vec<PasswordEvent>>>,
        &mut VisualTestContext,
    ) {
        cx.update(gpui_kit::init);
        let (dialog, cx) =
            cx.add_window_view(|window, cx| PasswordDialog::new(prompt(true), window, cx));
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        cx.update(|_, cx| {
            cx.subscribe(&dialog, move |_, event: &PasswordEvent, _| {
                sink.borrow_mut().push(event.clone());
            })
            .detach();
        });
        (dialog, events, cx)
    }

    fn type_password(dialog: &Entity<PasswordDialog>, cx: &mut VisualTestContext, text: &str) {
        let input = dialog.read_with(cx, |dialog, _| dialog.input.clone());
        input.update_in(cx, |input, window, cx| input.set_value(text, window, cx));
        cx.run_until_parked();
    }

    fn can_confirm(dialog: &Entity<PasswordDialog>, cx: &mut VisualTestContext) -> bool {
        dialog.update(cx, |dialog, cx| dialog.can_confirm(cx))
    }

    #[gpui_kit::test]
    fn the_password_box_is_masked(cx: &mut TestAppContext) {
        let (dialog, _, cx) = mount(cx);
        let input = dialog.read_with(cx, |dialog, _| dialog.input.clone());
        assert!(input.read_with(cx, |input, _| input.presentation().is_masked()));
    }

    #[gpui_kit::test]
    fn confirm_is_disabled_until_a_password_is_typed(cx: &mut TestAppContext) {
        let (dialog, _, cx) = mount(cx);
        let before = can_confirm(&dialog, cx);
        type_password(&dialog, cx, "secret");
        assert_eq!((before, can_confirm(&dialog, cx)), (false, true));
    }

    #[gpui_kit::test]
    fn submitting_without_a_password_does_nothing(cx: &mut TestAppContext) {
        let (dialog, events, cx) = mount(cx);
        dialog.update(cx, PasswordDialog::submit);
        assert!(events.borrow().is_empty());
    }

    #[gpui_kit::test]
    fn submitting_reports_the_password(cx: &mut TestAppContext) {
        let (dialog, events, cx) = mount(cx);
        type_password(&dialog, cx, "secret");
        dialog.update(cx, PasswordDialog::submit);
        assert_eq!(
            events.borrow().as_slice(),
            [PasswordEvent::Submit("secret".into())]
        );
    }

    #[gpui_kit::test]
    fn a_second_submit_waits_for_the_answer(cx: &mut TestAppContext) {
        let (dialog, events, cx) = mount(cx);
        type_password(&dialog, cx, "secret");
        dialog.update(cx, |dialog, cx| {
            dialog.submit(cx);
            dialog.submit(cx);
        });
        assert_eq!(events.borrow().len(), 1);
    }

    #[gpui_kit::test]
    fn a_rejected_password_shows_the_message_and_allows_another_try(cx: &mut TestAppContext) {
        let (dialog, events, cx) = mount(cx);
        type_password(&dialog, cx, "secret");
        dialog.update(cx, |dialog, cx| {
            dialog.submit(cx);
            dialog.rejected("Wrong password".into(), cx);
            dialog.submit(cx);
        });
        let error = dialog.read_with(cx, |dialog, _| dialog.error().map(str::to_owned));
        assert_eq!(
            (events.borrow().len(), error),
            (2, None),
            "the second submit clears the old error"
        );
    }

    #[gpui_kit::test]
    fn rejection_keeps_the_dialog_message(cx: &mut TestAppContext) {
        let (dialog, _, cx) = mount(cx);
        dialog.update(cx, |dialog, cx| {
            dialog.rejected("Wrong password".into(), cx);
        });
        let error = dialog.read_with(cx, |dialog, _| dialog.error().map(str::to_owned));
        assert_eq!(error.as_deref(), Some("Wrong password"));
    }
}
