//! `txn-admin` binary: parses arguments, connects with the owner role and
//! runs one command on a real terminal. The logic lives in the library.

use std::io::{self, BufRead, Write};
use std::process::ExitCode;

use anyhow::Context;
use clap::Parser;
use txn_admin::{Cli, Command, Console, DATABASE_URL_ENV, ensure_database, gen_key, run};
use txn_core::Store;

/// The real terminal: prompts on stderr, passwords read without echo.
struct Terminal;

impl Console for Terminal {
    fn read_password(&mut self, prompt: &str) -> io::Result<String> {
        rpassword::prompt_password(prompt)
    }

    fn confirm(&mut self, question: &str) -> io::Result<bool> {
        let mut stderr = io::stderr();
        write!(stderr, "{question} [y/N] ")?;
        stderr.flush()?;
        let mut answer = String::new();
        io::stdin().lock().read_line(&mut answer)?;
        Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match execute(&cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("txn-admin: {error:#}");
            ExitCode::FAILURE
        }
    }
}

async fn execute(cli: &Cli) -> anyhow::Result<()> {
    if !cli.command.needs_database() {
        return Ok(gen_key(&mut io::stdout().lock())?);
    }
    let database_url = cli
        .database_url
        .as_deref()
        .with_context(|| format!("give --database-url or set {DATABASE_URL_ENV}"))?;
    if cli.command == Command::Migrate {
        ensure_database(database_url, &mut io::stdout().lock()).await?;
    }
    let store = Store::connect(database_url).await?;
    let result = run(
        &store,
        &cli.command,
        &mut Terminal,
        &mut io::stdout().lock(),
    )
    .await;
    store.close().await;
    Ok(result?)
}
