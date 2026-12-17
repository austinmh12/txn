//! Two-factor sign-in in the database: authenticator keys (TOTP, RFC 6238)
//! encrypted with AES-256-GCM under the server's [`SecretKey`], recovery
//! codes, remembered devices and sign-in challenges.
//!
//! Recovery codes, device tokens and challenge tokens are stored only as
//! SHA-256 hashes, so they need no key. Code checks take the time as an
//! argument, so tests are exact; expiry of challenges and devices uses the
//! database clock, like sessions.

use std::fmt;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use subtle::ConstantTimeEq;

use super::secrets::{self, random_bytes};
use super::{Store, StoreError, UserStore, user_not_found};
use crate::api::{RecoveryCodes, TwoFactorChallenge, TwoFactorSetup, TwoFactorStatus};
use crate::model::{DeviceId, User, UserId};
use crate::two_factor::{
    CHALLENGE_MINUTES, CHALLENGE_TRIES, Code, DeviceToken, RECOVERY_CODE_COUNT,
    REMEMBER_DEVICE_DAYS, SECRET_BYTES, TOTP_DIGITS, TOTP_SKEW_STEPS, TOTP_STEP_SECS,
    TwoFactorError, format_recovery_code, otpauth_uri, parse_code, recovery_code_from_bytes,
};

type Result<T> = std::result::Result<T, StoreError>;

/// Bytes of the AES-GCM nonce stored in front of each encrypted key.
const NONCE_BYTES: usize = 12;

/// The server's key for encrypting authenticator keys at rest
/// (`TXN_SECRET_KEY`: 32 bytes in base64). `Debug` hides it.
#[derive(Clone)]
pub struct SecretKey([u8; 32]);

/// Why `TXN_SECRET_KEY` couldn't be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("TXN_SECRET_KEY must be 32 bytes in base64 (make one with `txn-admin gen-key`)")]
pub struct SecretKeyError;

impl SecretKey {
    /// Reads a key from base64 (standard alphabet, padding optional; outer
    /// spaces ignored).
    ///
    /// # Errors
    ///
    /// [`SecretKeyError`] unless it decodes to exactly 32 bytes.
    pub fn from_base64(text: &str) -> std::result::Result<Self, SecretKeyError> {
        let text = text.trim();
        let bytes = data_encoding::BASE64
            .decode(text.as_bytes())
            .or_else(|_| data_encoding::BASE64_NOPAD.decode(text.as_bytes()))
            .map_err(|_| SecretKeyError)?;
        <[u8; 32]>::try_from(bytes.as_slice())
            .map(Self)
            .map_err(|_| SecretKeyError)
    }

    /// A new random key (`txn-admin gen-key`).
    ///
    /// # Errors
    ///
    /// [`StoreError::Crypto`] if no random bytes are available.
    pub fn generate() -> Result<Self> {
        random_bytes::<32>().map(Self)
    }

    /// The key in base64, for `TXN_SECRET_KEY`.
    #[must_use]
    pub fn to_base64(&self) -> String {
        data_encoding::BASE64.encode(&self.0)
    }

    /// Encrypts `plain` for `user`: nonce || ciphertext. The user id is
    /// authenticated too, so one user's key can't be copied to another.
    fn encrypt(&self, user: UserId, plain: &[u8]) -> Result<Vec<u8>> {
        let nonce = random_bytes::<NONCE_BYTES>()?;
        let aad = associated_data(user);
        let sealed = Aes256Gcm::new((&self.0).into())
            .encrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: plain,
                    aad: &aad,
                },
            )
            .map_err(|_| StoreError::Crypto("could not encrypt the key".into()))?;
        Ok([nonce.as_slice(), &sealed].concat())
    }

    /// Opens what [`SecretKey::encrypt`] sealed for `user`.
    fn decrypt(&self, user: UserId, stored: &[u8]) -> Result<Vec<u8>> {
        let failed = || {
            StoreError::Crypto(
                "could not decrypt a two-factor key: TXN_SECRET_KEY differs from the one it was saved with"
                    .into(),
            )
        };
        if stored.len() < NONCE_BYTES {
            return Err(failed());
        }
        let (nonce, sealed) = stored.split_at(NONCE_BYTES);
        let aad = associated_data(user);
        Aes256Gcm::new((&self.0).into())
            .decrypt(
                Nonce::from_slice(nonce),
                Payload {
                    msg: sealed,
                    aad: &aad,
                },
            )
            .map_err(|_| failed())
    }
}

