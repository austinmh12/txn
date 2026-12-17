//! The sign-in page the window opens on: server address, username, password
//! (masked, with a show/hide toggle) and "Remember me". Field state lives in
//! [`SignInForm`]; this view only mirrors it into gpui-component inputs.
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
use txn_client::ClientError;
use txn_core::messages::{
    BACK_BUTTON, CODE_HINT, CODE_LABEL, REMEMBER_DEVICE_LABEL, SIGNING_IN, TWO_FACTOR_TITLE,
};
use txn_core::two_factor::{TwoFactorForm, parse_code};
use txn_core::{Credentials, Remembered, ServerUrl, SignInField, SignInFocus, SignInForm};

use crate::ui::app::Status;
use crate::ui::style::{field, panel, success_color};

/// Width of the sign-in panel.
const PANEL_WIDTH: f32 = 380.;

/// The user asked to sign in with a valid form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInRequested {
    /// The server to sign in to.
    pub server: ServerUrl,
    /// Who to sign in as.
    pub credentials: Credentials,
    /// What to store for next time (`None` forgets stored values).
    pub remember: Option<Remembered>,
}

/// The user sent a code for the pending two-factor sign-in.
#[derive(Clone, PartialEq, Eq)]
pub struct CodeRequested {
    /// The code, normalised (6 digits or a recovery code).
    pub code: String,
    /// "Remember this device for 30 days".
    pub remember: bool,
}

impl std::fmt::Debug for CodeRequested {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodeRequested")
            .field("code", &"***")
            .field("remember", &self.remember)
            .finish()
    }
}

/// The user left the code step; the pending challenge is dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackRequested;

/// Which step of the page is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Server, username and password.
    Password,
    /// The authentication code.
    Code,
}

