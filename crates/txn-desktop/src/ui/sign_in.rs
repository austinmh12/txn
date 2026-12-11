//! The sign-in page the window opens on: server address, username, password
//! (masked) and "Remember me". Field state lives in [`SignInForm`]; this view
//! only mirrors it into gpui-component inputs.
//!
//! Sign in (or Enter in any box) checks the form. A valid form emits
//! [`SignInRequested`] and shows "Signing in…" until the owner calls
//! [`SignInView::failed`] or replaces the view with the app.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, h_flex, v_flex};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, Window, div, px,
};
use txn_core::messages::SIGNING_IN;
use txn_core::signin::{DATABASE_NAME, PORT};
use txn_core::{Credentials, Remembered, SignInField, SignInFocus, SignInForm};

use crate::ui::app::Status;
use crate::ui::style::{field, panel, success_color};

/// Width of the sign-in panel.
const PANEL_WIDTH: f32 = 380.;

/// The user asked to sign in with a valid form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInRequested {
    /// Who to connect as, and where.
    pub credentials: Credentials,
    /// What to store for next time (`None` forgets stored values).
    pub remember: Option<Remembered>,
}

/// The sign-in page view.
pub struct SignInView {
    form: SignInForm,
    host: Entity<InputState>,
    username: Entity<InputState>,
    password: Entity<InputState>,
    /// A sign-in is in progress: the button is disabled and submits ignored.
    busy: bool,
    /// The line under the button: "Signing in…", an error or a notice.
    message: Option<Status>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SignInRequested> for SignInView {}

impl SignInView {
    /// The page filled from `remembered` (see [`SignInForm::new`]), showing
    /// `notice` (e.g. "Signed out") until the user signs in.
    pub fn new(
        remembered: Option<Remembered>,
        notice: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let form = SignInForm::new(remembered);
        let host = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("localhost")
                .default_value(form.host.clone())
        });
        let username = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("postgres")
                .default_value(form.username.clone())
        });
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let subscriptions = vec![
            cx.subscribe_in(&host, window, |this, input, event, window, cx| {
                this.on_input(input, event, |form, text| form.host = text, window, cx);
            }),
            cx.subscribe_in(&username, window, |this, input, event, window, cx| {
                this.on_input(input, event, |form, text| form.username = text, window, cx);
            }),
            cx.subscribe_in(&password, window, |this, input, event, window, cx| {
                this.on_input(input, event, |form, text| form.password = text, window, cx);
            }),
        ];
        let this = Self {
            form,
            host,
            username,
            password,
            busy: false,
            message: notice.map(Status::Success),
            _subscriptions: subscriptions,
        };
        this.focus(this.form.first_empty_field(), window, cx);
        this
    }

    /// The current field values.
    #[cfg(test)]
    pub fn form(&self) -> &SignInForm {
        &self.form
    }

    /// Whether a sign-in is in progress.
    #[cfg(test)]
    pub fn is_busy(&self) -> bool {
        self.busy
    }

    /// The line shown under the Sign in button.
    #[cfg(test)]
    pub fn message(&self) -> Option<&Status> {
        self.message.as_ref()
    }

    /// Ticks or unticks "Remember me".
    pub fn set_remember(&mut self, remember: bool, cx: &mut Context<Self>) {
        self.form.remember = remember;
        cx.notify();
    }

    /// Checks the form: shows why it can't be submitted, or emits
    /// [`SignInRequested`] and shows "Signing in…". Does nothing while busy.
    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        match self.form.submit() {
            Ok(credentials) => {
                self.busy = true;
                self.message = Some(Status::Info(SIGNING_IN.to_owned()));
                let remember = self.form.to_remember(&credentials);
                cx.emit(SignInRequested {
                    credentials,
                    remember,
                });
            }
            Err(error) => {
                self.message = Some(Status::Error(error.to_string()));
                let focus = match error.field() {
                    SignInField::Host => SignInFocus::Host,
                    SignInField::Username => SignInFocus::Username,
                };
                self.focus(focus, window, cx);
            }
        }
        cx.notify();
    }

    /// The sign-in failed with `message`: shows it and allows another try.
    pub fn failed(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
        self.busy = false;
        self.message = Some(Status::Error(message));
        self.focus(SignInFocus::Password, window, cx);
        cx.notify();
    }

    /// Copies an input's text into the form, and submits on Enter.
    fn on_input(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        set: fn(&mut SignInForm, String),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                set(&mut self.form, input.read(cx).value().to_string());
                cx.notify();
            }
            InputEvent::PressEnter { .. } => self.submit(window, cx),
            InputEvent::Blur | InputEvent::Focus => {}
        }
    }

    /// Puts the cursor in `field` (the checkbox has no input, so Remember
    /// focuses Password).
    fn focus(&self, field: SignInFocus, window: &mut Window, cx: &mut Context<Self>) {
        let input = match field {
            SignInFocus::Host => &self.host,
            SignInFocus::Username => &self.username,
            SignInFocus::Password | SignInFocus::Remember => &self.password,
        };
        input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn render_message(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let (text, color) = match self.message.as_ref()? {
            Status::Info(text) => (text, cx.theme().muted_foreground),
            Status::Success(text) => (text, success_color(cx)),
            Status::Error(text) => (text, cx.theme().danger),
        };
        Some(div().text_sm().text_color(color).child(text.clone()))
    }
}

