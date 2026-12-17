//! Password hashes (Argon2id, PHC strings) and session tokens.
//!
//! Hashing is slow on purpose, so it runs on tokio's blocking pool rather
//! than holding up other requests.

use std::fmt;
use std::sync::OnceLock;

use argon2::Argon2;
use argon2::password_hash::{self, PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use sha2::{Digest, Sha256};

use super::StoreError;

type Result<T> = std::result::Result<T, StoreError>;

/// A new session's token, given to the client once. Only its SHA-256 is
/// stored. `Debug` hides it.
#[derive(Clone, PartialEq, Eq)]
pub struct SessionToken(String);

impl SessionToken {
    /// 32 random bytes as 64 lower-case hex digits.
    pub(super) fn generate() -> Result<Self> {
        new_token().map(Self)
    }

    /// The token text, to send to the client.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The token text, owned.
    #[must_use]
    pub fn into_string(self) -> String {
        self.0
    }
}

impl fmt::Debug for SessionToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionToken(***)")
    }
}

/// 32 random bytes as 64 lower-case hex digits (session, device and
/// challenge tokens).
pub(super) fn new_token() -> Result<String> {
    Ok(hex(&random_bytes::<32>()?))
}

/// `N` random bytes from the operating system.
pub(super) fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0_u8; N];
    getrandom::fill(&mut bytes).map_err(|e| StoreError::Crypto(e.to_string()))?;
    Ok(bytes)
}

/// The stored form of a session token: its SHA-256.
pub(super) fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// Hashes `password` into an Argon2id PHC string with a fresh random salt.
pub(super) async fn hash_password(password: &str) -> Result<String> {
    let password = password.to_owned();
    blocking(move || hash_now(&password)).await?
}

/// Whether `password` matches the PHC string `hash`.
pub(super) async fn verify_password(password: &str, hash: &str) -> Result<bool> {
    let (password, hash) = (password.to_owned(), hash.to_owned());
    blocking(move || verify_now(&password, &hash)).await?
}

/// Spends about as long as [`verify_password`] does for a real user, so a
/// wrong username can't be told apart from a wrong password by timing.
pub(super) async fn verify_dummy(password: &str) -> Result<()> {
    static DUMMY: OnceLock<Option<String>> = OnceLock::new();
    let password = password.to_owned();
    blocking(move || {
        if let Some(hash) = DUMMY.get_or_init(|| hash_now("not a real password").ok()) {
            let _ = verify_now(&password, hash);
        }
    })
    .await
}

fn hash_now(password: &str) -> Result<String> {
    let mut salt = [0_u8; 16];
    getrandom::fill(&mut salt).map_err(|e| StoreError::Crypto(e.to_string()))?;
    let salt = SaltString::encode_b64(&salt).map_err(hash_error)?;
    let hash = Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map_err(hash_error)?;
    Ok(hash.to_string())
}

fn verify_now(password: &str, hash: &str) -> Result<bool> {
    let parsed = PasswordHash::new(hash).map_err(hash_error)?;
    match Argon2::default().verify_password(password.as_bytes(), &parsed) {
        Ok(()) => Ok(true),
        Err(password_hash::Error::Password) => Ok(false),
        Err(error) => Err(hash_error(error)),
    }
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| StoreError::Crypto(e.to_string()))
}

fn hash_error(error: password_hash::Error) -> StoreError {
    StoreError::Crypto(error.to_string())
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_64_hex_digits() {
        let token = SessionToken::generate().unwrap();
        assert!(
            token.as_str().len() == 64
                && token
                    .as_str()
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "{}",
            token.as_str()
        );
    }

    #[test]
    fn tokens_differ() {
        assert_ne!(
            SessionToken::generate().unwrap(),
            SessionToken::generate().unwrap()
        );
    }

    #[test]
    fn token_debug_hides_the_token() {
        let token = SessionToken::generate().unwrap();
        assert!(!format!("{token:?}").contains(token.as_str()));
    }

    #[test]
    fn token_hash_is_sha256() {
        assert_eq!(
            hex(&token_hash("abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn hash_is_argon2id_phc() {
        assert!(hash_now("password123").unwrap().starts_with("$argon2id$"));
    }

    #[test]
    fn verify_accepts_the_password() {
        let hash = hash_now("password123").unwrap();
        assert!(verify_now("password123", &hash).unwrap());
    }

    #[test]
    fn verify_refuses_another_password() {
        let hash = hash_now("password123").unwrap();
        assert!(!verify_now("password124", &hash).unwrap());
    }

    #[test]
    fn same_password_hashes_differently() {
        assert_ne!(
            hash_now("password123").unwrap(),
            hash_now("password123").unwrap()
        );
    }
}