/// The sign-in page view.
pub struct SignInView {
    form: SignInForm,
    step: Step,
    code_form: TwoFactorForm,
    code: Entity<InputState>,
    server: Entity<InputState>,
    username: Entity<InputState>,
    password: Entity<InputState>,
    /// A sign-in is in progress: the button is disabled and submits ignored.
    busy: bool,
    /// The line under the button: "Signing in…", an error or a notice.
    message: Option<Status>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SignInRequested> for SignInView {}
impl EventEmitter<CodeRequested> for SignInView {}
impl EventEmitter<BackRequested> for SignInView {}

impl SignInView {
    /// The page filled from `remembered` (see [`SignInForm::new`]), showing
    /// `notice` (e.g. "Signed out") until the user signs in.
    pub fn new(
        remembered: Option<Remembered>,
        notice: Option<Status>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let form = SignInForm::new(remembered);
        let server = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://budget.example.com")
                .default_value(form.server.clone())
        });
        let username =
            cx.new(|cx| InputState::new(window, cx).default_value(form.username.clone()));
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let code = cx.new(|cx| InputState::new(window, cx));
        let subscriptions = vec![
            cx.subscribe_in(
                &code,
                window,
                |this, input, event, window, cx| match event {
                    InputEvent::Change => {
                        this.code_form.code = input.read(cx).value().to_string();
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.submit(window, cx),
                    InputEvent::Blur | InputEvent::Focus => {}
                },
            ),
            cx.subscribe_in(&server, window, |this, input, event, window, cx| {
                this.on_input(input, event, |form, text| form.server = text, window, cx);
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
            step: Step::Password,
            code_form: TwoFactorForm::default(),
            code,
            server,
            username,
            password,
            busy: false,
            message: notice,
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

    /// The step showing.
    #[cfg(test)]
    pub fn step(&self) -> Step {
        self.step
    }

    /// The code step's fields.
    #[cfg(test)]
    pub fn code_form(&self) -> &TwoFactorForm {
        &self.code_form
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

    /// The password was accepted but a code is needed: shows the code step
    /// with an empty box.
    pub fn ask_for_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.step = Step::Code;
        self.busy = false;
        self.message = None;
        self.code_form = TwoFactorForm::default();
        self.clear_code(window, cx);
        self.code.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    /// The code was wrong: shows `message`, clears the box and allows
    /// another try on the same step.
    pub fn wrong_code(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
        self.code_failed(message, window, cx);
        self.code_form.code.clear();
        self.clear_code(window, cx);
    }

    /// The code couldn't be checked (e.g. the server is busy): shows
    /// `message` and keeps the typed code.
    pub fn code_failed(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
        self.busy = false;
        self.message = Some(Status::Error(message));
        self.code.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    fn clear_code(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.code
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    /// Ticks or unticks "Remember this device for 30 days".
    pub fn set_remember_device(&mut self, remember: bool, cx: &mut Context<Self>) {
        self.code_form.remember = remember;
        cx.notify();
    }

    /// Leaves the code step for the password step and tells the owner to drop
    /// the pending challenge.
    pub fn back(&mut self, cx: &mut Context<Self>) {
        if self.step != Step::Code {
            return;
        }
        self.step = Step::Password;
        self.busy = false;
        self.message = None;
        cx.emit(BackRequested);
        cx.notify();
    }

    /// Sends the code step's code, or shows why it can't be sent.
    fn submit_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match parse_code(&self.code_form.code) {
            Ok(code) => {
                self.busy = true;
                self.message = Some(Status::Info(SIGNING_IN.to_owned()));
                cx.emit(CodeRequested {
                    code: code.as_str().to_owned(),
                    remember: self.code_form.remember,
                });
            }
            Err(error) => {
                self.message = Some(Status::Error(error.to_string()));
                self.code.update(cx, |input, cx| input.focus(window, cx));
            }
        }
        cx.notify();
    }

    /// Checks the form: shows why it can't be submitted, or emits
    /// [`SignInRequested`] and shows "Signing in…". Does nothing while busy.
    /// On the code step it sends the code instead.
    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if self.step == Step::Code {
            self.submit_code(window, cx);
            return;
        }
        let checked = self
            .form
            .server_url()
            .and_then(|server| Ok((server, self.form.credentials()?)));
        match checked {
            Ok((server, credentials)) => {
                self.busy = true;
                self.message = Some(Status::Info(SIGNING_IN.to_owned()));
                cx.emit(SignInRequested {
                    server,
                    credentials,
                    remember: self.form.to_remember(),
                });
            }
            Err(error) => {
                self.message = Some(Status::Error(error.to_string()));
                let focus = match error.field() {
                    SignInField::Server => SignInFocus::Server,
                    SignInField::Username => SignInFocus::Username,
                    SignInField::Password => SignInFocus::Password,
                };
                self.focus(focus, window, cx);
            }
        }
        cx.notify();
    }

    /// The sign-in failed with `message`: shows it, puts the cursor in
    /// `field` and allows another try. Always shows the password step (also
    /// when the code step's challenge ran out).
    pub fn failed(
        &mut self,
        message: String,
        field: SignInFocus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = false;
        self.step = Step::Password;
        self.message = Some(Status::Error(message));
        self.focus(field, window, cx);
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
            SignInFocus::Server => &self.server,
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

/// Where to put the cursor after a failed sign-in: Server when nothing
/// answered there (or something other than this app did), otherwise
/// Password.
pub fn failure_focus(error: &ClientError) -> SignInFocus {
    match error {
        ClientError::Unreachable { .. }
        | ClientError::Decode(_)
        | ClientError::Server { status: 404, .. } => SignInFocus::Server,
        ClientError::BadLogin
        | ClientError::Unauthorized
        | ClientError::WrongCode
        | ClientError::SignInAgain
        | ClientError::TwoFactorRequired
        | ClientError::Server { .. }
        | ClientError::Encode(_) => SignInFocus::Password,
    }
}

impl SignInView {
    /// The second step's panel.
    fn render_code_step(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.busy;
        let form = v_flex()
            .gap_3()
            .p_3()
            .child(field(CODE_LABEL, Input::new(&self.code).disabled(busy)))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(CODE_HINT),
            )
            .child(
                Checkbox::new("remember-device")
                    .label(REMEMBER_DEVICE_LABEL)
                    .checked(self.code_form.remember)
                    .disabled(busy)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.set_remember_device(*checked, cx);
                    })),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("sign-in-code")
                            .primary()
                            .label(if busy { SIGNING_IN } else { "Sign in" })
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    )
                    .child(
                        Button::new("sign-in-back")
                            .label(BACK_BUTTON)
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.back(cx))),
                    ),
            )
            .children(self.render_message(cx));
        panel(TWO_FACTOR_TITLE, cx).w(px(PANEL_WIDTH)).child(form)
    }
}

