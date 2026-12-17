//! Terminal interface for the transaction budgeting app.
//!
//! Opens on the sign-in screen ([`signin::SignInScreen`]): the user types the
//! `txn-server` address, username and password and
//! [`txn_client::Client::sign_in`] starts a session. With "Remember me"
//! ticked the server and username are saved in the settings file. A user with
//! two-factor sign-in gets a second step for the authentication code; "Remember
//! this device" keeps the device token in the same file (see [`settings`]). The
//! user's settings (startup tab, pie size) are then loaded from the
//! server, and a ratatui event loop runs the main app:
//! key presses go to [`app::App::handle_key`], which returns
//! [`command::Command`]s that are executed through the client; the results
//! are fed back with [`app::App::complete`].
//!
//! While waiting for a key the loop also watches the clock: every
//! [`POLL_INTERVAL`] it asks the server for the user's change counters
//! (`GET /api/version`) and reloads the data and/or settings only when they
//! moved (or the date changed), so changes made in the desktop or web app
//! show up. F12 syncs straight away. Settings → Sign out ends the session and
//! goes back to the sign-in screen; so does any request the server answers
//! with "not signed in" (the session expired or was ended elsewhere).
//!
//! "Remember me" is read from [`settings::default_path`] before the terminal
//! UI starts, and an unfinished import is restored from
//! [`draft::default_dir`] (one file per server and username).

mod app;
mod command;
mod draft;
mod editor;
mod fields;
mod help;
mod pages;
mod prompt;
mod reaction;
mod settings;
mod signin;
mod text;
mod ui;

#[cfg(test)]
mod test_support;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use chrono::Local;
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event};
use txn_client::{Challenge, Client, SignIn, SignInOptions};
use txn_core::sync::POLL_INTERVAL;
use txn_core::{Remembered, ServerUrl, UserSettings, messages};

use crate::app::{App, Status};
use crate::command::{Command, error_text, execute};
use crate::draft::DraftStore;
use crate::settings::Settings;
use crate::signin::{SignInAction, SignInScreen, SignInStep};

/// The `User-Agent` this app signs in with (labels a remembered device).
const USER_AGENT: &str = concat!("txn-tui/", env!("CARGO_PKG_VERSION"));

/// Longest wait for the server to end the session when quitting.
const SIGN_OUT_ON_QUIT_TIMEOUT: Duration = Duration::from_secs(3);

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let settings_file = settings::default_path();
    let local = load_settings(settings_file.as_deref());
    let mut terminal = ratatui::init();
    let result = sign_in_and_run(&mut terminal, local, settings_file).await;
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
    /// The server no longer accepts the session; sign in again.
    SessionEnded,
}

/// Shows the sign-in screen, then the app, going back to the sign-in screen
/// after each sign out (or ended session), until the user quits.
async fn sign_in_and_run(
    terminal: &mut DefaultTerminal,
    mut local: Settings,
    settings_file: Option<PathBuf>,
) -> anyhow::Result<()> {
    let mut screen = SignInScreen::new(local.remembered.clone());
    loop {
        let Some(SignedIn {
            client,
            notice: sign_in_notice,
        }) = sign_in(terminal, &mut screen, &mut local, settings_file.as_deref()).await?
        else {
            return Ok(());
        };
        let saved = remember(&mut local, &screen, settings_file.as_deref());
        let notice = saved.err().map(Status::error).or(sign_in_notice);
        match run_session(
            terminal,
            &client,
            &mut local,
            settings_file.as_deref(),
            notice,
        )
        .await?
        {
            Exit::Quit => {
                // Best effort: the session would expire on its own anyway.
                let _ = tokio::time::timeout(SIGN_OUT_ON_QUIT_TIMEOUT, client.sign_out()).await;
                return Ok(());
            }
            Exit::SignOut => {
                // Signed out on this device even if the server can't be
                // told; the session then expires on its own.
                let _ = client.sign_out().await;
                screen = SignInScreen::signed_out(local.remembered.clone());
            }
            Exit::SessionEnded => {
                screen = SignInScreen::session_ended(Some(Remembered {
                    server: client.server().to_string(),
                    username: client.username().to_owned(),
                }));
                screen.form.remember = local.remembered.is_some();
            }
        }
    }
}

