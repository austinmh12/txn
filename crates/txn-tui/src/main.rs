//! Terminal interface for the transaction budgeting app.
//!
//! Reads `DATABASE_URL` (from the environment or a `.env` file), connects to
//! Postgres through [`txn_core::Store`] and runs a ratatui event loop:
//! key presses go to [`app::App::handle_key`], which returns
//! [`command::Command`]s that are executed against the store; the results
//! are fed back with [`app::App::complete`].

mod app;
mod command;
mod editor;
mod fields;
mod pages;
mod prompt;
mod reaction;
mod text;
mod ui;

#[cfg(test)]
mod test_support;

use anyhow::Context;
use chrono::Local;
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event};
use txn_core::Store;

use crate::app::App;
use crate::command::{Command, execute};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // A missing .env file is fine when DATABASE_URL is set another way.
    let _ = dotenvy::dotenv();
    let url = std::env::var("DATABASE_URL")
        .context("DATABASE_URL is not set; add it to the environment or a .env file")?;
    let store = Store::connect(&url)
        .await
        .context("could not connect to the database")?;

    let mut app = App::new(Local::now().date_naive());
    let loaded = execute(&store, &Command::Reload).await;
    app.complete(&Command::Reload, loaded.map_err(|e| e.to_string()));

    let terminal = ratatui::init();
    let result = run(terminal, &mut app, &store).await;
    ratatui::restore();
    result
}

/// Draws, waits for a key and runs the resulting command until the user quits.
async fn run(mut terminal: DefaultTerminal, app: &mut App, store: &Store) -> anyhow::Result<()> {
    loop {
        terminal.draw(|frame| ui::render(app, frame))?;
        let Event::Key(key) = event::read()? else {
            continue;
        };
        let Some(command) = app.handle_key(key) else {
            continue;
        };
        if command == Command::Quit {
            return Ok(());
        }
        let result = execute(store, &command).await;
        app.complete(&command, result.map_err(|e| e.to_string()));
    }
}
