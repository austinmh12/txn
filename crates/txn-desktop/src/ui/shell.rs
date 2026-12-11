//! The window's content: the sign-in page until the user signs in, then the
//! app ([`TxnApp`]) until they sign out.
//!
//! Signing in runs [`Store::sign_in`] on tokio and awaits its `JoinHandle`
//! from a gpui task, so the window never blocks. On success the remembered
//! server and username are saved (or forgotten) in `settings.toml` and the
//! app opens on the saved start page. Signing out drops the app, which stops
//! its sync timer, and shows the sign-in page again.

use std::path::PathBuf;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, Window, div,
};
use tokio::runtime::Handle;
use txn_core::messages::{SIGNED_OUT, signed_in};
use txn_core::{Credentials, Remembered, Store};

use crate::backend::{Backend, spawn_on};
use crate::settings::{Settings, ThemeChoice};
use crate::ui::app::{SignedOut, Status, TxnApp};
use crate::ui::palette::set_active_palette;
use crate::ui::settings_page::apply_appearance;
use crate::ui::sign_in::{SignInRequested, SignInView};

/// What the window shows, with the subscription to that view's events.
enum Screen {
    /// Not signed in.
    SignIn {
        view: Entity<SignInView>,
        _events: Subscription,
    },
    /// Signed in.
    App {
        app: Entity<TxnApp>,
        _events: Subscription,
    },
}

/// Root content of the main window.
pub struct Shell {
    /// Runs the database work; must outlive the window.
    runtime: Handle,
    /// The settings as last chosen; the Settings page owns them while
    /// signed in and hands them back on sign out.
    settings: Settings,
    settings_path: Option<PathBuf>,
    draft_path: Option<PathBuf>,
    screen: Screen,
    _appearance: Subscription,
}

impl Shell {
    /// Applies the saved theme and colours and shows the sign-in page, filled
    /// from the remembered server and username.
    pub fn new(
        runtime: Handle,
        settings: Settings,
        settings_path: Option<PathBuf>,
        draft_path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        set_active_palette(settings.colors, cx);
        apply_appearance(&settings, false, window, cx);
        // While signed in the Settings page follows the OS itself.
        let appearance = cx.observe_window_appearance(window, |this: &mut Self, window, cx| {
            if matches!(this.screen, Screen::SignIn { .. })
                && this.settings.theme == ThemeChoice::System
            {
                apply_appearance(&this.settings, false, window, cx);
            }
        });
        let screen = sign_in_screen(settings.remembered.clone(), None, window, cx);
        Self {
            runtime,
            settings,
            settings_path,
            draft_path,
            screen,
            _appearance: appearance,
        }
    }