impl Render for SignInView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.busy;
        let form = v_flex()
            .gap_3()
            .p_3()
            .child(field("Server", Input::new(&self.host).disabled(busy)))
            .child(field("Username", Input::new(&self.username).disabled(busy)))
            .child(field(
                "Password",
                Input::new(&self.password).mask_toggle().disabled(busy),
            ))
            .child(
                Checkbox::new("remember-me")
                    .label("Remember me")
                    .checked(self.form.remember)
                    .disabled(busy)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.set_remember(*checked, cx);
                    })),
            )
            .child(
                h_flex().child(
                    Button::new("sign-in")
                        .primary()
                        .label(if busy { SIGNING_IN } else { "Sign in" })
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                ),
            )
            .children(self.render_message(cx))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!(
                        "Connects to the \"{DATABASE_NAME}\" database on port {PORT}, creating \
                         it if needed. Remember me keeps the server and username, never the \
                         password."
                    )),
            );
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(panel("Sign in", cx).w(px(PANEL_WIDTH)).child(form))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::{Focusable as _, TestAppContext, VisualTestContext};

    use super::*;

    struct Harness<'a> {
        view: Entity<SignInView>,
        events: Rc<RefCell<Vec<SignInRequested>>>,
        cx: &'a mut VisualTestContext,
    }

    impl Harness<'_> {
        fn draw(&mut self) {
            self.cx.run_until_parked();
            self.cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            self.cx.run_until_parked();
        }

        fn type_into(&mut self, pick: fn(&SignInView) -> Entity<InputState>, text: &str) {
            let input = self.view.read_with(self.cx, |view, _| pick(view));
            // Focus and blur events are derived from a drawn frame.
            self.draw();
            self.cx
                .update(|window, cx| input.focus_handle(cx).focus(window, cx));
            self.draw();
            self.cx.simulate_input(text);
            self.draw();
        }

        fn press_enter(&mut self) {
            self.cx.simulate_keystrokes("enter");
            self.draw();
        }

        fn submit(&mut self) {
            self.view.update_in(self.cx, SignInView::submit);
            self.draw();
        }

        fn message(&mut self) -> Option<Status> {
            self.view
                .read_with(self.cx, |view, _| view.message().cloned())
        }

        fn busy(&mut self) -> bool {
            self.view.read_with(self.cx, |view, _| view.is_busy())
        }

        fn focused(&mut self, pick: fn(&SignInView) -> Entity<InputState>) -> bool {
            let input = self.view.read_with(self.cx, |view, _| pick(view));
            self.cx
                .update(|window, cx| input.focus_handle(cx).is_focused(window))
        }

        fn value(&mut self, pick: fn(&SignInView) -> Entity<InputState>) -> String {
            let input = self.view.read_with(self.cx, |view, _| pick(view));
            input.read_with(self.cx, |input, _| input.value().to_string())
        }
    }

    fn mount(
        cx: &mut TestAppContext,
        remembered: Option<Remembered>,
        notice: Option<String>,
    ) -> Harness<'_> {
        cx.update(gpui_kit::init);
        let (view, cx) =
            cx.add_window_view(move |window, cx| SignInView::new(remembered, notice, window, cx));
        cx.update(|window, _| window.activate_window());
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, event: &SignInRequested, _| {
                sink.borrow_mut().push(event.clone());
            })
            .detach();
        });
        let mut harness = Harness { view, events, cx };
        harness.draw();
        harness
    }

    fn remembered() -> Remembered {
        Remembered {
            host: "db.local".into(),
            username: "me".into(),
        }
    }

    fn host(view: &SignInView) -> Entity<InputState> {
        view.host.clone()
    }

    fn username(view: &SignInView) -> Entity<InputState> {
        view.username.clone()
    }

    fn password(view: &SignInView) -> Entity<InputState> {
        view.password.clone()
    }

    fn filled(cx: &mut TestAppContext) -> Harness<'_> {
        let mut h = mount(cx, None, None);
        h.type_into(host, "localhost");
        h.type_into(username, "postgres");
        h.type_into(password, "secret");
        h
    }

    mod opening {
        use super::*;

        #[gpui_kit::test]
        fn blank_starts_in_server(cx: &mut TestAppContext) {
            let mut h = mount(cx, None, None);
            assert!(h.focused(host));
        }

        #[gpui_kit::test]
        fn remembered_values_are_filled_in(cx: &mut TestAppContext) {
            let mut h = mount(cx, Some(remembered()), None);
            assert_eq!(
                (h.value(host), h.value(username), h.value(password)),
                ("db.local".to_owned(), "me".to_owned(), String::new())
            );
        }

        #[gpui_kit::test]
        fn remembered_ticks_remember_me(cx: &mut TestAppContext) {
            let h = mount(cx, Some(remembered()), None);
            assert!(h.view.read_with(h.cx, |view, _| view.form().remember));
        }

        #[gpui_kit::test]
        fn remembered_starts_in_password(cx: &mut TestAppContext) {
            let mut h = mount(cx, Some(remembered()), None);
            assert!(h.focused(password));
        }

        #[gpui_kit::test]
        fn shows_the_notice(cx: &mut TestAppContext) {
            let mut h = mount(cx, None, Some("Signed out".into()));
            assert_eq!(h.message(), Some(Status::Success("Signed out".into())));
        }

        #[gpui_kit::test]
        fn password_is_masked(cx: &mut TestAppContext) {
            let h = mount(cx, None, None);
            let input = h.view.read_with(h.cx, |view, _| view.password.clone());
            assert!(input.read_with(h.cx, |input, _| input.presentation().is_masked()));
        }
    }

    mod submitting {
        use super::*;

        #[gpui_kit::test]
        fn blank_server_shows_the_validation_error(cx: &mut TestAppContext) {
            let mut h = mount(cx, None, None);
            h.type_into(username, "postgres");
            h.submit();
            assert_eq!(
                h.message(),
                Some(Status::Error("Enter the database server's address".into()))
            );
        }

        #[gpui_kit::test]
        fn blank_server_emits_nothing(cx: &mut TestAppContext) {
            let mut h = mount(cx, None, None);
            h.submit();
            assert!(h.events.borrow().is_empty());
        }

        #[gpui_kit::test]
        fn blank_username_focuses_username(cx: &mut TestAppContext) {
            let mut h = mount(cx, None, None);
            h.type_into(host, "localhost");
            h.submit();
            assert!(h.focused(username));
        }

        #[gpui_kit::test]
        fn valid_form_emits_the_credentials(cx: &mut TestAppContext) {
            let mut h = filled(cx);
            h.submit();
            assert_eq!(
                h.events.borrow().as_slice(),
                [SignInRequested {
                    credentials: Credentials {
                        host: "localhost".into(),
                        username: "postgres".into(),
                        password: "secret".into(),
                    },
                    remember: None,
                }]
            );
        }

        #[gpui_kit::test]
        fn enter_submits(cx: &mut TestAppContext) {
            let mut h = filled(cx);
            h.press_enter();
            assert_eq!(h.events.borrow().len(), 1);
        }

        #[gpui_kit::test]
        fn ticked_remember_me_remembers_host_and_username(cx: &mut TestAppContext) {
            let mut h = filled(cx);
            h.view.update(h.cx, |view, cx| view.set_remember(true, cx));
            h.submit();
            assert_eq!(
                h.events.borrow()[0].remember,
                Some(Remembered {
                    host: "localhost".into(),
                    username: "postgres".into(),
                })
            );
        }

        #[gpui_kit::test]
        fn shows_signing_in_while_busy(cx: &mut TestAppContext) {
            let mut h = filled(cx);
            h.submit();
            assert_eq!(
                (h.busy(), h.message()),
                (true, Some(Status::Info(SIGNING_IN.into())))
            );
        }

        #[gpui_kit::test]
        fn ignores_a_second_submit_while_busy(cx: &mut TestAppContext) {
            let mut h = filled(cx);
            h.submit();
            h.submit();
            assert_eq!(h.events.borrow().len(), 1);
        }

        #[gpui_kit::test]
        fn failure_shows_the_error_and_allows_a_retry(cx: &mut TestAppContext) {
            let mut h = filled(cx);
            h.submit();
            h.view.update_in(h.cx, |view, window, cx| {
                view.failed("Wrong username or password".into(), window, cx);
            });
            h.submit();
            let busy = h.busy();
            assert_eq!(
                (h.events.borrow().len(), busy),
                (2, true),
                "a retry after failing is submitted"
            );
        }

        #[gpui_kit::test]
        fn failure_message_is_shown(cx: &mut TestAppContext) {
            let mut h = filled(cx);
            h.submit();
            h.view.update_in(h.cx, |view, window, cx| {
                view.failed("Wrong username or password".into(), window, cx);
            });
            assert_eq!(
                h.message(),
                Some(Status::Error("Wrong username or password".into()))
            );
        }
    }
}
