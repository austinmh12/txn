# txn-server

A thin axum JSON API over `txn_core::Store`. All three apps use it: the web UI through the
browser, terminal and desktop through `txn-client`. It is the only process that holds
database credentials. It contains no business logic: each handler parses the request, calls
one `Store`/`UserStore` method and returns the result as JSON.

## Sessions and auth

- `POST /api/session` (`SignInRequest { username, password, device? }`; plain `Credentials`
  still read) purges expired sessions (and two-factor challenges/devices), checks the login
  with `Store::authenticate` (401 `BAD_LOGIN` if wrong). If the user has two-factor sign-in and
  no valid remembered device token **of that user** came (body `device`, else the `txn_device`
  cookie), it answers 200 `{ "two_factor": { "challenge" } }` (`SignInResponse::TwoFactor`,
  503 `MISSING_SECRET_KEY` without `TXN_SECRET_KEY`) and does **not** clear the sign-in
  limits' counts. Otherwise it starts a session in the database (`Store::create_session_on`,
  recording the device) and returns 200 `SessionResponse { token, username }`. It also
  sets `txn_session=<token>; HttpOnly; SameSite=Strict; Path=/` (plus `; Secure` when the
  state has secure cookies). A session token the request already carried is deleted after
  the new one exists.
- `POST /api/session/two-factor` (`TwoFactorVerify { challenge, code, remember }`): looks up
  the challenge's user (`challenge_user`; none → 401 `SIGN_IN_AGAIN`), answers 429 while that
  username or IP is locked, then `verify_challenge(.., state.secret_key(), Utc::now())`. A
  wrong code is 401 `WRONG_CODE` and counts like a wrong password; an expired/used-up
  challenge 401 `SIGN_IN_AGAIN`. Success clears the counts and starts the session like
  sign-in (`start_session`); with `remember` it first calls `remember_device` with
  `two_factor::device_label(User-Agent)`, returns the token in `SessionResponse::device` and
  sets `txn_device=<token>; HttpOnly; SameSite=Strict; Path=/api/session; Max-Age=2592000`
  (+ `Secure`). A recovery code sets `SessionResponse::recovery_codes_left`.
- Two-factor settings (`routes.rs`, all need a session): `GET /two-factor` (status;
  `current` from `Store::session_device(token)`), `POST /two-factor/setup`, `/disable` and
  `/recovery-codes` check the password with `check_password` (same limits as reset/restore),
  `POST /two-factor/enable` takes a code (422 wrong code, 409 no pending key),
  `DELETE /two-factor/devices/{id}` (404 for a missing/another user's) and
  `DELETE /two-factor/devices`. Disable and forget-all also clear the device cookie.
  `PUT /api/password` now also forgets every remembered device (in the store).
- Every other route takes the `Session` extractor (`session.rs`). It reads
  `Authorization: Bearer <token>` first, then the cookie, and looks the token up with
  `Store::session_user`. A missing, unknown or expired token gives 401 `NOT_SIGNED_IN`.
  Otherwise it gives `Session { user, store: UserStore, token }`, so every handler works on
  the signed-in user's own data only.
- Every session is labelled with `two_factor::device_label(User-Agent)` when it starts (`start_session` →
  `Store::create_session_with`). `GET /api/sessions` answers `Vec<SignedInDevice>` (`signed_in_devices`, this
  session first) and `DELETE /api/sessions` (`sign_out_other_devices`) ends every other session of the user
  (`delete_other_sessions`) and answers `SessionsEnded { ended }`.
- `DELETE /api/session` deletes the request's session (if any) and clears the cookie (204,
  also without a session).
- `PUT /api/password` (`PasswordChange`) calls `Store::change_password` (401 `BAD_LOGIN`
  for a wrong current password, 422 for a too-short one), then `delete_other_sessions` so
  only the current session stays signed in.
- Wrong passwords are limited (`throttle.rs`): 5 consecutive failures for a username
  (trimmed, lowercased; unknown names count too) or 20 for a client IP lock that key for 1
  minute, doubling per further failure up to 15 minutes. While either key is locked,
  `POST /api/session` and `PUT /api/password` answer 429 `ApiError::TooManySignIns` (text
  `messages::too_many_sign_ins`, `Retry-After` in whole seconds) before the password is
  checked. A refusal doesn't extend the lock; a success clears the username's and IP's counts;
  a wrong current password in `PUT /api/password` counts for that user. State is in memory
  (`AppState::limits`, resets on restart); entries are dropped after 24 h and capped at 10,000.
- `POST /api/data/reset` (`ResetRequest`) and `POST /api/restore` (`RestoreRequest`) ask for the
  password again (`routes::check_password`, via `Store::authenticate` on the session's
  username) with the same limits: 429 while locked (before checking), a wrong password is 401
  `BAD_LOGIN` and counts for that user/IP (the session stays), success clears the counts.
  `/api/restore` has a 64 MB body limit (`RESTORE_BODY_LIMIT`, `DefaultBodyLimit::max`); other
  routes keep axum's 2 MB. `DELETE /api/data` is gone (404).