/// Loads the user's settings and data and runs the main app until the user
/// quits or signs out, or the server ends the session. `notice` is a message
/// to show in the status line first (such as Remember me not being saved).
/// `local` and `settings_file` are the device settings, where forgetting a
/// remembered device (Settings) removes its token.
async fn run_session(
    terminal: &mut DefaultTerminal,
    client: &Client,
    local: &mut Settings,
    settings_file: Option<&Path>,
    notice: Option<Status>,
) -> anyhow::Result<Exit> {
    let (loaded_settings, settings_error) = match client.settings().await {
        Ok(response) => (Some(response), None),
        Err(error) if error.is_unauthorized() => return Ok(Exit::SessionEnded),
        Err(error) => (None, Some(error.to_string())),
    };
    let drafts = draft::default_dir()
        .map(|dir| DraftStore::for_user(dir, client.server(), client.username()));
    let mut app = App::new(Local::now().date_naive());
    // Without settings the first poll tries them again.
    app = match loaded_settings {
        Some(response) => app
            .with_settings(response.settings)
            .with_settings_version(response.settings_version),
        None => app.with_settings(UserSettings::default()),
    }
    .with_import_drafts(drafts);
    if let Some(status) = notice.or_else(|| settings_error.map(Status::error)) {
        app.status = Some(status);
    }
    let mut app = app.with_session(client.server(), client.username());
    let loaded = execute(client, &Command::Reload).await;
    if loaded
        .as_ref()
        .is_err_and(txn_client::ClientError::is_unauthorized)
    {
        return Ok(Exit::SessionEnded);
    }
    app.complete(&Command::Reload, loaded.map_err(|e| e.to_string()));
    // The Settings status line; an old server without the route is fine.
    if let Ok(status) = execute(client, &Command::LoadTwoFactor).await {
        app.complete(&Command::LoadTwoFactor, Ok(status));
    }
    run(terminal, &mut app, client, local, settings_file).await
}

/// A finished sign-in.
struct SignedIn {
    /// The signed-in client.
    client: Client,
    /// What to say in the status line first (recovery codes left, or that
    /// the device token couldn't be saved).
    notice: Option<Status>,
}

/// A two-factor challenge waiting for a code, with the server it came from.
struct Pending {
    challenge: Challenge,
    server: ServerUrl,
}

/// Runs the sign-in screen until the user signs in or quits (`None`),
/// asking for the authentication code when the server wants one and keeping
/// the remembered device tokens in `local`.
async fn sign_in(
    terminal: &mut DefaultTerminal,
    screen: &mut SignInScreen,
    local: &mut Settings,
    settings_file: Option<&Path>,
) -> anyhow::Result<Option<SignedIn>> {
    let mut pending: Option<Pending> = None;
    loop {
        terminal.draw(|frame| ui::signin::render(screen, frame))?;
        let Event::Key(key) = event::read()? else {
            continue;
        };
        match screen.handle_key(&key) {
            None => {}
            Some(SignInAction::Quit) => return Ok(None),
            Some(SignInAction::Back) => pending = None,
            Some(SignInAction::Submit {
                server,
                credentials,
            }) => {
                // Show "Signing in…" while connecting.
                terminal.draw(|frame| ui::signin::render(screen, frame))?;
                let device = local.devices.get(&server, &credentials.username).cloned();
                let options = SignInOptions {
                    user_agent: USER_AGENT,
                    device: device.as_ref(),
                };
                match Client::sign_in(&server, &credentials, options).await {
                    Ok(SignIn::Signed(client)) => {
                        return Ok(Some(SignedIn {
                            client,
                            notice: None,
                        }));
                    }
                    Ok(SignIn::TwoFactor(challenge)) => {
                        if device.is_some() {
                            // The server refused the token (forgotten or
                            // expired): best effort to drop it.
                            let _ =
                                forget_device(local, &server, &credentials.username, settings_file);
                        }
                        pending = Some(Pending { challenge, server });
                        screen.asks_for_code();
                    }
                    Err(error) => screen.failed(&error),
                }
            }
            Some(SignInAction::Verify { code, remember }) => {
                let Some(waiting) = &pending else {
                    continue;
                };
                terminal.draw(|frame| ui::signin::render(screen, frame))?;
                match waiting.challenge.verify(&code, remember).await {
                    Ok(verified) => {
                        let username = verified.client.username().to_owned();
                        let notice = verified.recovery_codes_left.map(|left| {
                            Status::info(messages::recovery_codes_left(&username, left))
                        });
                        let saved = verified
                            .device
                            .map(|token| {
                                remember_device(
                                    local,
                                    &waiting.server,
                                    &username,
                                    token,
                                    settings_file,
                                )
                            })
                            .transpose();
                        return Ok(Some(SignedIn {
                            client: verified.client,
                            notice: saved.err().map(Status::error).or(notice),
                        }));
                    }
                    Err(error) => {
                        screen.failed(&error);
                        if screen.step == SignInStep::Password {
                            pending = None;
                        }
                    }
                }
            }
        }
    }
}

/// Keeps `token` as the remembered device of `username` on `server`.
fn remember_device(
    local: &mut Settings,
    server: &ServerUrl,
    username: &str,
    token: txn_client::DeviceToken,
    settings_file: Option<&Path>,
) -> Result<(), String> {
    let Some(path) = settings_file else {
        local.devices.set(server, username, token);
        return Err(
            "Could not remember this device: this system has no config directory".to_owned(),
        );
    };
    local
        .remember_device(server, username, token, path)
        .map_err(|error| format!("Could not save settings: {error}"))
}

