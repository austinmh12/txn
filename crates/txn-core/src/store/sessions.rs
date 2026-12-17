//! The signed-in devices list: a user's live sessions.

use super::{Result, SESSION_IDLE_DAYS, UserStore, secrets};
use crate::api::SignedInDevice;
use crate::two_factor::device_label;

impl UserStore {
    /// The user's live sessions (used within [`SESSION_IDLE_DAYS`] days):
    /// the one of `current` first (marked `current`), then the most
    /// recently used. Sessions without a label show as
    /// [`device_label(None)`](device_label) ("Unknown device").
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`](super::StoreError::Database) on query failure.
    pub async fn signed_in_devices(&self, current: &str) -> Result<Vec<SignedInDevice>> {
        let devices = sqlx::query_as(
            "SELECT COALESCE(label, $4) AS label, created_at, last_used_at,
                    token_hash = $2 AS current
             FROM sessions
             WHERE user_id = $1 AND last_used_at > now() - make_interval(days => $3)
             ORDER BY token_hash = $2 DESC, last_used_at DESC, created_at DESC",
        )
        .bind(self.user_id())
        .bind(secrets::token_hash(current))
        .bind(SESSION_IDLE_DAYS)
        .bind(device_label(None))
        .fetch_all(self.pool())
        .await?;
        Ok(devices)
    }
}