impl Render for SignInView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.step == Step::Code {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(cx.theme().background)
                .text_color(cx.theme().foreground)
                .child(self.render_code_step(cx));
        }
        let busy = self.busy;
        let form = v_flex()
            .gap_3()
            .p_3()
            .child(field("Server", Input::new(&self.server).disabled(busy)))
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
                    .child(
                        "The server's address, e.g. https://budget.example.com or \
                         localhost:3000. Remember me keeps the server and username, never the \
                         password.",
                    ),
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
        codes: Rc<RefCell<Vec<CodeRequested>>>,
        backs: Rc<RefCell<u32>>,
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
        notice: Option<Status>,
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
        let codes = Rc::new(RefCell::new(Vec::new()));
        let code_sink = codes.clone();
        let backs = Rc::new(RefCell::new(0));
        let back_sink = backs.clone();
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, event: &CodeRequested, _| {
                code_sink.borrow_mut().push(event.clone());
            })
            .detach();
            cx.subscribe(&view, move |_, _: &BackRequested, _| {
                *back_sink.borrow_mut() += 1;
            })
            .detach();
        });
        let mut harness = Harness {
            view,
            events,
            codes,
            backs,
            cx,
        };
        harness.draw();
        harness
    }

    fn remembered() -> Remembered {
        Remembered {
            server: "https://budget.example.com".into(),
            username: "me".into(),
        }
    }

    fn server(view: &SignInView) -> Entity<InputState> {
        view.server.clone()
    }

    fn username(view: &SignInView) -> Entity<InputState> {
        view.username.clone()
    }

    fn password(view: &SignInView) -> Entity<InputState> {
        view.password.clone()
    }

    fn filled(cx: &mut TestAppContext) -> Harness<'_> {
        let mut h = mount(cx, None, None);
        h.type_into(server, "localhost:3000");
        h.type_into(username, "alice");
        h.type_into(password, "secret");
        h
    }

    fn fail(h: &mut Harness<'_>, error: &ClientError) {
        let focus = failure_focus(error);
        let message = error.to_string();
        h.view.update_in(h.cx, |view, window, cx| {
            view.failed(message, focus, window, cx);
        });
        h.draw();
    }

    mod opening {
        use super::*;

        #[gpui_kit::test]
        fn blank_starts_in_server(cx: &mut TestAppContext) {
            let mut h = mount(cx, None, None);
            assert!(h.focused(server));
        }

        #[gpui_kit::test]
        fn remembered_values_are_filled_in(cx: &mut TestAppContext) {
            let mut h = mount(cx, Some(remembered()), None);
            assert_eq!(
                (h.value(server), h.value(username), h.value(password)),
                (
                    "https://budget.example.com".to_owned(),
                    "me".to_owned(),
                    String::new()
                )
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
            let mut h = mount(cx, None, Some(Status::Success("Signed out".into())));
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
            h.type_into(username, "alice");
            h.submit();
            assert_eq!(
                h.message(),
                Some(Status::Error("Enter the server's address".into()))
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
            h.type_into(server, "localhost");
            h.submit();
            assert!(h.focused(username));
        }

        #[gpui_kit::test]
        fn invalid_server_focuses_server(cx: &mut TestAppContext) {
            let mut h = mount(cx, None, None);
            h.type_into(server, "ftp://x");
            h.type_into(username, "alice");
            h.type_into(password, "secret");
            h.submit();
            assert!(h.focused(server));
        }

        #[gpui_kit::test]
        fn blank_password_focuses_password(cx: &mut TestAppContext) {
            let mut h = mount(cx, None, None);
            h.type_into(server, "localhost");
            h.type_into(username, "alice");
            h.submit();
            assert!(h.focused(password));
        }

        #[gpui_kit::test]
        fn valid_form_emits_the_credentials(cx: &mut TestAppContext) {
            let mut h = filled(cx);
            h.submit();
            assert_eq!(
                h.events.borrow().as_slice(),
                [SignInRequested {
                    server: ServerUrl::parse("http://localhost:3000").unwrap(),
                    credentials: Credentials {
                        username: "alice".into(),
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
        fn ticked_remember_me_remembers_server_and_username(cx: &mut TestAppContext) {
            let mut h = filled(cx);
            h.view.update(h.cx, |view, cx| view.set_remember(true, cx));
            h.submit();
            assert_eq!(
                h.events.borrow()[0].remember,
                Some(Remembered {
                    server: "http://localhost:3000".into(),
                    username: "alice".into(),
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
            fail(&mut h, &ClientError::BadLogin);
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
            fail(&mut h, &ClientError::BadLogin);
            assert_eq!(
                h.message(),
                Some(Status::Error("Wrong username or password".into()))
            );
        }

        #[gpui_kit::test]
        fn bad_login_focuses_password(cx: &mut TestAppContext) {
            let mut h = filled(cx);
            h.submit();
            fail(&mut h, &ClientError::BadLogin);
            assert!(h.focused(password));
        }

        #[gpui_kit::test]
        fn unreachable_server_focuses_server(cx: &mut TestAppContext) {
            let mut h = filled(cx);
            h.submit();
            fail(
                &mut h,
                &ClientError::Unreachable {
                    server: "http://localhost:3000".into(),
                    reason: "refused".into(),
                },
            );
            assert!(h.focused(server));
        }
    }

    fn code(view: &SignInView) -> Entity<InputState> {
        view.code.clone()
    }

    /// A page that has signed in with a password and now asks for a code.
    fn asking(cx: &mut TestAppContext) -> Harness<'_> {
        let mut h = filled(cx);
        h.submit();
        h.view.update_in(h.cx, SignInView::ask_for_code);
        h.draw();
        h
    }

    fn step(h: &mut Harness<'_>) -> Step {
        h.view.read_with(h.cx, |view, _| view.step())
    }

    mod code_step {
        use super::*;

        #[gpui_kit::test]
        fn asking_shows_the_code_step(cx: &mut TestAppContext) {
            let mut h = asking(cx);
            assert_eq!(step(&mut h), Step::Code);
        }

        #[gpui_kit::test]
        fn asking_allows_typing_the_code(cx: &mut TestAppContext) {
            let mut h = asking(cx);
            assert!(!h.busy() && h.focused(code));
        }

        #[gpui_kit::test]
        fn a_blank_code_is_not_sent(cx: &mut TestAppContext) {
            let mut h = asking(cx);
            h.submit();
            let sent = h.codes.borrow().len();
            assert_eq!(
                (sent, h.message()),
                (
                    0,
                    Some(Status::Error(txn_core::messages::CODE_MISSING.into()))
                )
            );
        }

        #[gpui_kit::test]
        fn a_bad_code_is_not_sent(cx: &mut TestAppContext) {
            let mut h = asking(cx);
            h.type_into(code, "12");
            h.submit();
            assert_eq!(
                h.message(),
                Some(Status::Error(txn_core::messages::CODE_INVALID.into()))
            );
        }

        #[gpui_kit::test]
        fn a_valid_code_is_sent_normalised(cx: &mut TestAppContext) {
            let mut h = asking(cx);
            h.type_into(code, "123 456");
            h.submit();
            assert_eq!(
                h.codes.borrow().as_slice(),
                [CodeRequested {
                    code: "123456".into(),
                    remember: false,
                }]
            );
        }

        #[gpui_kit::test]
        fn enter_sends_the_code(cx: &mut TestAppContext) {
            let mut h = asking(cx);
            h.type_into(code, "123456");
            h.press_enter();
            assert_eq!(h.codes.borrow().len(), 1);
        }

        #[gpui_kit::test]
        fn remembering_the_device_is_sent(cx: &mut TestAppContext) {
            let mut h = asking(cx);
            h.type_into(code, "123456");
            h.view
                .update(h.cx, |view, cx| view.set_remember_device(true, cx));
            h.submit();
            assert!(h.codes.borrow()[0].remember);
        }

        #[gpui_kit::test]
        fn a_recovery_code_is_sent(cx: &mut TestAppContext) {
            let mut h = asking(cx);
            h.type_into(code, "ABCD-EFGH-JK");
            h.submit();
            assert_eq!(h.codes.borrow()[0].code, "abcdefghjk");
        }

        #[gpui_kit::test]
        fn a_second_submit_waits_for_the_first(cx: &mut TestAppContext) {
            let mut h = asking(cx);
            h.type_into(code, "123456");
            h.submit();
            h.submit();
            assert_eq!(h.codes.borrow().len(), 1);
        }

        #[gpui_kit::test]
        fn a_wrong_code_keeps_the_step_and_clears_the_box(cx: &mut TestAppContext) {
            let mut h = asking(cx);
            h.type_into(code, "123456");
            h.submit();
            h.view.update_in(h.cx, |view, window, cx| {
                view.wrong_code("Wrong authentication code".into(), window, cx);
            });
            h.draw();
            assert_eq!(
                (step(&mut h), h.value(code), h.message(), h.busy()),
                (
                    Step::Code,
                    String::new(),
                    Some(Status::Error("Wrong authentication code".into())),
                    false
                )
            );
        }

        #[gpui_kit::test]
        fn a_wrong_code_allows_another_try(cx: &mut TestAppContext) {
            let mut h = asking(cx);
            h.type_into(code, "123456");
            h.submit();
            h.view.update_in(h.cx, |view, window, cx| {
                view.wrong_code("Wrong authentication code".into(), window, cx);
            });
            h.draw();
            h.type_into(code, "654321");
            h.submit();
            assert_eq!(h.codes.borrow().len(), 2);
        }

        #[gpui_kit::test]
        fn other_code_failures_keep_the_typed_code(cx: &mut TestAppContext) {
            let mut h = asking(cx);
            h.type_into(code, "123456");
            h.submit();
            h.view.update_in(h.cx, |view, window, cx| {
                view.code_failed("busy".into(), window, cx);
            });
            h.draw();
            assert_eq!(h.value(code), "123456");
        }

        #[gpui_kit::test]
        fn signing_in_again_returns_to_the_password_step(cx: &mut TestAppContext) {
            let mut h = asking(cx);
            let message = txn_core::messages::SIGN_IN_AGAIN.to_owned();
            h.view.update_in(h.cx, |view, window, cx| {
                view.failed(message, SignInFocus::Password, window, cx);
            });
            h.draw();
            assert_eq!(
                (step(&mut h), h.value(username)),
                (Step::Password, "alice".to_owned())
            );
        }

        #[gpui_kit::test]
        fn back_returns_to_the_password_step_and_says_so(cx: &mut TestAppContext) {
            let mut h = asking(cx);
            h.view.update(h.cx, SignInView::back);
            h.draw();
            assert_eq!((step(&mut h), *h.backs.borrow()), (Step::Password, 1));
        }

        #[gpui_kit::test]
        fn back_keeps_the_username_and_allows_signing_in(cx: &mut TestAppContext) {
            let mut h = asking(cx);
            h.view.update(h.cx, SignInView::back);
            h.draw();
            h.submit();
            assert_eq!(h.events.borrow().len(), 2);
        }

        #[gpui_kit::test]
        fn asking_again_starts_with_an_empty_code(cx: &mut TestAppContext) {
            let mut h = asking(cx);
            h.type_into(code, "123456");
            h.view.update_in(h.cx, SignInView::ask_for_code);
            h.draw();
            assert_eq!(h.value(code), "");
        }

        #[gpui_kit::test]
        fn typing_fills_the_code_form(cx: &mut TestAppContext) {
            let mut h = asking(cx);
            h.type_into(code, "123456");
            assert_eq!(
                h.view
                    .read_with(h.cx, |view, _| view.code_form().code.clone()),
                "123456"
            );
        }

        #[gpui_kit::test]
        fn the_code_is_never_in_debug_output(cx: &mut TestAppContext) {
            let mut h = asking(cx);
            h.type_into(code, "123456");
            h.submit();
            let debug = format!("{:?}", h.codes.borrow()[0]);
            assert!(!debug.contains("123456"));
        }
    }

    mod failure_focus {
        use super::*;

        #[test]
        fn bad_login_is_password() {
            assert_eq!(failure_focus(&ClientError::BadLogin), SignInFocus::Password);
        }

        #[test]
        fn unreachable_is_server() {
            let error = ClientError::Unreachable {
                server: String::new(),
                reason: String::new(),
            };
            assert_eq!(failure_focus(&error), SignInFocus::Server);
        }

        #[test]
        fn not_found_is_server() {
            let error = ClientError::Server {
                status: 404,
                message: "Not Found".into(),
            };
            assert_eq!(failure_focus(&error), SignInFocus::Server);
        }

        #[test]
        fn other_server_errors_are_password() {
            let error = ClientError::Server {
                status: 500,
                message: "boom".into(),
            };
            assert_eq!(failure_focus(&error), SignInFocus::Password);
        }
    }
}