impl fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretKey(***)")
    }
}

fn associated_data(user: UserId) -> Vec<u8> {
    format!("txn-totp:{user}").into_bytes()
}

fn require_key(key: Option<&SecretKey>) -> Result<&SecretKey> {
    key.ok_or(TwoFactorError::MissingSecretKey.into())
}

// ---- TOTP (RFC 4226 / 6238) ------------------------------------------------

/// The HOTP value of `secret` at `counter`, `digits` long. `None` only if
/// HMAC refuses the key (it takes any length).
fn hotp(secret: &[u8], counter: u64, digits: u32) -> Option<u32> {
    let mut mac = <Hmac<Sha1> as Mac>::new_from_slice(secret).ok()?;
    mac.update(&counter.to_be_bytes());
    let hash = mac.finalize().into_bytes();
    let offset = usize::from(hash[hash.len() - 1] & 0x0f);
    let value = u32::from_be_bytes([
        hash[offset] & 0x7f,
        hash[offset + 1],
        hash[offset + 2],
        hash[offset + 3],
    ]);
    Some(value % 10_u32.pow(digits))
}

/// The time step of `now`.
fn time_step(now: DateTime<Utc>) -> u64 {
    u64::try_from(now.timestamp()).unwrap_or(0) / TOTP_STEP_SECS
}

/// The step `code` is right for, within [`TOTP_SKEW_STEPS`] of `now` and
/// after `last_step` (a step is never accepted twice). Every candidate is
/// compared in constant time.
fn verify_totp(
    secret: &[u8],
    code: &str,
    now: DateTime<Utc>,
    last_step: Option<u64>,
) -> Option<u64> {
    let current = time_step(now);
    let mut found = None;
    for step in current.saturating_sub(TOTP_SKEW_STEPS)..=current + TOTP_SKEW_STEPS {
        let Some(value) = hotp(secret, step, TOTP_DIGITS) else {
            continue;
        };
        let candidate = format!("{value:0width$}", width = TOTP_DIGITS as usize);
        let matches = bool::from(candidate.as_bytes().ct_eq(code.as_bytes()));
        let fresh = last_step.is_none_or(|last| step > last);
        if matches && fresh && found.is_none() {
            found = Some(step);
        }
    }
    found
}

/// The stored form of a recovery code: SHA-256 of the user id and the
/// normalised code, so equal codes of two users differ.
fn recovery_hash(user: UserId, code: &str) -> Vec<u8> {
    Sha256::digest(format!("{user}:{code}").as_bytes()).to_vec()
}

/// What [`Store::verify_challenge`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    /// The user now signed in.
    pub user: User,
    /// Recovery codes left, when a recovery code was used.
    pub recovery_codes_left: Option<u32>,
}

