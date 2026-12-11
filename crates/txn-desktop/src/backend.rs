//! Bridge between gpui's executor and the tokio runtime the HTTP client
//! (`reqwest`) needs.
//!
//! Server calls are spawned on tokio; the returned [`JoinHandle`] is an
//! ordinary future, so a gpui task can await it and then update entities.

use std::future::Future;

use tokio::runtime::Handle;
use tokio::task::JoinHandle;
use txn_client::{Client, ClientError};
use txn_core::api::PasswordChange;
use txn_core::{Snapshot, UserSettings};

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

    /// Loads a fresh [`Snapshot`] in the background.
    pub fn load(&self) -> JoinHandle<Result<Snapshot, ClientError>> {
        let client = self.client.clone();
        spawn_on(&self.runtime, async move { client.snapshot().await })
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
