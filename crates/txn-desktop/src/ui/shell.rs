//! The window's content: the sign-in page until the user signs in, then the
//! app ([`TxnApp`]) until they sign out or the session ends.
//!
//! Signing in runs [`Client::sign_in`] and then loads the user's
//! [`UserSettings`] on tokio, awaiting the `JoinHandle` from a gpui task, so
//! the window never blocks. On success the remembered server and username
//! and a copy of the user's theme and colours are saved in `settings.toml`,
//! and the app opens on the user's start page with that user's import draft.
//! When the user has two-factor sign-in, the password step answers with a
//! challenge: the sign-in page shows its code step and [`Shell`] keeps the
//! challenge until the code is accepted, Back is pressed or it runs out. A
//! remembered-device token (kept per server and username in `settings.toml`)
//! is sent with the password so the code step is skipped while it is valid.
//! Signing out drops the app, which stops its poll timer, and shows the
//! sign-in page again.

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, Window, div,
};
use tokio::runtime::Handle;
use txn_client::{Challenge, Client, ClientError, DeviceToken, SignIn, SignInOptions, Verified};
use txn_core::api::SettingsResponse;
use txn_core::messages::{recovery_codes_left, signed_in};
use txn_core::{Remembered, ServerUrl, SignInFocus, Theme, UserSettings};

use crate::backend::{Backend, spawn_on};
use crate::import_draft;
use crate::settings::Settings;
use crate::ui::app::{DeviceForgotten, SettingsSaved, SignedOut, Status, TxnApp};
use crate::ui::palette::set_active_palette;
use crate::ui::settings_page::apply_appearance;
use crate::ui::sign_in::{
    BackRequested, CodeRequested, SignInRequested, SignInView, failure_focus,
};

/// The `User-Agent` this app signs in with (labels a remembered device).
const USER_AGENT: &str = concat!("txn-desktop/", env!("CARGO_PKG_VERSION"));

/// What the window shows, with the subscriptions to that view's events.
enum Screen {
    /// Not signed in.
    SignIn {
        view: Entity<SignInView>,
        _events: Vec<Subscription>,
    },
    /// Signed in.
    App {
        app: Entity<TxnApp>,
        _events: Vec<Subscription>,
    },
}

/// A password accepted and waiting for its code.
struct PendingCode {
    challenge: Arc<Challenge>,
    server: ServerUrl,
    remember: Option<Remembered>,
}

/// What the password step gave, after loading the settings of a signed-in
/// user.
enum Step {
    Signed(Client, SettingsResponse),
    Code(Challenge),
}

/// A finished code step.
struct CodeDone {
    verified: Verified,
    loaded: SettingsResponse,
}

/// Loads the user's settings; a session nobody can use is ended again.
async fn load_settings(client: Client) -> Result<(Client, SettingsResponse), ClientError> {
    match client.settings().await {
        Ok(loaded) => Ok((client, loaded)),
        Err(error) => {
            // Don't leave a session behind that nobody can use.
            let _ = client.sign_out().await;
            Err(error)
        }
    }
}

/// Root content of the main window.
pub struct Shell {
    /// Runs the server calls; must outlive the window.
    runtime: Handle,
    /// This computer's settings file: remembered sign-in and the last
    /// user's theme and colours.
    settings: Settings,
    settings_path: Option<PathBuf>,
    /// The two-factor challenge the code step answers.
    pending: Option<PendingCode>,
    /// Server and username of the open app, for forgetting its device token.
    signed_in_as: Option<(ServerUrl, String)>,
    /// Folder holding the per-user import drafts.
    draft_dir: Option<PathBuf>,
    screen: Screen,
    _appearance: Subscription,
}