impl Store {
    /// Whether `user` has two-factor sign-in on.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn two_factor_enabled(&self, user: UserId) -> Result<bool> {
        let enabled: Option<bool> =
            sqlx::query_scalar("SELECT totp_secret IS NOT NULL FROM users WHERE id = $1")
                .bind(user)
                .fetch_optional(self.pool())
                .await?;
        Ok(enabled.unwrap_or(false))
    }

    /// The remembered device of `token`, if it is `user`'s and unexpired;
    /// marks it used. Another user's token is ignored.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn device_sign_in(&self, user: UserId, token: &str) -> Result<Option<DeviceId>> {
        let device = sqlx::query_scalar(
            "UPDATE remembered_devices SET last_used_at = now()
             WHERE token_hash = $1 AND user_id = $2 AND expires_at > now()
             RETURNING id",
        )
        .bind(secrets::token_hash(token))
        .bind(user)
        .fetch_optional(self.pool())
        .await?;
        Ok(device)
    }

    /// Starts a sign-in challenge for `user` (after the right password),
    /// valid [`CHALLENGE_MINUTES`] minutes and [`CHALLENGE_TRIES`] codes.
    ///
    /// # Errors
    ///
    /// [`TwoFactorError::MissingSecretKey`] without `key` (no code could be
    /// checked), [`StoreError::Crypto`] or [`StoreError::Database`].
    pub async fn create_challenge(
        &self,
        user: UserId,
        key: Option<&SecretKey>,
    ) -> Result<TwoFactorChallenge> {
        require_key(key)?;
        let challenge = secrets::new_token()?;
        sqlx::query(
            "INSERT INTO two_factor_challenges (token_hash, user_id, expires_at)
             VALUES ($1, $2, now() + make_interval(mins => $3))",
        )
        .bind(secrets::token_hash(&challenge))
        .bind(user)
        .bind(CHALLENGE_MINUTES)
        .execute(self.pool())
        .await?;
        Ok(TwoFactorChallenge { challenge })
    }

    /// The user of a live challenge (unexpired, tries left), so the server
    /// can check the sign-in limits before trying a code.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn challenge_user(&self, challenge: &str) -> Result<Option<User>> {
        let user = sqlx::query_as(
            "SELECT u.id, u.username FROM two_factor_challenges c JOIN users u ON u.id = c.user_id
             WHERE c.token_hash = $1 AND c.expires_at > now() AND c.attempts < $2",
        )
        .bind(secrets::token_hash(challenge))
        .bind(CHALLENGE_TRIES)
        .fetch_optional(self.pool())
        .await?;
        Ok(user)
    }

    /// Answers a challenge with `code` (6 digits or a recovery code). On
    /// success the challenge is deleted and the code used up; a wrong code
    /// uses up one try.
    ///
    /// # Errors
    ///
    /// [`TwoFactorError::SignInAgain`] for an unknown, expired or used-up
    /// challenge, [`TwoFactorError::WrongCode`] for a wrong or reused code,
    /// [`TwoFactorError::MissingSecretKey`] without `key` (no try is used),
    /// [`StoreError::Crypto`] if the key can't be decrypted.
    pub async fn verify_challenge(
        &self,
        challenge: &str,
        code: &str,
        key: Option<&SecretKey>,
        now: DateTime<Utc>,
    ) -> Result<Verified> {
        let hash = secrets::token_hash(challenge);
        let mut tx = self.pool().begin().await?;
        let found: Option<UserId> = sqlx::query_scalar(
            "SELECT user_id FROM two_factor_challenges
             WHERE token_hash = $1 AND expires_at > now() AND attempts < $2
             FOR UPDATE",
        )
        .bind(&hash)
        .bind(CHALLENGE_TRIES)
        .fetch_optional(&mut *tx)
        .await?;
        let user_id = found.ok_or(TwoFactorError::SignInAgain)?;
        let key = require_key(key)?;
        let (username, secret, last_step): (String, Option<Vec<u8>>, Option<i64>) = sqlx::query_as(
            "SELECT username, totp_secret, totp_last_step FROM users WHERE id = $1 FOR UPDATE",
        )
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await?;
        let Some(secret) = secret else {
            // Two-factor sign-in was turned off since the password step.
            delete_challenge(&mut tx, &hash).await?;
            tx.commit().await?;
            return Err(TwoFactorError::SignInAgain.into());
        };
        let accepted = match parse_code(code) {
            Ok(Code::Totp(code)) => {
                let secret = key.decrypt(user_id, &secret)?;
                let last = last_step.and_then(|step| u64::try_from(step).ok());
                match verify_totp(&secret, &code, now, last) {
                    Some(step) => {
                        sqlx::query("UPDATE users SET totp_last_step = $2 WHERE id = $1")
                            .bind(user_id)
                            .bind(i64::try_from(step).unwrap_or(i64::MAX))
                            .execute(&mut *tx)
                            .await?;
                        Some(None)
                    }
                    None => None,
                }
            }
            Ok(Code::Recovery(code)) => {
                let used = sqlx::query(
                    "UPDATE recovery_codes SET used_at = now()
                     WHERE user_id = $1 AND code_hash = $2 AND used_at IS NULL",
                )
                .bind(user_id)
                .bind(recovery_hash(user_id, &code))
                .execute(&mut *tx)
                .await?
                .rows_affected();
                if used == 1 {
                    Some(Some(codes_left(&mut tx, user_id).await?))
                } else {
                    None
                }
            }
            Err(_) => None,
        };
        let Some(recovery_codes_left) = accepted else {
            sqlx::query(
                "UPDATE two_factor_challenges SET attempts = attempts + 1 WHERE token_hash = $1",
            )
            .bind(&hash)
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            return Err(TwoFactorError::WrongCode.into());
        };
        delete_challenge(&mut tx, &hash).await?;
        tx.commit().await?;
        Ok(Verified {
            user: User {
                id: user_id,
                username,
            },
            recovery_codes_left,
        })
    }

    /// Remembers a device of `user` for [`REMEMBER_DEVICE_DAYS`] days from
    /// now, labelled `label` (see
    /// [`device_label`](crate::two_factor::device_label)).
    ///
    /// # Errors
    ///
    /// [`StoreError::Crypto`] or [`StoreError::Database`].
    pub async fn remember_device(
        &self,
        user: UserId,
        label: &str,
    ) -> Result<(DeviceId, DeviceToken)> {
        let token = secrets::new_token()?;
        let id = sqlx::query_scalar(
            "INSERT INTO remembered_devices (user_id, token_hash, label, expires_at)
             VALUES ($1, $2, $3, now() + make_interval(days => $4))
             RETURNING id",
        )
        .bind(user)
        .bind(secrets::token_hash(&token))
        .bind(label)
        .bind(REMEMBER_DEVICE_DAYS)
        .fetch_one(self.pool())
        .await?;
        Ok((id, DeviceToken::new(token)))
    }

    /// The remembered device the session of `token` signed in with (or
    /// remembered), if any.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn session_device(&self, token: &str) -> Result<Option<DeviceId>> {
        let device: Option<Option<DeviceId>> =
            sqlx::query_scalar("SELECT device_id FROM sessions WHERE token_hash = $1")
                .bind(secrets::token_hash(token))
                .fetch_optional(self.pool())
                .await?;
        Ok(device.flatten())
    }

    /// Turns two-factor sign-in off for `username` (admin) and forgets their
    /// remembered devices. Returns whether it was on.
    ///
    /// # Errors
    ///
    /// [`StoreError::UserNotFound`].
    pub async fn disable_two_factor_for(&self, username: &str) -> Result<bool> {
        let id: Option<UserId> =
            sqlx::query_scalar("SELECT id FROM users WHERE lower(username) = lower($1)")
                .bind(username.trim())
                .fetch_optional(self.pool())
                .await?;
        let id = id.ok_or_else(|| user_not_found(username))?;
        let was_on = self.two_factor_enabled(id).await?;
        self.for_user(id).disable_two_factor().await?;
        Ok(was_on)
    }

    /// Deletes expired or used-up challenges and expired remembered devices
    /// (with [`Store::delete_expired_sessions`]).
    pub(super) async fn delete_expired_two_factor(&self) -> Result<()> {
        sqlx::query(
            "DELETE FROM two_factor_challenges WHERE expires_at <= now() OR attempts >= $1",
        )
        .bind(CHALLENGE_TRIES)
        .execute(self.pool())
        .await?;
        sqlx::query("DELETE FROM remembered_devices WHERE expires_at <= now()")
            .execute(self.pool())
            .await?;
        Ok(())
    }
}

