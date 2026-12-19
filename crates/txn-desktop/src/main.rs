//! Desktop (GPUI) interface for the transaction budgeting app.
//!
//! Starts a tokio runtime for the HTTP client, then opens a gpui window on
//! the sign-in page. Signing in talks to `txn-server` on that runtime, and
//! the views send server calls back to it.

// Release builds are a windowed Windows app, so no console window opens beside
// it. Debug builds keep the console for `eprintln!` output while developing.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod auto_backup_flow;
mod backend;
mod backup_flow;
mod command;
mod dates;
mod export_flow;
#[cfg(test)]
mod fixtures;
mod grid;
mod import_draft;
mod import_flow;
mod save_queue;
mod sessions_flow;
mod settings;
mod sync_state;
mod two_factor_flow;
mod ui;
mod undo_flow;

use std::cell::RefCell;
use std::rc::Rc;

use crate::settings::Settings;
use crate::ui::shell::Shell;
use anyhow::Context as _;
use gpui_kit::{AppContext as _, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};

fn main() -> anyhow::Result<()> {
    // reqwest needs tokio; gpui runs its own executor on the main thread. The
    // runtime lives for the whole program and gpui tasks await its JoinHandles.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .context("failed to start the tokio runtime")?;
    let runtime_handle = runtime.handle().clone();

    // The remembered sign-in and cached theme live in the OS config dir; an unreadable file only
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
                    Shell::new(
                        runtime_handle,
                        settings,
                        settings_path,
                        settings::app_dir(),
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