impl Shell {
    /// Applies the cached theme and colours and shows the sign-in page,
    /// filled from the remembered server and username.
    pub fn new(
        runtime: Handle,
        settings: Settings,
        settings_path: Option<PathBuf>,
        draft_dir: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        set_active_palette(settings.colors, cx);
        apply_appearance(settings.theme, &settings.colors, false, window, cx);
        // While signed in the Settings page follows the OS itself.
        let appearance = cx.observe_window_appearance(window, |this: &mut Self, window, cx| {
            if matches!(this.screen, Screen::SignIn { .. }) && this.settings.theme == Theme::System
            {
                let settings = &this.settings;
                apply_appearance(settings.theme, &settings.colors, false, window, cx);
            }
        });
        let screen = sign_in_screen(settings.remembered.clone(), None, window, cx);
        Self {
            runtime,
            settings,
            settings_path,
            pending: None,
            signed_in_as: None,
            draft_dir,
            screen,
            _appearance: appearance,
        }
    }

    /// Signs in and loads the user's settings in the background, then opens
    /// the app, asks for the two-factor code or reports the error.
    fn sign_in(&mut self, request: &SignInRequested, window: &mut Window, cx: &mut Context<Self>) {
        let SignInRequested {
            server,
            credentials,
            remember,
        } = request.clone();
        self.pending = None;
        let device = self
            .settings
            .devices
            .get(&server, &credentials.username)
            .cloned();
        let sent_device = device.is_some();
        let task_server = server.clone();
        let task_credentials = credentials.clone();
        let task = spawn_on(&self.runtime, async move {
            let options = SignInOptions {
                user_agent: USER_AGENT,
                device: device.as_ref(),
            };
            match Client::sign_in(&task_server, &task_credentials, options).await? {
                SignIn::Signed(client) => {
                    let (client, loaded) = load_settings(client).await?;
                    Ok::<_, ClientError>(Step::Signed(client, loaded))
                }
                SignIn::TwoFactor(challenge) => Ok(Step::Code(challenge)),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            // The update only fails if the window has closed; nothing to do then.
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(Ok(Step::Signed(client, loaded))) => {
                    this.signed_in(client, loaded, remember, None, window, cx);
                }
                Ok(Ok(Step::Code(challenge))) => {
                    if sent_device {
                        // The server wanted a code despite the token: it expired
                        // or was forgotten, so it is no use any more.
                        this.forget_device_token(&server, &credentials.username);
                    }
                    this.ask_for_code(challenge, server, remember, window, cx);
                }
                Ok(Err(error)) => {
                    this.sign_in_failed(error.to_string(), failure_focus(&error), window, cx);
                }
                Err(error) => this.sign_in_failed(
                    format!("background task failed: {error}"),
                    SignInFocus::Password,
                    window,
                    cx,
                ),
            });
        })
        .detach();
    }

    /// Keeps `challenge` and shows the sign-in page's code step.
    fn ask_for_code(
        &mut self,
        challenge: Challenge,
        server: ServerUrl,
        remember: Option<Remembered>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending = Some(PendingCode {
            challenge: Arc::new(challenge),
            server,
            remember,
        });
        if let Screen::SignIn { view, .. } = &self.screen {
            view.update(cx, |view, cx| view.ask_for_code(window, cx));
        }
    }

    /// Answers the pending challenge with the typed code.
    fn send_code(&mut self, request: &CodeRequested, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = &self.pending else {
            // Nothing to answer (the page and the shell disagree): start over.
            self.sign_in_failed(
                txn_core::messages::SIGN_IN_AGAIN.to_owned(),
                SignInFocus::Password,
                window,
                cx,
            );
            return;
        };
        let challenge = pending.challenge.clone();
        let CodeRequested { code, remember } = request.clone();
        let task = spawn_on(&self.runtime, async move {
            let verified = challenge.verify(&code, remember).await?;
            match verified.client.settings().await {
                Ok(loaded) => Ok(CodeDone { verified, loaded }),
                Err(error) => {
                    // Don't leave a session behind that nobody can use.
                    let _ = verified.client.sign_out().await;
                    Err(error)
                }
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(Ok(done)) => this.code_accepted(done, window, cx),
                Ok(Err(error)) => this.code_failed(&error, window, cx),
                Err(error) => {
                    this.code_message(format!("background task failed: {error}"), window, cx);
                }
            });
        })
        .detach();
    }

    /// The code was right: remember the device token and open the app.
    fn code_accepted(&mut self, done: CodeDone, window: &mut Window, cx: &mut Context<Self>) {
        let CodeDone { verified, loaded } = done;
        let Some(pending) = self.pending.take() else {
            return;
        };
        let Verified {
            client,
            device,
            recovery_codes_left,
        } = verified;
        let stored = device.map_or(Ok(()), |token| {
            self.store_device_token(&pending.server, client.username(), token)
        });
        let left = recovery_codes_left;
        self.signed_in_after(client, loaded, pending.remember, stored, left, window, cx);
    }

    /// Shows what went wrong with the code on the code step, or goes back to
    /// the password step when the challenge ran out.
    fn code_failed(&mut self, error: &ClientError, window: &mut Window, cx: &mut Context<Self>) {
        let message = error.to_string();
        match error {
            ClientError::SignInAgain => {
                self.pending = None;
                self.sign_in_failed(message, SignInFocus::Password, window, cx);
            }
            ClientError::WrongCode => {
                if let Screen::SignIn { view, .. } = &self.screen {
                    view.update(cx, |view, cx| view.wrong_code(message, window, cx));
                }
            }
            _ => self.code_message(message, window, cx),
        }
    }

    fn code_message(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Screen::SignIn { view, .. } = &self.screen {
            view.update(cx, |view, cx| view.code_failed(message, window, cx));
        }
    }

    /// Saves a device token for `username` on `server`.
    fn store_device_token(
        &mut self,
        server: &ServerUrl,
        username: &str,
        token: DeviceToken,
    ) -> std::io::Result<()> {
        self.settings.devices.set(server, username, token);
        self.save()
    }

    /// Forgets the device token for `username` on `server`, if any.
    fn forget_device_token(&mut self, server: &ServerUrl, username: &str) {
        if self.settings.devices.forget(server, username) {
            // A failed save only leaves a dead token behind, which the next
            // sign-in forgets again.
            let _ = self.save();
        }
    }

    fn sign_in_failed(
        &mut self,
        message: String,
        focus: SignInFocus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Screen::SignIn { view, .. } = &self.screen {
            view.update(cx, |view, cx| view.failed(message, focus, window, cx));
        }
    }

    /// Saves what to remember and opens the app on the user's start page.
    /// `recovery_left` is set after a recovery code sign-in.
    fn signed_in(
        &mut self,
        client: Client,
        loaded: SettingsResponse,
        remember: Option<Remembered>,
        recovery_left: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.signed_in_after(client, loaded, remember, Ok(()), recovery_left, window, cx);
    }

    /// [`Self::signed_in`] after `stored` (saving a device token) went well
    /// or not.
    #[expect(clippy::too_many_arguments, reason = "one step of the sign-in")]
    fn signed_in_after(
        &mut self,
        client: Client,
        loaded: SettingsResponse,
        remember: Option<Remembered>,
        stored: std::io::Result<()>,
        recovery_left: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let user = loaded.settings;
        let status = match stored.and_then(|()| self.remember(remember, &user)) {
            Ok(()) => Status::Success(recovery_left.map_or_else(
                || signed_in(client.username()),
                |left| recovery_codes_left(client.username(), left),
            )),
            Err(error) => Status::Error(format!("Could not save settings: {error}")),
        };
        self.signed_in_as = Some((client.server().clone(), client.username().to_owned()));
        let draft_path = self
            .draft_dir
            .as_deref()
            .map(|dir| import_draft::path_for(dir, client.server(), client.username()));
        let backend = Backend::new(self.runtime.clone(), client);
        let app = cx.new(|cx| {
            TxnApp::new(
                backend,
                user,
                loaded.settings_version,
                draft_path,
                status,
                window,
                cx,
            )
        });
        let events = vec![
            cx.subscribe_in(&app, window, |this, _, event: &SignedOut, window, cx| {
                this.signed_out(event.0.clone(), window, cx);
            }),
            cx.subscribe(&app, |this, _, event: &SettingsSaved, _| {
                // Only a copy for the sign-in page; the server has the real one.
                let _ = this.cache_appearance(&event.0);
            }),
            cx.subscribe(&app, |this, _, _: &DeviceForgotten, _| {
                // Forgotten on the server (or two-factor turned off): the
                // token kept here is dead.
                if let Some((server, username)) = this.signed_in_as.clone() {
                    this.forget_device_token(&server, &username);
                }
            }),
        ];
        self.screen = Screen::App {
            app,
            _events: events,
        };
        cx.notify();
    }

    /// Stores `remember` and `user`'s theme and colours in the settings file
    /// when they changed.
    fn remember(
        &mut self,
        remember: Option<Remembered>,
        user: &UserSettings,
    ) -> std::io::Result<()> {
        let appearance_changed = self.settings.cache_appearance(user);
        if self.settings.remembered == remember && !appearance_changed {
            return Ok(());
        }
        self.settings.remembered = remember;
        self.save()
    }

    /// Keeps `user`'s theme and colours for the next sign-in page.
    fn cache_appearance(&mut self, user: &UserSettings) -> std::io::Result<()> {
        if self.settings.cache_appearance(user) {
            self.save()
        } else {
            Ok(())
        }
    }

    fn save(&self) -> std::io::Result<()> {
        match &self.settings_path {
            Some(path) => self.settings.save(path),
            None => Ok(()),
        }
    }

    /// Shows the sign-in page with `notice` (signed out, or the session
    /// ended).
    pub fn signed_out(&mut self, notice: Status, window: &mut Window, cx: &mut Context<Self>) {
        // Dropping the app stops its sync timer.
        self.pending = None;
        self.signed_in_as = None;
        self.screen = sign_in_screen(self.settings.remembered.clone(), Some(notice), window, cx);
        cx.notify();
    }

    /// The sign-in page, while it is shown.
    #[cfg(test)]
    fn sign_in_view(&self) -> Option<Entity<SignInView>> {
        match &self.screen {
            Screen::SignIn { view, .. } => Some(view.clone()),
            Screen::App { .. } => None,
        }
    }

    fn content(&self) -> AnyElement {
        match &self.screen {
            Screen::SignIn { view, .. } => view.clone().into_any_element(),
            Screen::App { app, .. } => app.clone().into_any_element(),
        }
    }
}