impl UserStore {
    /// Whether two-factor sign-in is on, recovery codes left and unexpired
    /// remembered devices (newest first; `current` marks `current`).
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn two_factor_status(&self, current: Option<DeviceId>) -> Result<TwoFactorStatus> {
        let user = self.user_id();
        let (enabled, left): (bool, i64) = sqlx::query_as(
            "SELECT u.totp_secret IS NOT NULL,
                    (SELECT count(*) FROM recovery_codes r WHERE r.user_id = u.id AND r.used_at IS NULL)
             FROM users u WHERE u.id = $1",
        )
        .bind(user)
        .fetch_optional(self.pool())
        .await?
        .unwrap_or((false, 0));
        let devices = sqlx::query_as(
            "SELECT id, label, created_at, last_used_at, expires_at,
                    COALESCE(id = $2, false) AS current
             FROM remembered_devices
             WHERE user_id = $1 AND expires_at > now()
             ORDER BY created_at DESC, id DESC",
        )
        .bind(user)
        .bind(current)
        .fetch_all(self.pool())
        .await?;
        Ok(TwoFactorStatus {
            enabled,
            recovery_codes_left: u32::try_from(left).unwrap_or(0),
            devices,
        })
    }

    /// Makes a new key and keeps it as **pending** (replacing an earlier
    /// pending one); two-factor sign-in doesn't change until
    /// [`UserStore::enable_two_factor`]. The password check is the server's
    /// job.
    ///
    /// # Errors
    ///
    /// [`TwoFactorError::MissingSecretKey`] without `key`, or
    /// [`StoreError::Crypto`] / [`StoreError::Database`].
    pub async fn start_two_factor_setup(&self, key: Option<&SecretKey>) -> Result<TwoFactorSetup> {
        let key = require_key(key)?;
        let user = self.user_id();
        let secret = random_bytes::<SECRET_BYTES>()?;
        let sealed = key.encrypt(user, &secret)?;
        let username: String = sqlx::query_scalar(
            "UPDATE users SET totp_pending = $2 WHERE id = $1 RETURNING username",
        )
        .bind(user)
        .bind(sealed)
        .fetch_optional(self.pool())
        .await?
        .ok_or(StoreError::NotFound {
            kind: "user",
            id: user.0,
        })?;
        let secret = data_encoding::BASE32_NOPAD.encode(&secret);
        let uri = otpauth_uri(&username, &secret);
        Ok(TwoFactorSetup { secret, uri })
    }

