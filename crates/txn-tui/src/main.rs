//! Terminal interface for the transaction budgeting app.
//!
//! Opens on the sign-in screen ([`signin::SignInScreen`]): the user types the
//! Postgres server, username and password and [`txn_core::Store::sign_in`]
//! connects to its `transactions` database. With "Remember me" ticked the
//! server and username are saved in the settings file. Then a ratatui event
//! loop runs the main app:
//! key presses go to [`app::App::handle_key`], which returns
//! [`command::Command`]s that are executed against the store; the results
//! are fed back with [`app::App::complete`].
//!
//! While waiting for a key the loop also watches the clock: every
//! "Sync every … minutes" (a saved setting) it reloads the data on its own
//! through [`autosync::SyncTimer`], so changes made in the desktop or web app
//! show up. F12 syncs straight away. Settings → Sign out closes the
//! connection and goes back to the sign-in screen.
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
mod signin;
mod text;
mod ui;

#[cfg(test)]
mod test_support;

use std::time::Instant;

use std::path::PathBuf;

use chrono::Local;
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event};
use txn_core::{Credentials, Store};

use crate::app::{App, Status};
use crate::autosync::SyncTimer;
use crate::command::{Command, execute};
use crate::settings::Settings;
use crate::signin::{SignInAction, SignInScreen};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let settings_file = settings::default_path();
    let preferences = load_settings(settings_file.as_deref());
    let mut terminal = ratatui::init();
    let result = sign_in_and_run(&mut terminal, preferences, settings_file).await;
    ratatui::restore();
    result
}

/// How the main app's event loop ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Exit {
    /// The user quit the application.
    Quit,
    /// The user signed out; show the sign-in screen again.
    SignOut,
}

/// Shows the sign-in screen, then the app, going back to the sign-in screen
/// after each sign out, until the user quits.
async fn sign_in_and_run(
    terminal: &mut DefaultTerminal,
    mut preferences: Settings,
    settings_file: Option<PathBuf>,
) -> anyhow::Result<()> {
    let mut screen = SignInScreen::new(preferences.remembered.clone());
    loop {
        let Some((store, credentials)) = sign_in(terminal, &mut screen).await? else {
            return Ok(());
        };
        let saved = remember(
            &mut preferences,
            &screen,
            &credentials,
            settings_file.as_deref(),
        );
        let mut app = App::new(Local::now().date_naive())
            .with_settings(preferences.clone(), settings_file.clone())
            .with_import_drafts(draft::default_dir());
        if let Err(message) = saved {
            app.status = Some(Status::error(message));
        }
        let mut app = app.with_session(&credentials);
        let loaded = execute(&store, &Command::Reload).await;
        app.complete(&Command::Reload, loaded.map_err(|e| e.to_string()));

        let exit = run(terminal, &mut app, &store).await;
        store.close().await;
        if exit? == Exit::Quit {
            return Ok(());
        }
        // Settings changed while signed in (startup tab, sync interval) are
        // kept for the next sign-in.
        preferences = app.preferences;
        screen = SignInScreen::signed_out(preferences.remembered.clone());
    }
}

/// Runs the sign-in screen until the user signs in (giving the store and
/// the credentials used) or quits (`None`).
async fn sign_in(
    terminal: &mut DefaultTerminal,
    screen: &mut SignInScreen,
) -> anyhow::Result<Option<(Store, Credentials)>> {
    loop {
        terminal.draw(|frame| ui::signin::render(screen, frame))?;
        let Event::Key(key) = event::read()? else {
            continue;
        };
        match screen.handle_key(&key) {
            None => {}
            Some(SignInAction::Quit) => return Ok(None),
            Some(SignInAction::Submit(credentials)) => {
                // Show "Signing in…" while connecting.
                terminal.draw(|frame| ui::signin::render(screen, frame))?;
                match Store::sign_in(&credentials).await {
                    Ok(store) => return Ok(Some((store, credentials))),
                    Err(error) => screen.failed(&error),
                }
            }
        }
    }
}

/// Saves (or forgets) the server and username as "Remember me" on `screen`
/// says, giving a status message if the settings file can't be written.
fn remember(
    preferences: &mut Settings,
    screen: &SignInScreen,
    credentials: &Credentials,
    settings_file: Option<&std::path::Path>,
) -> Result<(), String> {
    let remembered = screen.form.to_remember(credentials);
    if preferences.remembered == remembered {
        return Ok(());
    }
    let Some(path) = settings_file else {
        preferences.remembered = remembered;
        return Err(
            "Could not remember the sign-in: this system has no config directory".to_owned(),
        );
    };
    preferences
        .remember(remembered, path)
        .map_err(|error| format!("Could not save settings: {error}"))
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
/// resulting command until the user quits or signs out.
async fn run(terminal: &mut DefaultTerminal, app: &mut App, store: &Store) -> anyhow::Result<Exit> {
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
        match command {
            Command::Quit => return Ok(Exit::Quit),
            Command::SignOut => return Ok(Exit::SignOut),
            _ => {}
        }
        let result = execute(store, &command).await;
        timer.after(&command, result.is_ok(), Instant::now());
        app.complete(&command, result.map_err(|e| e.to_string()));
    }
}
