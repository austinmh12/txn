//! Bridge between gpui's executor and the tokio runtime `sqlx` needs.
//!
//! Database work is spawned on tokio; the returned [`JoinHandle`] is an
//! ordinary future, so a gpui task can await it and then update entities.

use std::future::Future;

use tokio::runtime::Handle;
use tokio::task::JoinHandle;
use txn_core::{Snapshot, Store, StoreError};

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

/// Database access for the UI: a [`Store`] plus the runtime it runs on.
#[derive(Debug, Clone)]
pub struct Backend {
    runtime: Handle,
    store: Store,
}

impl Backend {
    /// Wraps a connected store. `runtime` must outlive the app.
    pub fn new(runtime: Handle, store: Store) -> Self {
        Self { runtime, store }
    }

    /// Loads a fresh [`Snapshot`] in the background.
    pub fn load(&self) -> JoinHandle<Result<Snapshot, StoreError>> {
        let store = self.store.clone();
        spawn_on(&self.runtime, async move { store.snapshot().await })
    }

    /// Closes every connection in the background (Sign out). Later loads
    /// and commands on this backend fail.
    pub fn close(&self) -> JoinHandle<()> {
        let store = self.store.clone();
        spawn_on(&self.runtime, async move { store.close().await })
    }

    /// Runs `command` in the background.
    pub fn run(&self, command: Command) -> JoinHandle<Result<Outcome, StoreError>> {
        let store = self.store.clone();
        spawn_on(&self.runtime, async move { command.execute(&store).await })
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