- `POST /api/undo/{id}` asks for no password: it only brings back the user's own recent data,
  after the app's confirmation. Restore points are taken by the store inside the bulk routes'
  own transactions; the handlers don't do anything extra.
- Client IP: `ConnectInfo<SocketAddr>` (`main.rs` serves with connect info); with
  `TXN_TRUST_PROXY` the last `X-Forwarded-For` address, falling back to the peer. Without
  connect info (router tests with `oneshot`) only the username is counted; tests add the IP
  with `Request::builder().extension(ConnectInfo(addr))`.
- Sessions live in the database, so a restart signs no one out. Never log passwords or
  tokens, codes or keys (`Credentials`, `PasswordChange`, `SessionResponse`, `SignInRequest`,
  `TwoFactorVerify`, `TwoFactorSetup`, `RecoveryCodes` and `SecretKey` hide them in `Debug`).

## Files

| File | Purpose |
|---|---|
| `src/main.rs` | Reads env, `Store::connect`, `check_migrations` (exits with `messages::schema_out_of_date()` if behind), builds the router, serves with graceful shutdown |
| `src/lib.rs` | `router(store)` / `router_with(AppState)`: every route nested under `/api`; `with_web_app` (serves `crates/txn-web/dist` with an `index.html` fallback); `with_cors` (allows credentials so the cookie is sent); `parse_origins`, `parse_flag` |
| `src/auto_backups.rs` | The automatic backups background task: `run_once(store, now)` (`Store::take_automatic_backups`, logs failures per user and how many were taken), `run(store, every)` (now, then every `every`; errors logged), `spawn(store)` with `CHECK_EVERY` (1 hour). `main.rs` spawns it after the schema check. Routes `GET /backups/automatic` (`automatic_backups`) and `GET /backups/automatic/{id}` (`automatic_backup`, 404 for a missing or another user's) are in `routes.rs`; restoring one is the normal `POST /restore` |
| `src/throttle.rs` | `SignInLimits` (injectable `Instant`, no sleeping in tests), `Key`, `client_ip`, `retry_after_secs` |
| `src/session.rs` | `AppState` (`Store`, `with_secure_cookies`, `with_trust_proxy`, `with_secret_key(Option<SecretKey>)`/`secret_key()`, `limits()`), the `Session` extractor, `session_token`/`bearer_token`/`cookie_token`/`device_cookie`, `Set-Cookie` values (`set_cookie`, `clear_cookie`, `set_device_cookie`, `clear_device_cookie`) |
| `src/routes.rs` | `sign_in`/`sign_out`, `settings` (answers `SettingsResponse` via `settings_with_version`)/`save_settings`, `change_password`, `versions` (`GET /version` → `Versions`, one row read: no snapshot, no `extend_repeats`; takes the normal `Session`, so polling keeps an open app's session alive), `check_password` + `reset_all`/`backup`/`restore`, then one handler per data route, each taking `Session { store, .. }`. "Today" for repeats is the server's local date (`chrono::Local`): `snapshot` first runs `extend_repeats(today)` (a failure is logged and the snapshot still loads); `create_repeat` (201), `update_repeat`, `delete_repeat` answer `RepeatSaved` / `RepeatDeleted`; `accept_suggestion` (`POST /repeats/suggestions`, `AcceptSuggestion` → 201 `SuggestionAccepted { repeat, attached, created }`, 404 for a gone/foreign/already-attached transaction), `dismiss_suggestion` (`POST /repeats/suggestions/dismissed`, `SuggestionKey` → the stored key, 422 blank); `set_budget` (`PUT /categories/{id}/budget`, `BudgetChange` → 200 `BudgetSaved { budget }`, `null` after a removal; 404 for a missing/another user's category or a missing entry, 422 for Start or a negative amount); category groups: `set_category_group` (`PUT /categories/{id}/group`, `CategoryGroupChange` → `CategoryGrouped { group }`), `rename_category_group` (`PUT /category-groups/{id}`, `NameRequest` → `CategoryGroup`, 409 taken, 422 blank), `delete_category_group` (`DELETE /category-groups/{id}` → the deleted `CategoryGroup`), `set_group_budget` (`PUT /category-groups/{id}/budget` → `GroupBudgetSaved`); 404 for another user's group or category; `set_low_balance_limit` (`PUT /accounts/{id}/low-balance`, `LowBalanceChange` → 200 `LowBalanceSaved { limit }`, `null` after a removal; 404 for a missing/another user's account); `reconcile_account` (`POST /accounts/{id}/reconcile`, last in the file) answers `ReconcileResponse` (404 for another user's account, 422 with the message for a mismatch or a transaction not on the account); `list_import_profiles`/`save_import_profile`/`delete_import_profile` (`GET`/`PUT /import-profiles` → `Vec<ImportProfile>` / `ProfileSaved`, 422 for a blank or long name or missing required columns; `DELETE /import-profiles/{id}` → the deleted `ImportProfile`, 404 for a missing or another user's); `undo_points` (`GET /undo`) and `undo` (`POST /undo/{id}`, no password, 404 for a missing or another user's point); `update_transaction_with_matching` passes `UpdateWithMatching::scope` to the store |
| `src/error.rs` | `ApiError`: maps `StoreError` to a status (two-factor: `WrongCode`/`SignInAgain` 401, `WrongSetupCode`/`Code` 422, `NoPendingSetup`/`NotEnabled` 409, `MissingSecretKey` 503; Validation/Password 422, NotFound/UserNotFound 404, Duplicate 409, ProtectedCategory 403, BadLogin 401, SchemaOutOfDate 503, Crypto/Migration/Database 500 with the message hidden), `NotSignedIn` (401), `TooManySignIns` (429 + `Retry-After`) and bad requests, with a `txn_core::api::ErrorResponse` body |
| `tests/two_factor.rs` | Two-factor flow over the router with `AppState::with_secret_key(Some(test_secret_key()))` and a `ConnectInfo` address: no 2FA, challenge (no session cookie), right/wrong code, unknown/expired challenge, wrong codes lock (a right password alone doesn't clear them), recovery code (`recovery_codes_left`), remember (token + cookie attributes), device in body or cookie, another user's/expired device ignored, User-Agent label, `current`, password change forgets devices, forget one/all, settings routes (password checks, setup → enable, 422/409), missing key (503 on the code step and setup; no-2FA users and remembered devices still sign in) |
| `tests/api.rs` | Integration tests for automatic backups (the background check once a day per user, list with counts, download restores through `/restore` and keeps the list, another user's/missing 404, needs a session, versions unchanged), sessions, auth, signed-in devices (User-Agent labels, this one first, sign out the others, per user, need a session), isolation, settings (incl. `settings_version`), password, `GET /version` (moves on data writes, settings saves and restore; not on reads or the snapshot's repeat top-up; needs a session; per user; `data_version` in the snapshot) and every data route |

## Environment

Read from the process environment only (no `.env` file):

- `DATABASE_URL` (required): the database, as the limited `txn_app` role. The server never
  migrates; the admin runs `txn-admin migrate`.
- `TXN_SERVER_ADDR`: default `127.0.0.1:3000`
- `TXN_WEB_DIST`: default `crates/txn-web/dist`. Served only if the directory exists
  (run `trunk build` first).
- `TXN_CORS_ORIGINS`: comma-separated list (credentials allowed). You don't need it with
  `trunk serve`, which proxies `/api`.
- `TXN_SECURE_COOKIES`: `true`/`1`/`yes`/`on` marks the cookie `Secure` (behind HTTPS).
- `TXN_TRUST_PROXY`: `true`/`1`/`yes`/`on` reads the client IP from the last
  `X-Forwarded-For` entry (behind a proxy that appends it). Default false.
- `TXN_SECRET_KEY`: 32 bytes in base64 (`txn-admin gen-key`) that encrypts users' TOTP keys
  (AES-256-GCM). Unset/empty: a warning is logged and two-factor setup and code steps answer
  503 `MISSING_SECRET_KEY` (remembered devices still sign in). Set but invalid: the server
  exits. Never log it.
- `RUST_LOG`: default `info` (tracing).

## Routes

The source of truth for routes and their bodies is the table in the module docs of
`crates/txn-core/src/api/mod.rs`. Request and response types live in `txn_core::api` (or are
model, `settings`, `accounts`, `bulk` or `import` types), so the server and every client
share them.

To add an endpoint:

1. Add or reuse the `UserStore` method in `txn-core` (test first in `txn-core/tests/store.rs`).
2. Add any new body types to `txn_core::api`, and add a row to its route table.
3. Add the `ApiRequest` builder in `txn_core::api::request` (with a test).
4. Add the handler in `routes.rs` (taking `Session { store, .. }: Session`) and the
   `.route(...)` in `lib.rs::router_with`.
5. Add a test to `tests/api.rs`, and the matching method to `txn-client`.

Unknown paths and wrong methods return JSON errors through `routes::not_found` and
`routes::method_not_allowed`. Bills were removed (migration `20261216000000_remove_bills.sql`), so
`/api/bills` is an unknown path (404).

## Tests

`tests/api.rs` makes a `TestDb` (on the test server, `txn_core::testing`) for each test; it
never touches `DATABASE_URL` or a `transactions` database. Users come from
`db.user("alice")` (password `TEST_PASSWORD`) and sign in through `POST /api/session`.
`app(&db).await` creates "alice", signs her in and layers her bearer token onto every later
request (`tower_http::set_header`), so data-route tests just call `send`/`get`. Session tests
use `respond`, `respond_bearer` and `respond_with` to choose the cookie or bearer token, and
expire sessions by moving `last_used_at` back with SQL. Requests go straight to the router
with `tower::ServiceExt::oneshot`; no port is bound (`txn-client`'s tests do bind one).
Response bodies are read with `http-body-util` and checked as `serde_json` values or
`txn_core` types.
