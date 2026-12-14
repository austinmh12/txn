//! Limits on wrong passwords: [`SignInLimits`] and [`client_ip`].
//!
//! Failures are counted per username (trimmed, lowercased; unknown names
//! too, so a lock never reveals whether a user exists) and per client IP.
//! A key is locked after [`USERNAME_LIMIT`] / [`IP_LIMIT`] consecutive
//! failures, first for [`FIRST_LOCK`], doubling with each further failure up
//! to [`MAX_LOCK`]. The state lives in memory and the clock is passed in, so
//! tests never sleep.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use axum::extract::ConnectInfo;
use axum::http::{Extensions, HeaderMap};

/// Consecutive wrong passwords for one username before it is locked.
pub const USERNAME_LIMIT: u32 = 5;
/// Consecutive wrong passwords from one address before it is locked.
pub const IP_LIMIT: u32 = 20;
/// The first lock; each further failure doubles it.
pub const FIRST_LOCK: Duration = Duration::from_mins(1);
/// The longest a key stays locked.
pub const MAX_LOCK: Duration = Duration::from_mins(15);
/// A key with no failure for this long is forgotten.
pub const FORGET_AFTER: Duration = Duration::from_hours(24);
/// Most keys kept; beyond it the oldest are dropped.
pub const MAX_KEYS: usize = 10_000;

/// What failures are counted against.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Key {
    /// A username, already normalised by [`Key::username`].
    Username(String),
    /// A client address.
    Ip(IpAddr),
}

impl Key {
    /// The key for `username`: trimmed and lowercased.
    #[must_use]
    pub fn username(username: &str) -> Self {
        Self::Username(username.trim().to_lowercase())
    }

    fn limit(&self) -> u32 {
        match self {
            Self::Username(_) => USERNAME_LIMIT,
            Self::Ip(_) => IP_LIMIT,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    failures: u32,
    locked_until: Option<Instant>,
    last_failure: Instant,
}

/// A key that has just become locked (or had its lock extended).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locked {
    /// The key.
    pub key: Key,
    /// How long it is locked for.
    pub duration: Duration,
}

/// Failure counts and locks for every key seen recently.
#[derive(Debug)]
pub struct SignInLimits {
    entries: HashMap<Key, Entry>,
    max_keys: usize,
}

impl Default for SignInLimits {
    fn default() -> Self {
        Self::with_max_keys(MAX_KEYS)
    }
}

impl SignInLimits {
    /// Limits that keep at most `max_keys` keys.
    #[must_use]
    pub fn with_max_keys(max_keys: usize) -> Self {
        Self {
            entries: HashMap::new(),
            max_keys,
        }
    }

    /// Whether a request with these `keys` may go on. If any key is locked,
    /// the time left on the longest lock. Doesn't change any count.
    ///
    /// # Errors
    ///
    /// The time to wait, when a key is locked.
    pub fn check(&self, keys: &[Key], now: Instant) -> Result<(), Duration> {
        let wait = keys
            .iter()
            .filter_map(|key| self.entries.get(key))
            .filter(|entry| !is_stale(entry, now))
            .filter_map(|entry| entry.locked_until)
            .filter_map(|until| until.checked_duration_since(now))
            .filter(|left| !left.is_zero())
            .max();
        wait.map_or(Ok(()), Err)
    }

    /// Counts a wrong password against every key; returns the keys that are
    /// now locked, for logging.
    pub fn failed(&mut self, keys: &[Key], now: Instant) -> Vec<Locked> {
        self.entries.retain(|_, entry| !is_stale(entry, now));
        let mut locked = Vec::new();
        for key in keys {
            let entry = self.entries.entry(key.clone()).or_insert(Entry {
                failures: 0,
                locked_until: None,
                last_failure: now,
            });
            entry.failures = entry.failures.saturating_add(1);
            entry.last_failure = now;
            let over = entry.failures.checked_sub(key.limit());
            if let Some(over) = over {
                let duration = FIRST_LOCK
                    .saturating_mul(2_u32.saturating_pow(over))
                    .min(MAX_LOCK);
                entry.locked_until = Some(now + duration);
                locked.push(Locked {
                    key: key.clone(),
                    duration,
                });
            }
        }
        while self.entries.len() > self.max_keys {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_failure)
                .map(|(key, _)| key.clone());
            match oldest {
                Some(key) => self.entries.remove(&key),
                None => break,
            };
        }
        locked
    }

    /// Clears the counts of these keys after a successful sign-in.
    pub fn succeeded(&mut self, keys: &[Key]) {
        for key in keys {
            self.entries.remove(key);
        }
    }