    /// Turns two-factor sign-in on with the pending key, once `code` (from
    /// the authenticator app, at `now`) matches it. Replaces any earlier key
    /// and recovery codes; returns the new codes (shown once).
    ///
    /// # Errors
    ///
    /// [`TwoFactorError::NoPendingSetup`] without a pending key,
    /// [`TwoFactorError::WrongSetupCode`] when the code doesn't match,
    /// [`TwoFactorError::MissingSecretKey`] without `key`.
    pub async fn enable_two_factor(
        &self,
        key: Option<&SecretKey>,
        code: &str,
        now: DateTime<Utc>,
    ) -> Result<RecoveryCodes> {
        let user = self.user_id();
        let mut tx = self.pool().begin().await?;
        let pending: Option<Option<Vec<u8>>> =
            sqlx::query_scalar("SELECT totp_pending FROM users WHERE id = $1 FOR UPDATE")
                .bind(user)
                .fetch_optional(&mut *tx)
                .await?;
        let pending = pending.flatten().ok_or(TwoFactorError::NoPendingSetup)?;
        let key = require_key(key)?;
        let Ok(Code::Totp(code)) = parse_code(code) else {
            return Err(TwoFactorError::WrongSetupCode.into());
        };
        let secret = key.decrypt(user, &pending)?;
        let step = verify_totp(&secret, &code, now, None).ok_or(TwoFactorError::WrongSetupCode)?;
        sqlx::query(
            "UPDATE users SET totp_secret = totp_pending, totp_pending = NULL, totp_last_step = $2
             WHERE id = $1",
        )
        .bind(user)
        .bind(i64::try_from(step).unwrap_or(i64::MAX))
        .execute(&mut *tx)
        .await?;
        let codes = replace_recovery_codes(&mut tx, user).await?;
        tx.commit().await?;
        Ok(codes)
    }

    /// Turns two-factor sign-in off: deletes the key (and a pending one),
    /// the recovery codes, every remembered device and pending challenge.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn disable_two_factor(&self) -> Result<()> {
        let user = self.user_id();
        let mut tx = self.pool().begin().await?;
        sqlx::query(
            "UPDATE users SET totp_secret = NULL, totp_pending = NULL, totp_last_step = NULL
             WHERE id = $1",
        )
        .bind(user)
        .execute(&mut *tx)
        .await?;
        for table in [
            "recovery_codes",
            "remembered_devices",
            "two_factor_challenges",
        ] {
            // `table` is one of the fixed names above.
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "DELETE FROM {table} WHERE user_id = $1"
            )))
            .bind(user)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Replaces the recovery codes with [`RECOVERY_CODE_COUNT`] new ones (the
    /// old ones stop working). The password check is the server's job.
    ///
    /// # Errors
    ///
    /// [`TwoFactorError::NotEnabled`] while two-factor sign-in is off.
    pub async fn new_recovery_codes(&self) -> Result<RecoveryCodes> {
        let user = self.user_id();
        let mut tx = self.pool().begin().await?;
        let enabled: Option<bool> = sqlx::query_scalar(
            "SELECT totp_secret IS NOT NULL FROM users WHERE id = $1 FOR UPDATE",
        )
        .bind(user)
        .fetch_optional(&mut *tx)
        .await?;
        if enabled != Some(true) {
            return Err(TwoFactorError::NotEnabled.into());
        }
        let codes = replace_recovery_codes(&mut tx, user).await?;
        tx.commit().await?;
        Ok(codes)
    }

    /// Forgets remembered device `id`.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`] for a missing or another user's device.
    pub async fn forget_device(&self, id: DeviceId) -> Result<()> {
        let deleted = sqlx::query("DELETE FROM remembered_devices WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(self.user_id())
            .execute(self.pool())
            .await?
            .rows_affected();
        if deleted == 0 {
            return Err(StoreError::NotFound {
                kind: "device",
                id: id.0,
            });
        }
        Ok(())
    }

    /// Forgets every remembered device; returns how many.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn forget_all_devices(&self) -> Result<u64> {
        let deleted = sqlx::query("DELETE FROM remembered_devices WHERE user_id = $1")
            .bind(self.user_id())
            .execute(self.pool())
            .await?
            .rows_affected();
        Ok(deleted)
    }
}

