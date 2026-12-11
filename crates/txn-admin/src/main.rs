//! `txn-admin` binary: parses arguments, connects with the owner role and
//! runs one command on a real terminal. The logic lives in the library.

use std::io::{self, BufRead, Write};
use std::process::ExitCode;

use clap::Parser;
use txn_admin::{Cli, Command, Console, ensure_database, run};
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
    if cli.command == Command::Migrate {
        ensure_database(&cli.database_url, &mut io::stdout().lock()).await?;
    }
    let store = Store::connect(&cli.database_url).await?;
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
