//! Bridge between gpui's executor and the tokio runtime the HTTP client
//! (`reqwest`) needs.
//!
//! Server calls are spawned on tokio; the returned [`JoinHandle`] is an
//! ordinary future, so a gpui task can await it and then update entities.

use std::future::Future;

use tokio::runtime::Handle;
use tokio::task::JoinHandle;
use txn_client::{Client, ClientError};
use txn_core::api::{
    DataReset, PasswordChange, RestoreSummary, SettingsResponse, SignedInDevice, TwoFactorSetup,
    TwoFactorStatus, Versions,
};
use txn_core::auto_backup::{AutoBackup, AutoBackupId};
use txn_core::model::DeviceId;
use txn_core::undo::{UndoId, UndoPoint, UndoSummary};
use txn_core::{Backup, Snapshot, UserSettings};

use crate::command::{Command, Outcome};

/// Spawns `future` on the tokio runtime behind `runtime`.
///
/// The handle can be awaited from any executor, including gpui's.
pub fn spawn_on<F>(runtime: &Handle, future: F) -> JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    runtime.spawn(future)
}

/// Server access for the UI: a signed-in [`Client`] plus the runtime it runs on.
#[derive(Debug, Clone)]
pub struct Backend {
    runtime: Handle,
    client: Client,
}

impl Backend {
    /// Wraps a signed-in client. `runtime` must outlive the app.
    pub fn new(runtime: Handle, client: Client) -> Self {
        Self { runtime, client }
    }

    /// The signed-in user's name (for the recovery-codes file).
    pub fn username(&self) -> &str {
        self.client.username()
    }

    /// Loads the two-factor status and remembered devices in the background.
    pub fn two_factor(&self) -> JoinHandle<Result<TwoFactorStatus, ClientError>> {
        let client = self.client.clone();
        spawn_on(&self.runtime, async move { client.two_factor().await })
    }

    /// Starts two-factor set-up (a new pending key) after checking `password`.
    pub fn start_two_factor_setup(
        &self,
        password: String,
    ) -> JoinHandle<Result<TwoFactorSetup, ClientError>> {
        let client = self.client.clone();
        spawn_on(&self.runtime, async move {
            client.start_two_factor_setup(&password).await
        })
    }

    /// Confirms the pending set-up with `code`; gives the recovery codes.
    pub fn enable_two_factor(&self, code: String) -> JoinHandle<Result<Vec<String>, ClientError>> {
        let client = self.client.clone();
        spawn_on(&self.runtime, async move {
            client.enable_two_factor(&code).await
        })
    }

    /// Turns two-factor sign-in off after checking `password`.
    pub fn disable_two_factor(&self, password: String) -> JoinHandle<Result<(), ClientError>> {
        let client = self.client.clone();
        spawn_on(&self.runtime, async move {
            client.disable_two_factor(&password).await
        })
    }

    /// Replaces the recovery codes after checking `password`.
    pub fn new_recovery_codes(
        &self,
        password: String,
    ) -> JoinHandle<Result<Vec<String>, ClientError>> {
        let client = self.client.clone();
        spawn_on(&self.runtime, async move {
            client.new_recovery_codes(&password).await
        })
    }

    /// Forgets one remembered device.
    pub fn forget_device(&self, id: DeviceId) -> JoinHandle<Result<(), ClientError>> {
        let client = self.client.clone();
        spawn_on(&self.runtime, async move { client.forget_device(id).await })
    }

    /// Forgets every remembered device.
    pub fn forget_all_devices(&self) -> JoinHandle<Result<(), ClientError>> {
        let client = self.client.clone();
        spawn_on(
            &self.runtime,
            async move { client.forget_all_devices().await },
        )
    }

    /// Loads the signed-in devices (this one first) in the background.
    pub fn signed_in_devices(&self) -> JoinHandle<Result<Vec<SignedInDevice>, ClientError>> {
        let client = self.client.clone();
        spawn_on(
            &self.runtime,
            async move { client.signed_in_devices().await },
        )
    }

    /// Signs out every other device; gives how many were signed out.
    pub fn sign_out_other_devices(&self) -> JoinHandle<Result<u64, ClientError>> {
        let client = self.client.clone();
        spawn_on(&self.runtime, async move {
            client.sign_out_other_devices().await
        })
    }

    /// Loads a fresh [`Snapshot`] in the background.
    pub fn load(&self) -> JoinHandle<Result<Snapshot, ClientError>> {
        let client = self.client.clone();
        spawn_on(&self.runtime, async move { client.snapshot().await })
    }

