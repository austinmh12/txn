//! The window's content: the sign-in page until the user signs in, then the
//! app ([`TxnApp`]) until they sign out or the session ends.
//!
//! Signing in runs [`Client::sign_in`] and then loads the user's
//! [`UserSettings`] on tokio, awaiting the `JoinHandle` from a gpui task, so
//! the window never blocks. On success the remembered server and username
//! and a copy of the user's theme and colours are saved in `settings.toml`,
//! and the app opens on the user's start page with that user's import draft.
//! Signing out drops the app, which stops its poll timer, and shows the
//! sign-in page again.

use std::path::PathBuf;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, Window, div,
};
use tokio::runtime::Handle;
use txn_client::Client;
use txn_core::api::SettingsResponse;
use txn_core::messages::signed_in;
use txn_core::{Remembered, SignInFocus, Theme, UserSettings};

use crate::backend::{Backend, spawn_on};
use crate::import_draft;
use crate::settings::Settings;
use crate::ui::app::{SettingsSaved, SignedOut, Status, TxnApp};
use crate::ui::palette::set_active_palette;
use crate::ui::settings_page::apply_appearance;
use crate::ui::sign_in::{SignInRequested, SignInView, failure_focus};

/// What the window shows, with the subscriptions to that view's events.
enum Screen {
    /// Not signed in.
    SignIn {
        view: Entity<SignInView>,
        _events: Subscription,
    },
    /// Signed in.
    App {
        app: Entity<TxnApp>,
        _events: Vec<Subscription>,
    },
}

/// Root content of the main window.
pub struct Shell {
    /// Runs the server calls; must outlive the window.
    runtime: Handle,
    /// This computer's settings file: remembered sign-in and the last
    /// user's theme and colours.
    settings: Settings,
    settings_path: Option<PathBuf>,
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
            draft_dir,
            screen,
            _appearance: appearance,
        }
    }

    /// Signs in and loads the user's settings in the background, then opens
    /// the app or reports the error.
    fn sign_in(&mut self, request: &SignInRequested, window: &mut Window, cx: &mut Context<Self>) {
        let SignInRequested {
            server,
            credentials,
            remember,
        } = request.clone();
        let task = spawn_on(&self.runtime, async move {
            let client = Client::sign_in(&server, &credentials).await?;
            match client.settings().await {
                Ok(loaded) => Ok((client, loaded)),
                Err(error) => {
                    // Don't leave a session behind that nobody can use.
                    let _ = client.sign_out().await;
                    Err(error)
                }
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            // The update only fails if the window has closed; nothing to do then.
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(Ok((client, loaded))) => {
                    this.signed_in(client, loaded, remember, window, cx);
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
    fn signed_in(
        &mut self,
        client: Client,
        loaded: SettingsResponse,
        remember: Option<Remembered>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let user = loaded.settings;
        let status = match self.remember(remember, &user) {
            Ok(()) => Status::Success(signed_in(client.username())),
            Err(error) => Status::Error(format!("Could not save settings: {error}")),
        };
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
    let events = cx.subscribe_in(
        &view,
        window,
        |this, _, event: &SignInRequested, window, cx| this.sign_in(event, window, cx),
    );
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
