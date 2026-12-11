# txn-server

A thin axum JSON API over `txn_core::Store`. It exists only for the web UI (`txn-web`).
It contains no business logic: each handler parses the request, calls one `Store` method
and returns the result as JSON.

It starts with **no database**. Each browser signs in with `POST /api/session`
(`txn_core::Credentials`), which connects through the injected `Connector`
(production: `Store::sign_in`) and keeps that browser's `Store` in an in-memory session
map under a random 256-bit id (`getrandom`), sent back as
`Set-Cookie: txn_session=<id>; HttpOnly; SameSite=Strict; Path=/`. Signing in again
with a valid cookie closes the old session (only after the new one works).
`DELETE /api/session` closes the store and clears the cookie (204 even with no session).
Sessions are lost when the server restarts; the web app then gets 401 and returns to
its sign-in page. Never log passwords (`Credentials`' `Debug` hides it).

## Files

| File | Purpose |
|---|---|
| `src/main.rs` | Reads env, builds the router with `Connector::sign_in()`, serves with graceful shutdown |
| `src/lib.rs` | `router(connector)`: every route nested under `/api`; `with_web_app` (serves `crates/txn-web/dist` with an `index.html` fallback); `with_cors` (allows credentials so the cookie is sent); `parse_origins` |
| `src/session.rs` | `Connector` (injectable `Credentials -> Result<Store, ConnectError>`), `AppState` (session map + connector), the `Session` extractor (401 `NOT_SIGNED_IN` without a known cookie), cookie parsing and `Set-Cookie` values |
| `src/routes.rs` | `sign_in`/`sign_out`, then one handler per route, each taking `Session(store)` |
| `src/error.rs` | `ApiError`: maps `StoreError`, `ConnectError` (401 `BadLogin`, 502 `Unreachable`/`CreateDatabase`, 500 otherwise, always with its message), `NotSignedIn` (401) and bad requests to a status code and a `txn_core::api::ErrorResponse` body |
| `tests/api.rs` | Integration tests for the session routes and every other route |

## Environment

Read from the process environment only (no `.env` file, no `DATABASE_URL`):

- `TXN_SERVER_ADDR`: default `127.0.0.1:3000`
- `TXN_WEB_DIST`: default `crates/txn-web/dist`. Served only if the directory exists
  (run `trunk build` first).
- `TXN_CORS_ORIGINS`: comma-separated list (credentials allowed). You don't need it with
  `trunk serve`, which proxies `/api`.
- `RUST_LOG`: default `info` (tracing).

## Routes

The source of truth for routes and their bodies is the table in the module docs of
`crates/txn-core/src/api.rs`. Request and response types live in `txn_core::api` (or are
model, `accounts`, `bulk` or `import` types), so the server and the wasm client share them.

To add an endpoint:

1. Add or reuse the `Store` method in `txn-core` (test first in `txn-core/tests/store.rs`).
2. Add any new body types to `txn_core::api`, and add a row to its route table.
3. Add the handler in `routes.rs` (taking `Session(store): Session`) and the
   `.route(...)` in `lib.rs::router`.
4. Add a test to `tests/api.rs`.
5. Add the matching `ApiRequest` builder in `txn-web/src/state/api.rs`.

Unknown paths and wrong methods return JSON errors through `routes::not_found` and
`routes::method_not_allowed`.

## Tests

`tests/api.rs` makes a `TestDb` (on the test server, `txn_core::testing`) for each test.
`app(&db).await` builds `router(test_connector(&db))`, signs in once with
`POST /api/session` and layers the session cookie onto every later request
(`tower_http::set_header`), so route tests just call `send`/`get`. The test connector
opens a fresh lazy pool on the `TestDb` for the password `PASSWORD` and returns
`ConnectError::BadLogin` otherwise; it never touches the real `transactions` database.
Failure mapping is tested with connectors that return a `ConnectError` directly.
Requests go straight to the router with `tower::ServiceExt::oneshot`; no port is bound.
Response bodies are read with `http-body-util` and checked as `serde_json` values or
`txn_core` types.
