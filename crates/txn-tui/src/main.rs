//! Terminal interface for the transaction budgeting app.
//!
//! Reads `DATABASE_URL` (from the environment or a `.env` file), connects to
//! Postgres through [`txn_core::Store`] and runs a ratatui event loop:
//! key presses go to [`app::App::handle_key`], which returns
//! [`command::Command`]s that are executed against the store; the results
//! are fed back with [`app::App::complete`].
//!
//! While waiting for a key the loop also watches the clock: every
//! "Sync every … minutes" (a saved setting) it reloads the data on its own
//! through [`autosync::SyncTimer`], so changes made in the desktop or web app
//! show up. F12 syncs straight away.
//!
//! Preferences such as the startup tab are read from
//! [`settings::default_path`] before the terminal UI starts, and an
//! unfinished import is restored from [`draft::default_dir`].

mod app;
mod autosync;
mod command;
mod draft;
mod editor;
mod fields;
mod pages;
mod prompt;
mod reaction;
mod settings;
mod text;
mod ui;

#[cfg(test)]
mod test_support;

use std::time::Instant;

use anyhow::Context;
use chrono::Local;
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event};
use txn_core::Store;

use crate::app::App;
use crate::autosync::SyncTimer;
use crate::command::{Command, execute};
use crate::settings::Settings;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // A missing .env file is fine when DATABASE_URL is set another way.
    let _ = dotenvy::dotenv();
    let url = std::env::var("DATABASE_URL")
        .context("DATABASE_URL is not set; add it to the environment or a .env file")?;
    let store = Store::connect(&url)
        .await
        .context("could not connect to the database")?;

    let settings_file = settings::default_path();
    let preferences = load_settings(settings_file.as_deref());
    let mut app = App::new(Local::now().date_naive())
        .with_settings(preferences, settings_file)
        .with_import_drafts(draft::default_dir());
    let loaded = execute(&store, &Command::Reload).await;
    app.complete(&Command::Reload, loaded.map_err(|e| e.to_string()));

    let terminal = ratatui::init();
    let result = run(terminal, &mut app, &store).await;
    ratatui::restore();
    result
}

/// Reads the settings file at `path`, warning on stderr (before the
/// terminal UI takes over) and using the defaults if it can't be read.
fn load_settings(path: Option<&std::path::Path>) -> Settings {
    let Some(path) = path else {
        eprintln!("warning: no config directory found; using default settings");
        return Settings::default();
    };
    Settings::load(path).unwrap_or_else(|error| {
        eprintln!(
            "warning: could not read settings file {}: {error}; using default settings",
            path.display()
        );
        Settings::default()
    })
}

/// Draws, waits for a key (or the next automatic sync) and runs the
/// resulting command until the user quits.
async fn run(mut terminal: DefaultTerminal, app: &mut App, store: &Store) -> anyhow::Result<()> {
    // The data was just loaded by `main`.
    let mut timer = SyncTimer::new(app.preferences.sync_minutes, Instant::now());
    loop {
        terminal.draw(|frame| ui::render(app, frame))?;
        // A changed "Sync every" setting takes effect straight away.
        timer.set_minutes(app.preferences.sync_minutes);
        let command = if timer.is_due(Instant::now()) {
            // Silent on success; a failure shows in the status line.
            Command::Reload
        } else {
            if !event::poll(timer.wait(Instant::now()))? {
                continue;
            }
            let Event::Key(key) = event::read()? else {
                continue;
            };
            let Some(command) = app.handle_key(key) else {
                continue;
            };
            command
        };
        if command == Command::Quit {
            return Ok(());
        }
        let result = execute(store, &command).await;
        timer.after(&command, result.is_ok(), Instant::now());
        app.complete(&command, result.map_err(|e| e.to_string()));
    }
}