    /// Connects in the background, then opens the app or reports the error.
    fn sign_in(&mut self, request: &SignInRequested, window: &mut Window, cx: &mut Context<Self>) {
        let SignInRequested {
            credentials,
            remember,
        } = request.clone();
        let connecting = credentials.clone();
        let task = spawn_on(
            &self.runtime,
            async move { Store::sign_in(&connecting).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            // The update only fails if the window has closed; nothing to do then.
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(Ok(store)) => this.signed_in(store, &credentials, remember, window, cx),
                Ok(Err(error)) => this.sign_in_failed(error.to_string(), window, cx),
                Err(error) => {
                    this.sign_in_failed(format!("background task failed: {error}"), window, cx);
                }
            });
        })
        .detach();
    }

    fn sign_in_failed(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Screen::SignIn { view, .. } = &self.screen {
            view.update(cx, |view, cx| view.failed(message, window, cx));
        }
    }

    /// Saves what to remember and opens the app on the start page.
    fn signed_in(
        &mut self,
        store: Store,
        credentials: &Credentials,
        remember: Option<Remembered>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let status = match self.remember(remember) {
            Ok(()) => Status::Success(signed_in(credentials)),
            Err(error) => Status::Error(format!("Could not save settings: {error}")),
        };
        let backend = Backend::new(self.runtime.clone(), store);
        let settings = self.settings.clone();
        let settings_path = self.settings_path.clone();
        let draft_path = self.draft_path.clone();
        let app = cx.new(|cx| {
            TxnApp::new(
                backend,
                settings,
                settings_path,
                draft_path,
                status,
                window,
                cx,
            )
        });
        let events = cx.subscribe_in(&app, window, |this, _, event: &SignedOut, window, cx| {
            this.signed_out(event.0.clone(), window, cx);
        });
        self.screen = Screen::App {
            app,
            _events: events,
        };
        cx.notify();
    }

    /// Stores `remember` in the settings file when it changed.
    fn remember(&mut self, remember: Option<Remembered>) -> std::io::Result<()> {
        if self.settings.remembered == remember {
            return Ok(());
        }
        self.settings.remembered = remember;
        match &self.settings_path {
            Some(path) => self.settings.save(path),
            None => Ok(()),
        }
    }

    /// Shows the sign-in page after signing out, keeping `settings` (as the
    /// Settings page last had them).
    pub fn signed_out(&mut self, settings: Settings, window: &mut Window, cx: &mut Context<Self>) {
        self.settings = settings;
        // Dropping the app stops its sync timer.
        self.screen = sign_in_screen(
            self.settings.remembered.clone(),
            Some(SIGNED_OUT.to_owned()),
            window,
            cx,
        );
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
    notice: Option<String>,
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

    use super::*;

    /// Mounts a shell; keep the returned runtime alive for the test.
    fn mount(
        cx: &mut TestAppContext,
        settings: Settings,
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
            Shell::new(handle, settings, None, None, window, cx)
        });
        cx.run_until_parked();
        (runtime, shell, cx)
    }

    fn remembering() -> Settings {
        Settings {
            remembered: Some(Remembered {
                host: "db.local".into(),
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

    #[gpui_kit::test]
    fn opens_on_the_sign_in_page(cx: &mut TestAppContext) {
        let (_runtime, shell, cx) = mount(cx, Settings::default());
        assert!(shell.read_with(cx, |shell, _| shell.sign_in_view().is_some()));
    }

    #[gpui_kit::test]
    fn sign_in_page_is_filled_from_remembered_values(cx: &mut TestAppContext) {
        let (_runtime, shell, cx) = mount(cx, remembering());
        let form = sign_in_form(&shell, cx);
        assert_eq!(
            (form.host.as_str(), form.username.as_str(), form.remember),
            ("db.local", "me", true)
        );
    }

    #[gpui_kit::test]
    fn saved_dark_theme_applies_to_the_sign_in_page(cx: &mut TestAppContext) {
        let dark = Settings {
            theme: ThemeChoice::Dark,
            ..Settings::default()
        };
        let (_runtime, _, cx) = mount(cx, dark);
        assert!(cx.update(|_, cx| cx.theme().is_dark()));
    }

    #[gpui_kit::test]
    fn signing_out_shows_signed_out(cx: &mut TestAppContext) {
        let (_runtime, shell, cx) = mount(cx, Settings::default());
        shell.update_in(cx, |shell, window, cx| {
            shell.signed_out(remembering(), window, cx);
        });
        let view = shell
            .read_with(cx, |shell, _| shell.sign_in_view())
            .unwrap();
        assert_eq!(
            view.read_with(cx, |view, _| view.message().cloned()),
            Some(Status::Success(SIGNED_OUT.to_owned()))
        );
    }

    #[gpui_kit::test]
    fn signing_out_keeps_the_remembered_values(cx: &mut TestAppContext) {
        let (_runtime, shell, cx) = mount(cx, Settings::default());
        shell.update_in(cx, |shell, window, cx| {
            shell.signed_out(remembering(), window, cx);
        });
        assert_eq!(sign_in_form(&shell, cx).host, "db.local");
    }

    mod remember {
        use super::*;
        use crate::settings::tests::temp_settings_path;

        fn shell_settings(cx: &mut TestAppContext, path: PathBuf) -> Settings {
            cx.update(gpui_kit::init);
            let runtime = tokio::runtime::Builder::new_current_thread()
                .build()
                .unwrap();
            let handle = runtime.handle().clone();
            let (shell, cx) = cx.add_window_view(move |window, cx| {
                Shell::new(handle, remembering(), Some(path), None, window, cx)
            });
            shell.update(cx, |shell, _| {
                shell
                    .remember(Some(Remembered {
                        host: "other".into(),
                        username: "you".into(),
                    }))
                    .unwrap();
                shell.settings.clone()
            })
        }

        #[gpui_kit::test]
        fn changed_values_are_saved(cx: &mut TestAppContext) {
            let (_dir, path) = temp_settings_path();
            let settings = shell_settings(cx, path.clone());
            assert_eq!(Settings::load(&path).unwrap(), settings);
        }

        #[gpui_kit::test]
        fn forgetting_removes_them_from_the_file(cx: &mut TestAppContext) {
            let (_dir, path) = temp_settings_path();
            remembering().save(&path).unwrap();
            cx.update(gpui_kit::init);
            let runtime = tokio::runtime::Builder::new_current_thread()
                .build()
                .unwrap();
            let handle = runtime.handle().clone();
            let file = path.clone();
            let (shell, cx) = cx.add_window_view(move |window, cx| {
                Shell::new(handle, remembering(), Some(file), None, window, cx)
            });
            shell.update(cx, |shell, _| shell.remember(None).unwrap());
            assert_eq!(Settings::load(&path).unwrap().remembered, None);
        }
    }
}