/// A new sign-in page, subscribed so it signs in when asked.
fn sign_in_screen(
    remembered: Option<Remembered>,
    notice: Option<Status>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Screen {
    let view = cx.new(|cx| SignInView::new(remembered, notice, window, cx));
    let events = vec![
        cx.subscribe_in(
            &view,
            window,
            |this, _, event: &SignInRequested, window, cx| this.sign_in(event, window, cx),
        ),
        cx.subscribe_in(
            &view,
            window,
            |this, _, event: &CodeRequested, window, cx| this.send_code(event, window, cx),
        ),
        cx.subscribe(&view, |this, _, _: &BackRequested, _| this.pending = None),
    ];
    Screen::SignIn {
        view,
        _events: events,
    }
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.content())
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{TestAppContext, VisualTestContext};
    use txn_core::colors::{Palette, Rgb};
    use txn_core::messages::{NOT_SIGNED_IN, SIGNED_OUT};

    use super::*;
    use crate::settings::tests::temp_settings_path;

    /// Mounts a shell; keep the returned runtime alive for the test.
    fn mount(
        cx: &mut TestAppContext,
        settings: Settings,
        path: Option<PathBuf>,
    ) -> (
        tokio::runtime::Runtime,
        Entity<Shell>,
        &mut VisualTestContext,
    ) {
        cx.update(gpui_kit::init);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let handle = runtime.handle().clone();
        let (shell, cx) = cx.add_window_view(move |window, cx| {
            Shell::new(handle, settings, path, None, window, cx)
        });
        cx.run_until_parked();
        (runtime, shell, cx)
    }

    fn remembering() -> Settings {
        Settings {
            remembered: Some(Remembered {
                server: "https://budget.example.com".into(),
                username: "me".into(),
            }),
            ..Settings::default()
        }
    }

    fn sign_in_form(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> txn_core::SignInForm {
        let view = shell
            .read_with(cx, |shell, _| shell.sign_in_view())
            .unwrap();
        view.read_with(cx, |view, _| view.form().clone())
    }

    fn sign_in_message(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Status> {
        let view = shell
            .read_with(cx, |shell, _| shell.sign_in_view())
            .unwrap();
        view.read_with(cx, |view, _| view.message().cloned())
    }

    #[gpui_kit::test]
    fn opens_on_the_sign_in_page(cx: &mut TestAppContext) {
        let (_runtime, shell, cx) = mount(cx, Settings::default(), None);
        assert!(shell.read_with(cx, |shell, _| shell.sign_in_view().is_some()));
    }

    #[gpui_kit::test]
    fn sign_in_page_is_filled_from_remembered_values(cx: &mut TestAppContext) {
        let (_runtime, shell, cx) = mount(cx, remembering(), None);
        let form = sign_in_form(&shell, cx);
        assert_eq!(
            (form.server.as_str(), form.username.as_str(), form.remember),
            ("https://budget.example.com", "me", true)
        );
    }

    #[gpui_kit::test]
    fn cached_dark_theme_applies_to_the_sign_in_page(cx: &mut TestAppContext) {
        let dark = Settings {
            theme: Theme::Dark,
            ..Settings::default()
        };
        let (_runtime, _, cx) = mount(cx, dark, None);
        assert!(cx.update(|_, cx| cx.theme().is_dark()));
    }

    #[gpui_kit::test]
    fn signing_out_shows_signed_out(cx: &mut TestAppContext) {
        let (_runtime, shell, cx) = mount(cx, Settings::default(), None);
        shell.update_in(cx, |shell, window, cx| {
            shell.signed_out(Status::Success(SIGNED_OUT.to_owned()), window, cx);
        });
        assert_eq!(
            sign_in_message(&shell, cx),
            Some(Status::Success(SIGNED_OUT.to_owned()))
        );
    }

    #[gpui_kit::test]
    fn ended_session_shows_not_signed_in(cx: &mut TestAppContext) {
        let (_runtime, shell, cx) = mount(cx, Settings::default(), None);
        shell.update_in(cx, |shell, window, cx| {
            shell.signed_out(Status::Error(NOT_SIGNED_IN.to_owned()), window, cx);
        });
        assert_eq!(
            sign_in_message(&shell, cx),
            Some(Status::Error(NOT_SIGNED_IN.to_owned()))
        );
    }

    #[gpui_kit::test]
    fn signing_out_keeps_the_remembered_values(cx: &mut TestAppContext) {
        let (_runtime, shell, cx) = mount(cx, remembering(), None);
        shell.update_in(cx, |shell, window, cx| {
            shell.signed_out(Status::Success(SIGNED_OUT.to_owned()), window, cx);
        });
        assert_eq!(
            sign_in_form(&shell, cx).server,
            "https://budget.example.com"
        );
    }

    fn dark_user() -> UserSettings {
        UserSettings {
            theme: Theme::Dark,
            colors: Palette {
                good: Some(Rgb::from_u32(0x0012_3456)),
                ..Palette::default()
            },
            ..UserSettings::default()
        }
    }

    mod devices {
        use super::*;

        fn server() -> ServerUrl {
            ServerUrl::parse("https://budget.example.com").unwrap()
        }

        #[gpui_kit::test]
        fn a_new_token_is_saved_to_the_file(cx: &mut TestAppContext) {
            let (_dir, path) = temp_settings_path();
            let (_runtime, shell, cx) = mount(cx, remembering(), Some(path.clone()));
            shell.update(cx, |shell, _| {
                shell
                    .store_device_token(&server(), "me", DeviceToken::new("tok"))
                    .unwrap();
            });
            let saved = Settings::load(&path).unwrap();
            assert_eq!(
                saved.devices.get(&server(), "me").map(DeviceToken::as_str),
                Some("tok")
            );
        }

        #[gpui_kit::test]
        fn forgetting_removes_the_token_from_the_file(cx: &mut TestAppContext) {
            let (_dir, path) = temp_settings_path();
            let (_runtime, shell, cx) = mount(cx, remembering(), Some(path.clone()));
            shell.update(cx, |shell, _| {
                shell
                    .store_device_token(&server(), "me", DeviceToken::new("tok"))
                    .unwrap();
                shell.forget_device_token(&server(), "me");
            });
            assert!(Settings::load(&path).unwrap().devices.is_empty());
        }

        #[gpui_kit::test]
        fn signing_out_keeps_the_token(cx: &mut TestAppContext) {
            let (_dir, path) = temp_settings_path();
            let (_runtime, shell, cx) = mount(cx, remembering(), Some(path));
            shell.update_in(cx, |shell, window, cx| {
                shell
                    .store_device_token(&server(), "me", DeviceToken::new("tok"))
                    .unwrap();
                shell.signed_out(Status::Success(SIGNED_OUT.to_owned()), window, cx);
            });
            let kept = shell.read_with(cx, |shell, _| {
                shell.settings.devices.get(&server(), "me").is_some()
            });
            assert!(kept);
        }

        #[gpui_kit::test]
        fn a_back_press_drops_the_challenge(cx: &mut TestAppContext) {
            let (_runtime, shell, cx) = mount(cx, remembering(), None);
            let view = shell
                .read_with(cx, |shell, _| shell.sign_in_view())
                .unwrap();
            view.update_in(cx, |view, window, cx| {
                view.ask_for_code(window, cx);
                view.back(cx);
            });
            assert!(shell.read_with(cx, |shell, _| shell.pending.is_none()));
        }
    }

    mod remember {
        use super::*;

        #[gpui_kit::test]
        fn changed_values_are_saved(cx: &mut TestAppContext) {
            let (_dir, path) = temp_settings_path();
            let (_runtime, shell, cx) = mount(cx, remembering(), Some(path.clone()));
            let settings = shell.update(cx, |shell, _| {
                shell
                    .remember(
                        Some(Remembered {
                            server: "http://localhost:3000".into(),
                            username: "you".into(),
                        }),
                        &UserSettings::default(),
                    )
                    .unwrap();
                shell.settings.clone()
            });
            assert_eq!(Settings::load(&path).unwrap(), settings);
        }

        #[gpui_kit::test]
        fn forgetting_removes_them_from_the_file(cx: &mut TestAppContext) {
            let (_dir, path) = temp_settings_path();
            remembering().save(&path).unwrap();
            let (_runtime, shell, cx) = mount(cx, remembering(), Some(path.clone()));
            shell.update(cx, |shell, _| {
                shell.remember(None, &UserSettings::default()).unwrap();
            });
            assert_eq!(Settings::load(&path).unwrap().remembered, None);
        }

        #[gpui_kit::test]
        fn the_users_theme_is_cached(cx: &mut TestAppContext) {
            let (_dir, path) = temp_settings_path();
            let (_runtime, shell, cx) = mount(cx, remembering(), Some(path.clone()));
            shell.update(cx, |shell, _| {
                shell
                    .remember(remembering().remembered, &dark_user())
                    .unwrap();
            });
            assert_eq!(Settings::load(&path).unwrap().theme, Theme::Dark);
        }

        #[gpui_kit::test]
        fn saved_settings_update_the_cache(cx: &mut TestAppContext) {
            let (_dir, path) = temp_settings_path();
            let (_runtime, shell, cx) = mount(cx, remembering(), Some(path.clone()));
            shell.update(cx, |shell, _| shell.cache_appearance(&dark_user()).unwrap());
            let saved = Settings::load(&path).unwrap();
            assert_eq!(
                (saved.theme, saved.colors, saved.remembered),
                (Theme::Dark, dark_user().colors, remembering().remembered)
            );
        }
    }
}