/// Forgets the remembered device token of `username` on `server`, if any.
fn forget_device(
    local: &mut Settings,
    server: &ServerUrl,
    username: &str,
    settings_file: Option<&Path>,
) -> Result<(), String> {
    let Some(path) = settings_file else {
        local.devices.forget(server, username);
        return Ok(());
    };
    local
        .forget_device(server, username, path)
        .map_err(|error| format!("Could not save settings: {error}"))
}

/// Saves (or forgets) the server and username as "Remember me" on `screen`
/// says, giving a status message if the settings file can't be written.
fn remember(
    local: &mut Settings,
    screen: &SignInScreen,
    settings_file: Option<&Path>,
) -> Result<(), String> {
    let remembered = screen.form.to_remember();
    if local.remembered == remembered {
        return Ok(());
    }
    let Some(path) = settings_file else {
        local.remembered = remembered;
        return Err(
            "Could not remember the sign-in: this system has no config directory".to_owned(),
        );
    };
    local
        .remember(remembered, path)
        .map_err(|error| format!("Could not save settings: {error}"))
}

/// Reads the settings file at `path`, warning on stderr (before the
/// terminal UI takes over) and using the defaults if it can't be read.
fn load_settings(path: Option<&Path>) -> Settings {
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

/// Draws, waits for a key (or the next poll) and runs the
/// resulting command until the user quits or signs out, or the server ends
/// the session.
async fn run(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    client: &Client,
    local: &mut Settings,
    settings_file: Option<&Path>,
) -> anyhow::Result<Exit> {
    // The data was just loaded by `run_session`.
    let mut next_poll = Instant::now() + POLL_INTERVAL;
    loop {
        terminal.draw(|frame| ui::render(app, frame))?;
        let now = Instant::now();
        if now >= next_poll {
            if poll(client, app).await? == PollEnd::SessionEnded {
                return Ok(Exit::SessionEnded);
            }
            next_poll = Instant::now() + POLL_INTERVAL;
            continue;
        }
        if !event::poll(next_poll - now)? {
            continue;
        }
        let Event::Key(key) = event::read()? else {
            continue;
        };
        let Some(command) = app.handle_key(key) else {
            continue;
        };
        match command {
            Command::Quit => return Ok(Exit::Quit),
            Command::SignOut => return Ok(Exit::SignOut),
            _ => {}
        }
        let result = execute(client, &command).await;
        if result
            .as_ref()
            .is_err_and(txn_client::ClientError::is_unauthorized)
        {
            return Ok(Exit::SessionEnded);
        }
        let succeeded = result.is_ok();
        app.complete(&command, result.map_err(|e| error_text(&command, &e)));
        if succeeded && command.forgets_this_device() {
            // This device's token no longer works, so drop it too.
            if let Err(message) =
                forget_device(local, client.server(), client.username(), settings_file)
            {
                app.status = Some(Status::error(message));
            }
        }
    }
}

/// How a poll ended, as far as the loop cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PollEnd {
    /// Carry on (a failed poll is already in the status line).
    Continue,
    /// The server no longer accepts the session.
    SessionEnded,
}

/// Asks the server for the change counters and reloads the data and/or
/// settings that moved, silently (no "Synced" status). A failure shows once
/// per streak in the status line; a lost session ends the app's session.
async fn poll(client: &Client, app: &mut App) -> anyhow::Result<PollEnd> {
    let versions = match client.versions().await {
        Ok(versions) => versions,
        Err(error) if error.is_unauthorized() => return Ok(PollEnd::SessionEnded),
        Err(error) => {
            app.poll_failed(messages::sync_check_failed(&error.to_string()));
            return Ok(PollEnd::Continue);
        }
    };
    let needs = app.poll_succeeded(&versions, Local::now().date_naive());
    if needs.snapshot {
        let result = execute(client, &Command::Reload).await;
        if result
            .as_ref()
            .is_err_and(txn_client::ClientError::is_unauthorized)
        {
            return Ok(PollEnd::SessionEnded);
        }
        match result {
            Ok(_) => app.complete(&Command::Reload, result.map_err(|e| e.to_string())),
            Err(error) => app.poll_failed(messages::sync_check_failed(&error.to_string())),
        }
    }
    if needs.settings {
        match client.settings().await {
            Ok(response) => app.apply_settings(response),
            Err(error) if error.is_unauthorized() => return Ok(PollEnd::SessionEnded),
            Err(error) => app.poll_failed(messages::settings_load_failed(&error.to_string())),
        }
    }
    Ok(PollEnd::Continue)
}
