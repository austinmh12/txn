# Transaction App

A multi-user budgeting app: one shared Rust core, a Postgres-backed API server, and three
interfaces (terminal, desktop and web) that must behave the same. Users sign in to their own
app account; every row belongs to one user. User-facing behaviour is specified
in [README.md](README.md) under "Behaviour notes". Read the section you need there rather
than guessing.

## Crates

Each crate has its own `CLAUDE.md`. Read only the ones for the crates you are changing.

| Crate | What it is | Guide |
|---|---|---|
| `txn-core` | Domain model, all shared logic (forms, import, sorting, balances, messages, sign-in, settings), Postgres `Store`/`UserStore` (users, sessions, per-user data), JSON API types and request builders | [crates/txn-core/CLAUDE.md](crates/txn-core/CLAUDE.md) |
| `txn-server` | axum JSON API over `Store`, the only thing that talks to Postgres at runtime; per-user sessions (bearer token or cookie); also serves the built web app | [crates/txn-server/CLAUDE.md](crates/txn-server/CLAUDE.md) |
| `txn-tui` | Terminal UI (ratatui + crossterm) | [crates/txn-tui/CLAUDE.md](crates/txn-tui/CLAUDE.md) |
| `txn-desktop` | Desktop UI (gpui via `gpui-kit`) | [crates/txn-desktop/CLAUDE.md](crates/txn-desktop/CLAUDE.md) |
| `txn-web` | Browser UI (yew, wasm, built with trunk) that talks to `txn-server` | [crates/txn-web/CLAUDE.md](crates/txn-web/CLAUDE.md) |
| `txn-admin` | Admin CLI over `Store` (owner role): `migrate`, `add-user`, `set-password`, `remove-user`, `list-users`, `disable-2fa`, `gen-key`. Docker deploy lives in `docker/` | [crates/txn-admin/CLAUDE.md](crates/txn-admin/CLAUDE.md) |
| `txn-client` | Async HTTP client (reqwest, rustls) for the `txn-server` API, used by tui and desktop: `Client::sign_in`, one method per route, `ClientError` | [crates/txn-client/CLAUDE.md](crates/txn-client/CLAUDE.md) |

How they depend on each other:

```
txn-tui ─────┐
txn-desktop ─┴─► txn-client ──HTTP /api (bearer)──┐
txn-web ──────────────────────HTTP /api (cookie)───┼─► txn-server ─► txn-core "db" (Store) ─► Postgres
txn-admin ─► txn-core "db" (Store, owner role: migrate, users) ───────────────────────────────┘
every crate ─► txn-core pure logic (no "db" in txn-web: compiles to wasm)
```

Deployment (`docker/`, `docker-compose.yml`): Postgres with a limited `txn_app` role (no DDL)
used by the server, and the server image (also serves the web app). The admin runs
`txn-admin migrate` and `add-user` with the owner credentials; the server refuses to start
until the schema is up to date.

## Ground rules

- **Shared logic goes in `txn-core`.** Validation, form state, sorting, filtering, import,
  bulk matching, balance maths and every status message or confirmation text
  (`txn_core::messages`) live there, so all three UIs behave and read the same. The UI
  crates only handle input, drawing and calling the store or API.
- **Feature parity.** A user-facing feature normally touches core (`UserStore` method,
  `api` types and an `api::request` builder), a server route, `txn-client`, then each UI:
  tui, desktop and web. Update the
  README's "Behaviour notes" when behaviour changes.
- **Write tests first (TDD)**, and load the `rust-best-practices` skill before writing Rust.
- **Tests never use the `transactions` database** (it holds real data). DB tests use
  `txn_core::testing::TestDb`, which makes a throwaway `txn_test_*` database on the test
  server `postgres://postgres:postgres@localhost:5432/transactionsTest`
  (`testing::TEST_DATABASE_URL`). Any scratch or manual DB work uses that server too.
