//! Desktop (GPUI) interface for the transaction budgeting app.
//!
//! Reads `DATABASE_URL` (from the environment or a `.env` file), connects to
//! Postgres on a tokio runtime, then opens a gpui window whose views send
//! database work back to that runtime.

mod backend;
mod command;
mod dates;
#[cfg(test)]
mod fixtures;
mod grid;
mod import_draft;
mod import_flow;
mod settings;
mod sync_state;
mod ui;

use std::cell::RefCell;
use std::rc::Rc;

use anyhow::Context as _;
use gpui_kit::{AppContext as _, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use txn_core::Store;

use crate::backend::Backend;
use crate::settings::Settings;
use crate::ui::app::TxnApp;

fn main() -> anyhow::Result<()> {
    // A missing .env file is fine when DATABASE_URL is already set.
    let _ = dotenvy::dotenv();
    let database_url =
        std::env::var("DATABASE_URL").context("DATABASE_URL is not set (add it to .env)")?;

    // sqlx needs tokio; gpui runs its own executor on the main thread. The
    // runtime lives for the whole program and gpui tasks await its JoinHandles.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .context("failed to start the tokio runtime")?;
    let store = runtime
        .block_on(Store::connect(&database_url))
        .context("failed to connect to the database")?;
    let backend = Backend::new(runtime.handle().clone(), store);

    // Preferences (theme) live in the OS config dir; an unreadable file only
    // costs the saved choice, so fall back to the defaults.
    let settings_path = settings::default_path();
    let settings = match settings_path.as_deref().map(Settings::load) {
        Some(Ok(settings)) => settings,
        Some(Err(error)) => {
            eprintln!("could not read settings, using defaults: {error}");
            Settings::default()
        }
        None => Settings::default(),
    };

    let open_error: Rc<RefCell<Option<anyhow::Error>>> = Rc::default();
    let report = Rc::clone(&open_error);
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Transactions".into()),
                    ..TitlebarOptions::default()
                }),
                ..WindowOptions::default()
            };
            let opened = gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| {
                    TxnApp::new(
                        backend,
                        settings,
                        settings_path,
                        import_draft::default_path(),
                        window,
                        cx,
                    )
                })
            });
            match opened {
                Ok(_) => cx.activate(true),
                Err(error) => {
                    *report.borrow_mut() = Some(error);
                    cx.quit();
                }
            }
        });
    let error = open_error.borrow_mut().take();
    error.map_or(Ok(()), |error| {
        Err(error.context("failed to open the window"))
    })
}