async fn delete_challenge(conn: &mut PgConnection, hash: &[u8]) -> Result<()> {
    sqlx::query("DELETE FROM two_factor_challenges WHERE token_hash = $1")
        .bind(hash)
        .execute(conn)
        .await?;
    Ok(())
}

async fn codes_left(conn: &mut PgConnection, user: UserId) -> Result<u32> {
    let left: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM recovery_codes WHERE user_id = $1 AND used_at IS NULL",
    )
    .bind(user)
    .fetch_one(conn)
    .await?;
    Ok(u32::try_from(left).unwrap_or(0))
}

/// Deletes `user`'s recovery codes and saves [`RECOVERY_CODE_COUNT`] new
/// ones (hashed); returns them formatted.
async fn replace_recovery_codes(conn: &mut PgConnection, user: UserId) -> Result<RecoveryCodes> {
    sqlx::query("DELETE FROM recovery_codes WHERE user_id = $1")
        .bind(user)
        .execute(&mut *conn)
        .await?;
    let mut codes = Vec::with_capacity(RECOVERY_CODE_COUNT);
    while codes.len() < RECOVERY_CODE_COUNT {
        let code = recovery_code_from_bytes(&random_bytes()?);
        if !codes.contains(&code) {
            codes.push(code);
        }
    }
    let hashes: Vec<Vec<u8>> = codes.iter().map(|code| recovery_hash(user, code)).collect();
    sqlx::query("INSERT INTO recovery_codes (user_id, code_hash) SELECT $1, UNNEST($2::bytea[])")
        .bind(user)
        .bind(hashes)
        .execute(&mut *conn)
        .await?;
    Ok(RecoveryCodes {
        recovery_codes: codes
            .iter()
            .map(|code| format_recovery_code(code))
            .collect(),
    })
}