- **Never edit a migration once it has been applied.** sqlx checksums every migration
  file byte for byte (the server's startup check compares checksums too), so add a new
  `crates/txn-core/migrations/<timestamp>_name.sql` instead. The baseline is
  `20261211000000_baseline.sql`. Migrations hold no roles or grants: `txn_app` gets access
  through default privileges in `docker/postgres/app-role.sql`.
  `.gitattributes` forces `*.sql` to LF line endings because `core.autocrlf` once changed a
  file's checksum and broke startup.
- Money is `txn_core::Money` (whole cents, `i64`), never floats.
- **Everything is per user.** Data methods live on `UserStore` (`store.for_user(id)`), and
  composite foreign keys stop rows referencing another user's rows. Another user's id is
  `NotFound`.
- Names of accounts, categories and bills are unique per user **ignoring case**. Use
  `txn_core::names_match` or the helpers in `matching` rather than comparing with `==`.
- Built-in categories "Other" and "Start" (`OTHER_CATEGORY`, `START_CATEGORY`) are created
  for each new user by a trigger and protected by another; they can't be renamed or deleted
  (except when their user is deleted).

## Commands

```sh
cargo test                                   # core, server, client, admin, tui (default members)
cargo test -p txn-desktop                    # slow gpui build
cargo test -p txn-web                        # host tests of txn-web's state module
cargo clippy --all-targets -- -D warnings
cargo clippy -p txn-desktop --all-targets -- -D warnings
cargo clippy -p txn-web --target wasm32-unknown-unknown -- -D warnings
cargo fmt --all
cd crates/txn-web/e2e && npx playwright test # browser tests (see its README; builds and starts everything)

# local dev against the test server (never a real `transactions` database):
cargo run -p txn-admin -- --database-url postgres://postgres:postgres@localhost:5432/txn_dev migrate   # creates txn_dev
cargo run -p txn-admin -- --database-url postgres://postgres:postgres@localhost:5432/txn_dev add-user alice
DATABASE_URL=postgres://postgres:postgres@localhost:5432/txn_dev cargo run -p txn-server   # :3000
cargo run -p txn-tui                         # sign in to http://localhost:3000
cargo run -p txn-desktop
cd crates/txn-web && trunk serve             # dev: http://127.0.0.1:8080, proxies /api to :3000
```

`default-members` leaves out `txn-desktop` and `txn-web`, so a plain `cargo test` or
`cargo clippy` at the root doesn't check them. Run their commands too when you change them,
or when you change a core API they use.

## Workspace conventions

- Edition 2024, MSRV 1.94. Lints are set once in the root `Cargo.toml` and every crate
  opts in with `[lints] workspace = true`. `clippy::all` is deny, `pedantic` is warn, and
  `unwrap_used`/`expect_used` are warn (allowed in tests via `clippy.toml`). `missing_docs`
  is warn, so give every public item a doc comment and every module a `//!` header.
- Errors: `thiserror` for library error enums, `anyhow` only in binaries' `main`.
- Shared dependency versions live in `[workspace.dependencies]`. `txn-core` is listed there
  with `default-features = false`, so each crate enables `db` itself.
- No app reads a `.env`. Every UI opens on a sign-in page (`txn_core::signin::SignInForm`):
  terminal and desktop take the server URL, username and password and sign in with
  `txn_client::Client::sign_in`; the web (same origin) takes username and password. Sessions
  live in the `sessions` table (30 days idle). Users may turn on two-factor sign-in
  (`txn_core::two_factor`: authenticator codes + recovery codes, "Remember this device for 30
  days"). Only the server URL, the username and the remembered-device token
  (`two_factor::RememberedDevices`, per server + username; the web keeps it only as the
  `HttpOnly` `txn_device` cookie) are ever remembered on the device, never the password or the
  TOTP secret. The server encrypts TOTP secrets with `TXN_SECRET_KEY` (`txn-admin gen-key`). `txn-server` and `txn-admin` read their
  database URL from the real environment (`DATABASE_URL`, `TXN_ADMIN_DATABASE_URL`) or a flag.
- User settings (start page, sync minutes, theme, colours) are `txn_core::settings::UserSettings`,
  stored per user in the database and shared by every app. Import drafts stay on the
  device, kept per server + username.
- Platform: development happens on Windows (PowerShell). Per-user settings and import
  drafts go under the OS config directory (`dirs::config_dir()`).
