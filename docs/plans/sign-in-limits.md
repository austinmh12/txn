# Plan: limit sign-in attempts (roadmap item 5)

## Problem

`POST /api/session` (`routes::sign_in`) checks any number of passwords as fast as the server
answers; a refused sign-in is only logged. `PUT /api/password` likewise lets a stolen session
guess the current password without limit.

## Policy

Kept in memory in `txn-server` (one server process; it resets on restart, which is acceptable).

- Two kinds of key, counted separately: the **username** (trimmed, lowercased; unknown names
  are counted too, so a lockout never reveals whether a user exists) and the **client IP**.
- A key is locked after `USERNAME_LIMIT = 5` (username) or `IP_LIMIT = 20` (IP) consecutive
  failures. The first lock lasts 1 minute and each further failure doubles it, up to 15 minutes.
- While **either** key is locked, the request is refused with **429 Too Many Requests** and a
  `Retry-After` header (whole seconds, rounded up), *before* the password is checked, so a
  locked account can't be probed. A refused request doesn't extend the lock.
- A successful sign-in clears that username's and that IP's failure counts.
- Entries are forgotten after 24 hours without a failure. The map is pruned as it is used
  and capped (e.g. 10,000 keys; drop the oldest), so it can't grow without bound.
- `PUT /api/password` with a wrong current password counts as a failure for that user's
  username (and IP), and is refused with 429 in the same way.
- Log a `warn!` when a key becomes locked (username or IP, and for how long); never log
  passwords.

## Client IP

- Serve with `into_make_service_with_connect_info::<SocketAddr>()` and read `ConnectInfo`.
- The deploy docs put the server behind a reverse proxy, where the peer is always the proxy.
  New env var `TXN_TRUST_PROXY` (`true`/`false`, default false): when true, use the **last**
  address in `X-Forwarded-For` (the one the proxy itself appended), falling back to the peer.
  Document it in `crates/txn-server/src/main.rs` docs, `docker/README.md` (HTTPS step) and the
  compose/env example if there is one.

## Code

- `crates/txn-server/src/throttle.rs` (new): `SignInLimits` with an injectable clock (a
  `now: Instant` parameter on each method, or a clock trait) so it's tested without sleeping:
  `check(keys, now) -> Result<(), Duration>` (retry after), `failed(keys, now)`,
  `succeeded(keys)`. Held in `AppState` (`Arc<Mutex<…>>`; a `std::sync::Mutex` is fine because
  nothing awaits while it's held).
- `routes::sign_in` and `routes::change_password` use it. `ApiError` gains a variant for 429
  that sets `Retry-After`.
- `txn_core::messages::too_many_sign_ins(retry_after_secs: u64) -> String`, e.g. `Too many
  sign-in attempts. Try again in 2 minutes.` ("in 1 minute", and seconds under a minute:
  "in 30 seconds"). This is the 429 body's `error` text, so every app shows it as is.
- `txn-client`: check that a 429 surfaces as `ClientError::Server { status: 429, message }`
  with the message (not as `BadLogin` or unreachable). Add a test with a mock 429.
- UIs (tui, desktop, web): check that the sign-in page and the change-password form show a
  429's message as the error (no generic "couldn't reach the server"). Change them only if
  they don't. Keep the cursor where it is (no field to fix).

## README

Sign-in bullet: after 5 wrong passwords for a username (or 20 from one address) sign-in is
paused, starting at 1 minute and doubling up to 15; the message says how long. The same
applies to the current password in Change password. Mention `TXN_TRUST_PROXY` in the deploy
docs. The main agent edits the README.

## Tests first

- `throttle` unit tests: under the limit passes; locks at the limit; doubling and the cap;
  a lock expiring; success resets; usernames are case-insensitive; IP and username keys
  independent; pruning after 24 h and the size cap.
- `tests/api.rs`: 5 wrong passwords then the right one gets 429 with `Retry-After`; another
  username from another IP still signs in; unknown usernames lock the same way; the IP limit
  across many usernames; `X-Forwarded-For` ignored unless `TXN_TRUST_PROXY`; change password
  with a wrong current password is throttled too.