/// The current code for `secret` (base32) at `now`, for tests.
#[cfg(feature = "testing")]
pub(crate) fn two_factor_code_at(secret_base32: &str, now: DateTime<Utc>) -> String {
    let secret = data_encoding::BASE32_NOPAD
        .decode(secret_base32.as_bytes())
        .unwrap_or_default();
    let value = hotp(&secret, time_step(now), TOTP_DIGITS).unwrap_or(0);
    format!("{value:0width$}", width = TOTP_DIGITS as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 6238 appendix B's SHA-1 key.
    const RFC_SECRET: &[u8] = b"12345678901234567890";

    fn at(secs: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(secs, 0).unwrap()
    }

    mod rfc_6238 {
        use super::*;

        fn eight_digits(secs: i64) -> u32 {
            hotp(RFC_SECRET, time_step(at(secs)), 8).unwrap()
        }

        #[test]
        fn at_59() {
            assert_eq!(eight_digits(59), 94_287_082);
        }

        #[test]
        fn at_1111111109() {
            assert_eq!(eight_digits(1_111_111_109), 7_081_804);
        }

        #[test]
        fn at_1111111111() {
            assert_eq!(eight_digits(1_111_111_111), 14_050_471);
        }

        #[test]
        fn at_1234567890() {
            assert_eq!(eight_digits(1_234_567_890), 89_005_924);
        }

        #[test]
        fn at_2000000000() {
            assert_eq!(eight_digits(2_000_000_000), 69_279_037);
        }

        #[test]
        fn at_20000000000() {
            assert_eq!(eight_digits(20_000_000_000), 65_353_130);
        }
    }

    mod verify_totp {
        use super::*;

        #[test]
        fn accepts_the_current_code() {
            // RFC 6238 at T = 1111111109, last 6 digits.
            assert_eq!(
                verify_totp(RFC_SECRET, "081804", at(1_111_111_109), None),
                Some(1_111_111_109 / 30)
            );
        }

        #[test]
        fn keeps_leading_zeros() {
            // RFC 6238 at T = 1234567890 → 89005924 → "005924".
            assert!(verify_totp(RFC_SECRET, "005924", at(1_234_567_890), None).is_some());
        }

        #[test]
        fn accepts_one_step_late() {
            assert!(verify_totp(RFC_SECRET, "081804", at(1_111_111_109 + 30), None).is_some());
        }

        #[test]
        fn accepts_one_step_early() {
            assert!(verify_totp(RFC_SECRET, "081804", at(1_111_111_109 - 30), None).is_some());
        }

        #[test]
        fn refuses_two_steps_late() {
            assert_eq!(
                verify_totp(RFC_SECRET, "081804", at(1_111_111_109 + 60), None),
                None
            );
        }

        #[test]
        fn refuses_a_used_step() {
            let step = 1_111_111_109 / 30;
            assert_eq!(
                verify_totp(RFC_SECRET, "081804", at(1_111_111_109), Some(step)),
                None
            );
        }

        #[test]
        fn refuses_a_wrong_code() {
            assert_eq!(
                verify_totp(RFC_SECRET, "081805", at(1_111_111_109), None),
                None
            );
        }
    }

    mod secret_key {
        use super::*;

        fn key() -> SecretKey {
            SecretKey([7; 32])
        }

        #[test]
        fn round_trips_through_base64() {
            let key = key();
            assert_eq!(SecretKey::from_base64(&key.to_base64()).unwrap().0, key.0);
        }

        #[test]
        fn reads_base64_without_padding() {
            let text = key().to_base64();
            assert!(SecretKey::from_base64(text.trim_end_matches('=')).is_ok());
        }

        #[test]
        fn refuses_the_wrong_length() {
            assert_eq!(
                SecretKey::from_base64("c2hvcnQ=").map(|_| ()),
                Err(SecretKeyError)
            );
        }

        #[test]
        fn refuses_non_base64() {
            assert!(SecretKey::from_base64("not base64!").is_err());
        }

        #[test]
        fn debug_hides_it() {
            let key = key();
            assert!(!format!("{key:?}").contains(&key.to_base64()));
        }

        #[test]
        fn generated_keys_differ() {
            assert_ne!(
                SecretKey::generate().unwrap().0,
                SecretKey::generate().unwrap().0
            );
        }

        #[test]
        fn encrypt_round_trips() {
            let sealed = key().encrypt(UserId(1), b"secret").unwrap();
            assert_eq!(key().decrypt(UserId(1), &sealed).unwrap(), b"secret");
        }

        #[test]
        fn ciphertext_hides_the_plaintext() {
            let sealed = key().encrypt(UserId(1), b"secretsecret").unwrap();
            assert!(!sealed.windows(6).any(|w| w == b"secret"));
        }

        #[test]
        fn encrypting_twice_differs() {
            assert_ne!(
                key().encrypt(UserId(1), b"secret").unwrap(),
                key().encrypt(UserId(1), b"secret").unwrap()
            );
        }

        #[test]
        fn another_user_cannot_decrypt() {
            let sealed = key().encrypt(UserId(1), b"secret").unwrap();
            assert!(key().decrypt(UserId(2), &sealed).is_err());
        }

        #[test]
        fn another_key_cannot_decrypt() {
            let sealed = key().encrypt(UserId(1), b"secret").unwrap();
            assert!(SecretKey([8; 32]).decrypt(UserId(1), &sealed).is_err());
        }

        #[test]
        fn short_input_is_refused() {
            assert!(key().decrypt(UserId(1), b"short").is_err());
        }
    }

    #[test]
    fn recovery_hashes_differ_per_user() {
        assert_ne!(
            recovery_hash(UserId(1), "abcdefghjk"),
            recovery_hash(UserId(2), "abcdefghjk")
        );
    }
}
