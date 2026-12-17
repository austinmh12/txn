//! `txn-admin`: the administrator's command line for a transaction-app
//! database. It applies migrations and manages user accounts (there is no
//! sign-up; the admin creates every user).
//!
//! The commands are plain async functions over [`Store`], with prompts going
//! through a [`Console`] and results written to any [`Write`], so tests can
//! drive them without a terminal. `main.rs` only parses arguments, connects
//! and supplies the real terminal.

use std::collections::BTreeSet;
use std::io::{self, Write};

use clap::{Parser, Subcommand};
use txn_core::{
    PasswordError, SecretKey, Store, StoreError, ValidationError, names_match, require_name,
    validate_new_password,
};

/// Environment variable that supplies the database URL when `--database-url`
/// is not given.
pub const DATABASE_URL_ENV: &str = "TXN_ADMIN_DATABASE_URL";

/// Command line arguments.
#[derive(Debug, Parser)]
#[command(
    name = "txn-admin",
    version,
    about = "Manage a transaction-app database: migrations and users"
)]
pub struct Cli {
    /// Postgres URL of the database, using the owner/admin role
    /// (e.g. `postgres://postgres:secret@localhost:5432/transactions`).
    /// Every command but `gen-key` needs it.
    #[arg(long, env = DATABASE_URL_ENV, hide_env_values = true)]
    pub database_url: Option<String>,

    /// What to do.
    #[command(subcommand)]
    pub command: Command,
}

/// One admin command.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum Command {
    /// Apply any pending database migrations.
    Migrate,
    /// Create a user; prompts for their password twice.
    AddUser {
        /// The new username (unique, ignoring case).
        name: String,
    },
    /// Set a user's password; prompts twice and signs them out everywhere.
    SetPassword {
        /// The username.
        name: String,
    },
    /// Delete a user and all their data.
    RemoveUser {
        /// The username.
        name: String,
        /// Don't ask for confirmation.
        #[arg(long)]
        yes: bool,
    },
    /// List every username.
    ListUsers,
    /// Print a new random `TXN_SECRET_KEY` (no database needed).
    GenKey,
    /// Turn off a user's two-factor sign-in (lost phone and recovery codes)
    /// and forget their remembered devices.
    #[command(name = "disable-2fa")]
    Disable2fa {
        /// The username.
        name: String,
    },
}

impl Command {
    /// Whether the command works on a database (all but `gen-key`).
    #[must_use]
    pub fn needs_database(&self) -> bool {
        *self != Self::GenKey
    }
}

/// Interactive input: passwords (never echoed) and yes/no questions.
pub trait Console {
    /// Shows `prompt` and reads a password without echoing it.
    ///
    /// # Errors
    ///
    /// When the terminal can't be read.
    fn read_password(&mut self, prompt: &str) -> io::Result<String>;

    /// Asks a yes/no `question`; anything but yes means no.
    ///
    /// # Errors
    ///
    /// When the terminal can't be read.
    fn confirm(&mut self, question: &str) -> io::Result<bool>;
}