    /// Number of keys held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no key is held.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

fn is_stale(entry: &Entry, now: Instant) -> bool {
    now.saturating_duration_since(entry.last_failure) >= FORGET_AFTER
}

/// Whole seconds to put in `Retry-After`, rounded up (at least 1).
#[must_use]
pub fn retry_after_secs(wait: Duration) -> u64 {
    let secs = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
    secs.max(1)
}

/// The client's address. With `trust_proxy`, the last `X-Forwarded-For`
/// address (the one the proxy itself appended); otherwise, or if that is
/// missing or unparsable, the connection's peer. `None` when neither is known.
#[must_use]
pub fn client_ip(
    headers: &HeaderMap,
    extensions: &Extensions,
    trust_proxy: bool,
) -> Option<IpAddr> {
    let forwarded = trust_proxy
        .then(|| {
            headers
                .get_all("x-forwarded-for")
                .iter()
                .filter_map(|value| value.to_str().ok())
                .flat_map(|value| value.split(','))
                .next_back()
                .and_then(|last| last.trim().parse::<IpAddr>().ok())
        })
        .flatten();
    forwarded.or_else(|| {
        extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ConnectInfo(addr)| addr.ip())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(name: &str) -> Vec<Key> {
        vec![Key::username(name)]
    }

    fn ip(last: u8) -> Key {
        Key::Ip(IpAddr::from([10, 0, 0, last]))
    }

    fn fail_n(limits: &mut SignInLimits, keys: &[Key], n: u32, now: Instant) {
        for _ in 0..n {
            limits.failed(keys, now);
        }
    }

    mod limits {
        use super::*;

        #[test]
        fn under_the_limit_passes() {
            let (mut limits, now) = (SignInLimits::default(), Instant::now());
            fail_n(&mut limits, &user("alice"), USERNAME_LIMIT - 1, now);
            assert_eq!(limits.check(&user("alice"), now), Ok(()));
        }

        #[test]
        fn locks_at_the_limit_for_a_minute() {
            let (mut limits, now) = (SignInLimits::default(), Instant::now());
            fail_n(&mut limits, &user("alice"), USERNAME_LIMIT, now);
            assert_eq!(limits.check(&user("alice"), now), Err(FIRST_LOCK));
        }

        #[test]
        fn reports_the_time_left() {
            let (mut limits, now) = (SignInLimits::default(), Instant::now());
            fail_n(&mut limits, &user("alice"), USERNAME_LIMIT, now);
            let later = now + Duration::from_secs(45);
            assert_eq!(
                limits.check(&user("alice"), later),
                Err(Duration::from_secs(15))
            );
        }

        #[test]
        fn the_lock_expires() {
            let (mut limits, now) = (SignInLimits::default(), Instant::now());
            fail_n(&mut limits, &user("alice"), USERNAME_LIMIT, now);
            assert_eq!(limits.check(&user("alice"), now + FIRST_LOCK), Ok(()));
        }

        #[test]
        fn each_further_failure_doubles_the_lock() {
            let (mut limits, now) = (SignInLimits::default(), Instant::now());
            fail_n(&mut limits, &user("alice"), USERNAME_LIMIT, now);
            let later = now + FIRST_LOCK;
            limits.failed(&user("alice"), later);
            assert_eq!(limits.check(&user("alice"), later), Err(FIRST_LOCK * 2));
        }

        #[test]
        fn the_lock_is_capped() {
            let (mut limits, now) = (SignInLimits::default(), Instant::now());
            fail_n(&mut limits, &user("alice"), USERNAME_LIMIT + 50, now);
            assert_eq!(limits.check(&user("alice"), now), Err(MAX_LOCK));
        }

        #[test]
        fn failed_reports_a_new_lock() {
            let (mut limits, now) = (SignInLimits::default(), Instant::now());
            fail_n(&mut limits, &user("alice"), USERNAME_LIMIT - 1, now);
            assert_eq!(
                limits.failed(&user("alice"), now),
                vec![Locked {
                    key: Key::username("alice"),
                    duration: FIRST_LOCK
                }]
            );
        }

        #[test]
        fn success_clears_the_count() {
            let (mut limits, now) = (SignInLimits::default(), Instant::now());
            fail_n(&mut limits, &user("alice"), USERNAME_LIMIT - 1, now);
            limits.succeeded(&user("alice"));
            fail_n(&mut limits, &user("alice"), USERNAME_LIMIT - 1, now);
            assert_eq!(limits.check(&user("alice"), now), Ok(()));
        }

        #[test]
        fn usernames_ignore_case_and_outer_spaces() {
            let (mut limits, now) = (SignInLimits::default(), Instant::now());
            for name in ["alice", "ALICE", " Alice ", "aLiCe", "alice"] {
                limits.failed(&user(name), now);
            }
            assert!(limits.check(&user("Alice"), now).is_err());
        }

        #[test]
        fn usernames_are_independent() {
            let (mut limits, now) = (SignInLimits::default(), Instant::now());
            fail_n(&mut limits, &user("alice"), USERNAME_LIMIT, now);
            assert_eq!(limits.check(&user("bob"), now), Ok(()));
        }

        #[test]
        fn ip_and_username_are_counted_separately() {
            let (mut limits, now) = (SignInLimits::default(), Instant::now());
            let keys = [Key::username("alice"), ip(1)];
            fail_n(&mut limits, &keys, USERNAME_LIMIT, now);
            // The username is locked, the address (limit 20) is not.
            assert_eq!(limits.check(&[ip(1)], now), Ok(()));
        }

        #[test]
        fn an_address_locks_at_its_own_limit() {
            let (mut limits, now) = (SignInLimits::default(), Instant::now());
            for n in 0..IP_LIMIT {
                limits.failed(&[Key::username(&format!("user{n}")), ip(1)], now);
            }
            assert_eq!(
                limits.check(&[Key::username("fresh"), ip(1)], now),
                Err(FIRST_LOCK)
            );
        }

        #[test]
        fn any_locked_key_refuses_and_the_longest_wait_wins() {
            let (mut limits, now) = (SignInLimits::default(), Instant::now());
            fail_n(&mut limits, &user("alice"), USERNAME_LIMIT + 1, now);
            fail_n(&mut limits, &user("bob"), USERNAME_LIMIT, now);
            let keys = [Key::username("bob"), Key::username("alice")];
            assert_eq!(limits.check(&keys, now), Err(FIRST_LOCK * 2));
        }

        #[test]
        fn check_does_not_extend_a_lock() {
            let (mut limits, now) = (SignInLimits::default(), Instant::now());
            fail_n(&mut limits, &user("alice"), USERNAME_LIMIT, now);
            let _ = limits.check(&user("alice"), now);
            let _ = limits.check(&user("alice"), now);
            assert_eq!(limits.check(&user("alice"), now), Err(FIRST_LOCK));
        }
    }

    mod forgetting {
        use super::*;

        #[test]
        fn a_key_is_forgotten_after_a_day_without_failures() {
            let (mut limits, now) = (SignInLimits::default(), Instant::now());
            fail_n(&mut limits, &user("alice"), USERNAME_LIMIT - 1, now);
            let later = now + FORGET_AFTER;
            limits.failed(&user("bob"), later);
            assert_eq!(limits.len(), 1);
        }

        #[test]
        fn a_forgotten_count_starts_again() {
            let (mut limits, now) = (SignInLimits::default(), Instant::now());
            fail_n(&mut limits, &user("alice"), USERNAME_LIMIT - 1, now);
            let later = now + FORGET_AFTER;
            limits.failed(&user("alice"), later);
            assert_eq!(limits.check(&user("alice"), later), Ok(()));
        }

        #[test]
        fn the_map_is_capped_dropping_the_oldest() {
            let mut limits = SignInLimits::with_max_keys(3);
            let start = Instant::now();
            for n in 0..5_u64 {
                limits.failed(&user(&format!("user{n}")), start + Duration::from_secs(n));
            }
            assert_eq!(limits.len(), 3);
            fail_n(
                &mut limits,
                &user("user0"),
                1,
                start + Duration::from_secs(9),
            );
            // user0 was dropped as the oldest, so it was re-added; user2 is
            // now the oldest of the three and has gone.
            assert!(!limits.entries.contains_key(&Key::username("user2")));
        }
    }

    mod retry_after {
        use super::*;

        #[test]
        fn rounds_up_to_whole_seconds() {
            assert_eq!(retry_after_secs(Duration::from_millis(1500)), 2);
        }

        #[test]
        fn is_at_least_one() {
            assert_eq!(retry_after_secs(Duration::ZERO), 1);
        }

        #[test]
        fn keeps_whole_seconds() {
            assert_eq!(retry_after_secs(FIRST_LOCK), 60);
        }
    }

    mod client_ip {
        use super::*;

        fn peer(extensions: &mut Extensions, addr: &str) {
            extensions.insert(ConnectInfo(addr.parse::<SocketAddr>().unwrap()));
        }

        fn forwarded(value: &str) -> HeaderMap {
            let mut headers = HeaderMap::new();
            headers.insert("x-forwarded-for", value.parse().unwrap());
            headers
        }

        #[test]
        fn uses_the_peer_by_default() {
            let mut extensions = Extensions::new();
            peer(&mut extensions, "192.0.2.1:5000");
            assert_eq!(
                client_ip(&forwarded("203.0.113.9"), &extensions, false),
                Some(IpAddr::from([192, 0, 2, 1]))
            );
        }

        #[test]
        fn trusting_the_proxy_uses_the_last_forwarded_address() {
            let mut extensions = Extensions::new();
            peer(&mut extensions, "192.0.2.1:5000");
            assert_eq!(
                client_ip(&forwarded("6.6.6.6, 203.0.113.9"), &extensions, true),
                Some(IpAddr::from([203, 0, 113, 9]))
            );
        }

        #[test]
        fn trusting_the_proxy_falls_back_to_the_peer() {
            let mut extensions = Extensions::new();
            peer(&mut extensions, "192.0.2.1:5000");
            assert_eq!(
                client_ip(&forwarded("not-an-ip"), &extensions, true),
                Some(IpAddr::from([192, 0, 2, 1]))
            );
        }

        #[test]
        fn is_none_without_any_address() {
            assert_eq!(client_ip(&HeaderMap::new(), &Extensions::new(), true), None);
        }
    }
}
