# txn-server

A thin axum JSON API over `txn_core::Store`. It exists only for the web UI (`txn-web`).
It contains no business logic: each handler parses the request, calls one `Store` method
and returns the result as JSON.

## Files

| File | Purpose |
|---|---|
| `src/main.rs` | Reads env, connects `Store`, builds the router, serves with graceful shutdown |
| `src/lib.rs` | `router(store)`: every route nested under `/api`; `with_web_app` (serves `crates/txn-web/dist` with an `index.html` fallback); `with_cors`; `parse_origins` |
| `src/routes.rs` | One handler per route, each taking `State<Store>` |
| `src/error.rs` | `ApiError`: maps `StoreError` and bad requests to a status code and a `txn_core::api::ErrorResponse` body |
| `tests/api.rs` | Integration tests for every route |

## Environment

- `DATABASE_URL` (required)
- `TXN_SERVER_ADDR`: default `127.0.0.1:3000`
- `TXN_WEB_DIST`: default `crates/txn-web/dist`. Served only if the directory exists
  (run `trunk build` first).
- `TXN_CORS_ORIGINS`: comma-separated list. You don't need it with `trunk serve`, which
  proxies `/api`.
- `RUST_LOG`: default `info` (tracing).

## Routes

The source of truth for routes and their bodies is the table in the module docs of
`crates/txn-core/src/api.rs`. Request and response types live in `txn_core::api` (or are
model, `accounts`, `bulk` or `import` types), so the server and the wasm client share them.

To add an endpoint:

1. Add or reuse the `Store` method in `txn-core` (test first in `txn-core/tests/store.rs`).
2. Add any new body types to `txn_core::api`, and add a row to its route table.
3. Add the handler in `routes.rs` and the `.route(...)` in `lib.rs::router`.
4. Add a test to `tests/api.rs`.
5. Add the matching `ApiRequest` builder in `txn-web/src/state/api.rs`.

Unknown paths and wrong methods return JSON errors through `routes::not_found` and
`routes::method_not_allowed`.

## Tests

`tests/api.rs` makes a `TestDb` (on `DATABASE_TEST_URL`) for each test, builds
`router(db.store().clone())` and sends requests straight to it with
`tower::ServiceExt::oneshot`. No port is bound. Response bodies are read with
`http-body-util` and checked as `serde_json` values or `txn_core` types.