    /// Asks the server for the user's change counters in the background
    /// (the 30-second poll).
    pub fn versions(&self) -> JoinHandle<Result<Versions, ClientError>> {
        let client = self.client.clone();
        spawn_on(&self.runtime, async move { client.versions().await })
    }

    /// Loads the user's settings and their version in the background.
    pub fn load_settings(&self) -> JoinHandle<Result<SettingsResponse, ClientError>> {
        let client = self.client.clone();
        spawn_on(&self.runtime, async move { client.settings().await })
    }

    /// Ends the session in the background (Sign out). Later loads and
    /// commands on this backend fail with [`ClientError::Unauthorized`].
    pub fn sign_out(&self) -> JoinHandle<Result<(), ClientError>> {
        let client = self.client.clone();
        spawn_on(&self.runtime, async move { client.sign_out().await })
    }

    /// Runs `command` in the background.
    pub fn run(&self, command: Command) -> JoinHandle<Result<Outcome, ClientError>> {
        let client = self.client.clone();
        spawn_on(&self.runtime, async move { command.execute(&client).await })
    }

    /// Saves the user's settings on the server in the background.
    pub fn save_settings(&self, settings: UserSettings) -> JoinHandle<Result<(), ClientError>> {
        let client = self.client.clone();
        spawn_on(&self.runtime, async move {
            client.save_settings(&settings).await
        })
    }

    /// Fetches a backup of all the user's data in the background.
    pub fn backup(&self) -> JoinHandle<Result<Backup, ClientError>> {
        let client = self.client.clone();
        spawn_on(&self.runtime, async move { client.backup().await })
    }

    /// Replaces all the user's data with `backup` in the background. A wrong
    /// `password` gives [`ClientError::BadLogin`]; the session stays valid.
    pub fn restore(
        &self,
        password: String,
        backup: Backup,
    ) -> JoinHandle<Result<RestoreSummary, ClientError>> {
        let client = self.client.clone();
        spawn_on(&self.runtime, async move {
            client.restore(&password, &backup).await
        })
    }

    /// Deletes all the user's data in the background (like [`Self::restore`]
    /// for the password).
    pub fn reset_all(&self, password: String) -> JoinHandle<Result<DataReset, ClientError>> {
        let client = self.client.clone();
        spawn_on(
            &self.runtime,
            async move { client.reset_all(&password).await },
        )
    }

    /// Fetches the automatic backups (newest first) in the background.
    pub fn automatic_backups(&self) -> JoinHandle<Result<Vec<AutoBackup>, ClientError>> {
        let client = self.client.clone();
        spawn_on(
            &self.runtime,
            async move { client.automatic_backups().await },
        )
    }

    /// Fetches automatic backup `id` in the background.
    pub fn automatic_backup(&self, id: AutoBackupId) -> JoinHandle<Result<Backup, ClientError>> {
        let client = self.client.clone();
        spawn_on(
            &self.runtime,
            async move { client.automatic_backup(id).await },
        )
    }

    /// Fetches the restore points (newest first) in the background.
    pub fn undo_points(&self) -> JoinHandle<Result<Vec<UndoPoint>, ClientError>> {
        let client = self.client.clone();
        spawn_on(&self.runtime, async move { client.undo_points().await })
    }

    /// Undoes restore point `id` (and every change since) in the background.
    pub fn undo(&self, id: UndoId) -> JoinHandle<Result<UndoSummary, ClientError>> {
        let client = self.client.clone();
        spawn_on(&self.runtime, async move { client.undo(id).await })
    }

    /// Changes the user's password in the background. A wrong current
    /// password gives [`ClientError::BadLogin`]; the session stays valid.
    pub fn change_password(&self, change: PasswordChange) -> JoinHandle<Result<(), ClientError>> {
        let client = self.client.clone();
        spawn_on(&self.runtime, async move {
            client.change_password(&change.current, &change.new).await
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui_kit::TestAppContext;

    use super::*;

    mod spawn_on {
        use super::*;

        #[gpui_kit::test]
        async fn delivers_tokio_result_to_gpui_task(cx: &mut TestAppContext) {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_time()
                .build()
                .unwrap();
            let handle = spawn_on(runtime.handle(), async {
                tokio::time::sleep(Duration::from_millis(5)).await;
                42
            });
            cx.executor().allow_parking();

            let value = cx.executor().spawn(handle).await.unwrap();

            assert_eq!(value, 42);
        }
    }
}