/// Why a command failed.
#[derive(Debug, thiserror::Error)]
pub enum AdminError {
    /// The database refused or failed (unknown user, taken name, schema out
    /// of date, connection trouble, ...).
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The typed password was rejected.
    #[error(transparent)]
    Password(#[from] PasswordError),
    /// Reading the terminal or writing output failed.
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl From<sqlx::Error> for AdminError {
    fn from(error: sqlx::Error) -> Self {
        Self::Store(error.into())
    }
}

impl From<ValidationError> for AdminError {
    fn from(error: ValidationError) -> Self {
        Self::Store(error.into())
    }
}

/// Runs `command` against `store`, asking through `console` and reporting to
/// `out`.
///
/// Every command except [`Command::Migrate`] first checks that the schema is
/// up to date.
///
/// # Errors
///
/// See [`AdminError`]. A declined `remove-user` confirmation is not an error.
pub async fn run(
    store: &Store,
    command: &Command,
    console: &mut impl Console,
    out: &mut impl Write,
) -> Result<(), AdminError> {
    if !matches!(command, Command::Migrate | Command::GenKey) {
        store.check_migrations().await?;
    }
    match command {
        Command::Migrate => migrate(store, out).await,
        Command::AddUser { name } => add_user(store, name, console, out).await,
        Command::SetPassword { name } => set_password(store, name, console, out).await,
        Command::RemoveUser { name, yes } => remove_user(store, name, *yes, console, out).await,
        Command::ListUsers => list_users(store, out).await,
        Command::GenKey => gen_key(out),
        Command::Disable2fa { name } => disable_two_factor(store, name, out).await,
    }
}

/// Prints a new random `TXN_SECRET_KEY` (32 bytes, base64) on one line.
///
/// # Errors
///
/// [`AdminError::Store`] if no random bytes are available, or
/// [`AdminError::Io`].
pub fn gen_key(out: &mut impl Write) -> Result<(), AdminError> {
    let key = SecretKey::generate()?;
    writeln!(out, "{}", key.to_base64())?;
    Ok(())
}

async fn disable_two_factor(
    store: &Store,
    name: &str,
    out: &mut impl Write,
) -> Result<(), AdminError> {
    let name = existing_user(store, name).await?;
    if store.disable_two_factor_for(&name).await? {
        writeln!(
            out,
            "Two-factor sign-in turned off for {name}. Their recovery codes and remembered devices are gone."
        )?;
    } else {
        writeln!(
            out,
            "{name} didn't have two-factor sign-in on. Their remembered devices are forgotten."
        )?;
    }
    Ok(())
}

/// Creates the database named in `database_url` if it doesn't exist yet,
/// printing `Created database <name>`; prints nothing when it already exists.
/// Run before connecting for `migrate`, so a fresh server needs no `psql`
/// (the Docker image creates `transactions` itself).
///
/// # Errors
///
/// [`AdminError::Store`] if the server can't be reached or the role may not
/// create databases.
pub async fn ensure_database(database_url: &str, out: &mut impl Write) -> Result<(), AdminError> {
    use sqlx::Postgres;
    use sqlx::migrate::MigrateDatabase;

    if !Postgres::database_exists(database_url).await? {
        Postgres::create_database(database_url).await?;
        let name = database_url
            .rsplit('/')
            .next()
            .and_then(|tail| tail.split('?').next())
            .unwrap_or(database_url);
        writeln!(out, "Created database {name}")?;
    }
    Ok(())
}

async fn migrate(store: &Store, out: &mut impl Write) -> Result<(), AdminError> {
    let before = applied_migrations(store).await?;
    store.migrate().await?;
    let after = applied_migrations(store).await?;
    let mut applied = after.difference(&before).peekable();
    if applied.peek().is_none() {
        writeln!(out, "Database already up to date.")?;
    }
    for (version, description) in applied {
        writeln!(out, "Applied {version} {description}")?;
    }
    Ok(())
}

/// `(version, description)` of every successfully applied migration; empty
/// when nothing was ever migrated.
async fn applied_migrations(store: &Store) -> Result<BTreeSet<(i64, String)>, AdminError> {
    let exists: bool = sqlx::query_scalar("SELECT to_regclass('_sqlx_migrations') IS NOT NULL")
        .fetch_one(store.pool())
        .await?;
    if !exists {
        return Ok(BTreeSet::new());
    }
    let rows: Vec<(i64, String)> =
        sqlx::query_as("SELECT version, description FROM _sqlx_migrations WHERE success")
            .fetch_all(store.pool())
            .await?;
    Ok(rows.into_iter().collect())
}

async fn add_user(
    store: &Store,
    name: &str,
    console: &mut impl Console,
    out: &mut impl Write,
) -> Result<(), AdminError> {
    let name = require_name(name, "username")?;
    if let Some(existing) = find_user(store, name).await? {
        return Err(StoreError::Duplicate {
            kind: "user",
            name: existing,
        }
        .into());
    }
    let password = new_password(console, &format!("Password for {name}: "))?;
    let user = store.create_user(name, &password).await?;
    writeln!(out, "Added user {}.", user.username)?;
    Ok(())
}

async fn set_password(
    store: &Store,
    name: &str,
    console: &mut impl Console,
    out: &mut impl Write,
) -> Result<(), AdminError> {
    let name = existing_user(store, name).await?;
    let password = new_password(console, &format!("New password for {name}: "))?;
    store.set_password(&name, &password).await?;
    writeln!(
        out,
        "Password set for {name}. They have been signed out everywhere."
    )?;
    Ok(())
}

async fn remove_user(
    store: &Store,
    name: &str,
    yes: bool,
    console: &mut impl Console,
    out: &mut impl Write,
) -> Result<(), AdminError> {
    let name = existing_user(store, name).await?;
    let question = format!("Remove user {name} and all their data? This cannot be undone.");
    if !yes && !console.confirm(&question)? {
        writeln!(out, "Not removed.")?;
        return Ok(());
    }
    store.delete_user(&name).await?;
    writeln!(out, "Removed user {name}.")?;
    Ok(())
}

async fn list_users(store: &Store, out: &mut impl Write) -> Result<(), AdminError> {
    let users = store.users().await?;
    if users.is_empty() {
        writeln!(
            out,
            "No users yet. Add one with `txn-admin add-user <name>`."
        )?;
    }
    for user in users {
        writeln!(out, "{}", user.username)?;
    }
    Ok(())
}

/// Prompts for a new password and its confirmation, then validates them.
fn new_password(console: &mut impl Console, prompt: &str) -> Result<String, AdminError> {
    let password = console.read_password(prompt)?;
    let confirm = console.read_password("Confirm password: ")?;
    validate_new_password(&password, &confirm)?;
    Ok(password)
}

/// The stored spelling of user `name` (matched ignoring case), if any.
async fn find_user(store: &Store, name: &str) -> Result<Option<String>, AdminError> {
    let users = store.users().await?;
    Ok(users
        .into_iter()
        .find(|user| names_match(&user.username, name))
        .map(|user| user.username))
}

/// Like [`find_user`], but a missing user is [`StoreError::UserNotFound`].
async fn existing_user(store: &Store, name: &str) -> Result<String, AdminError> {
    find_user(store, name).await?.ok_or_else(|| {
        StoreError::UserNotFound {
            username: name.trim().to_owned(),
        }
        .into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("txn-admin").chain(args.iter().copied()))
    }

    #[test]
    fn cli_definition_is_consistent() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }

    #[test]
    fn database_url_flag_is_read() {
        let cli = parse(&["--database-url", "postgres://x/db", "list-users"]).unwrap();
        assert_eq!(cli.database_url.as_deref(), Some("postgres://x/db"));
    }

    #[test]
    fn gen_key_needs_no_database_url() {
        let cli = parse(&["gen-key"]).unwrap();
        assert_eq!(
            (cli.command.needs_database(), cli.database_url),
            (false, None)
        );
    }

    #[test]
    fn disable_2fa_takes_a_name() {
        let cli = parse(&["--database-url", "u", "disable-2fa", "alice"]).unwrap();
        assert_eq!(
            cli.command,
            Command::Disable2fa {
                name: "alice".into()
            }
        );
    }

    #[test]
    fn gen_key_prints_a_valid_key() {
        let mut out = Vec::new();
        gen_key(&mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(SecretKey::from_base64(&text).is_ok(), "{text}");
    }

    #[test]
    fn gen_key_prints_a_new_key_each_time() {
        let (mut first, mut second) = (Vec::new(), Vec::new());
        gen_key(&mut first).unwrap();
        gen_key(&mut second).unwrap();
        assert_ne!(first, second);
    }

    #[test]
    fn add_user_takes_a_name() {
        let cli = parse(&["--database-url", "u", "add-user", "alice"]).unwrap();
        assert_eq!(
            cli.command,
            Command::AddUser {
                name: "alice".into()
            }
        );
    }

    #[test]
    fn remove_user_asks_by_default() {
        let cli = parse(&["--database-url", "u", "remove-user", "alice"]).unwrap();
        assert_eq!(
            cli.command,
            Command::RemoveUser {
                name: "alice".into(),
                yes: false
            }
        );
    }

    #[test]
    fn remove_user_accepts_yes() {
        let cli = parse(&["--database-url", "u", "remove-user", "alice", "--yes"]).unwrap();
        assert_eq!(
            cli.command,
            Command::RemoveUser {
                name: "alice".into(),
                yes: true
            }
        );
    }

    #[test]
    fn unknown_command_is_rejected() {
        assert!(parse(&["--database-url", "u", "drop-everything"]).is_err());
    }
}
