//! The background task that takes every user's daily automatic backup
//! ([`txn_core::auto_backup`]). The server is the only thing that talks to
//! the database at runtime, so it takes them: it checks once at startup and
//! then every [`CHECK_EVERY`], and each check backs up the users with none
//! from the current UTC day.

use std::time::Duration;

use chrono::{DateTime, Utc};
use txn_core::{AutoBackupRun, Store, StoreError};

/// How often the task looks for users due a backup. Each user gets at most
/// one a day, so this only bounds how late after midnight UTC it is taken.
pub const CHECK_EVERY: Duration = Duration::from_hours(1);

/// One check at `now`: backs up every due user and logs what happened.
///
/// # Errors
///
/// The store's error if the due users can't be listed (single users'
/// failures are logged and counted in the result instead).
pub async fn run_once(store: &Store, now: DateTime<Utc>) -> Result<AutoBackupRun, StoreError> {
    let run = store.take_automatic_backups(now).await?;
    for (user, error) in &run.failed {
        tracing::error!(user = user.0, %error, "automatic backup failed");
    }
    if run.taken > 0 {
        tracing::info!(taken = run.taken, "took automatic backups");
    }
    Ok(run)
}

/// Runs [`run_once`] now and then every `every`, forever (spawn it). A
/// failed check is logged and tried again at the next one.
pub async fn run(store: Store, every: Duration) {
    let mut ticks = tokio::time::interval(every);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        ticks.tick().await;
        if let Err(error) = run_once(&store, Utc::now()).await {
            tracing::error!(%error, "could not check for automatic backups");
        }
    }
}

/// Starts [`run`] with [`CHECK_EVERY`] on the current tokio runtime.
#[must_use = "dropping the handle detaches the task; keep it to stop or await it"]
pub fn spawn(store: Store) -> tokio::task::JoinHandle<()> {
    tokio::spawn(run(store, CHECK_EVERY))
}
