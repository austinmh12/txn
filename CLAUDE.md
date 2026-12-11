# Transaction App

A personal budgeting app: one shared Rust core with Postgres storage, and three interfaces
(terminal, desktop and web) that must behave the same. User-facing behaviour is specified
in [README.md](README.md) under "Behaviour notes". Read the section you need there rather
than guessing.

## Crates

Each crate has its own `CLAUDE.md`. Read only the ones for the crates you are changing.

| Crate | What it is | Guide |
|---|---|---|
| `txn-core` | Domain model, all shared logic (forms, import, sorting, balances, messages), Postgres `Store`, JSON API types | [crates/txn-core/CLAUDE.md](crates/txn-core/CLAUDE.md) |
| `txn-server` | axum JSON API over `Store`, used only by the web UI; also serves the built web app | [crates/txn-server/CLAUDE.md](crates/txn-server/CLAUDE.md) |
| `txn-tui` | Terminal UI (ratatui + crossterm) | [crates/txn-tui/CLAUDE.md](crates/txn-tui/CLAUDE.md) |
| `txn-desktop` | Desktop UI (gpui via `gpui-kit`) | [crates/txn-desktop/CLAUDE.md](crates/txn-desktop/CLAUDE.md) |
| `txn-web` | Browser UI (yew, wasm, built with trunk) that talks to `txn-server` | [crates/txn-web/CLAUDE.md](crates/txn-web/CLAUDE.md) |

How they depend on each other:

```
txn-tui ─────┐
txn-desktop ─┼─► txn-core (feature "db": sqlx Store) ──► Postgres
txn-server ──┘
txn-web ──HTTP /api──► txn-server
txn-web ─────────────► txn-core (no "db": compiles to wasm)
```

## Ground rules

- **Shared logic goes in `txn-core`.** Validation, form state, sorting, filtering, import,
  bulk matching, balance maths and every status message or confirmation text
  (`txn_core::messages`) live there, so all three UIs behave and read the same. The UI
  crates only handle input, drawing and calling the store or API.
- **Feature parity.** A user-facing feature normally touches core, then each UI: tui,
  desktop and web (web through a server route plus `txn_core::api` types). Update the
  README's "Behaviour notes" when behaviour changes.
- **Write tests first (TDD)**, and load the `rust-best-practices` skill before writing Rust.
- **Tests never use the `transactions` database** (it holds real data). DB tests use
  `txn_core::testing::TestDb`, which makes a throwaway `txn_test_*` database on the test
  server `postgres://postgres:postgres@localhost:5432/transactionsTest`
  (`testing::TEST_DATABASE_URL`). Any scratch or manual DB work uses that server too.
- **Never edit a migration once it has been applied.** sqlx checksums every migration
  file byte for byte, so add a new `crates/txn-core/migrations/<timestamp>_name.sql` instead.
  `.gitattributes` forces `*.sql` to LF line endings because `core.autocrlf` once changed a
  file's checksum and broke startup.
- Money is `txn_core::Money` (whole cents, `i64`), never floats.
- Names of accounts, categories and bills are unique **ignoring case**. Use
  `txn_core::names_match` or the helpers in `matching` rather than comparing with `==`.
- Built-in categories "Other" and "Start" (`OTHER_CATEGORY`, `START_CATEGORY`) are
  protected by a DB trigger and can't be renamed or deleted.

## Commands

```sh
cargo test                                   # core, server, tui (the default members)
cargo test -p txn-desktop                    # slow gpui build
cargo test -p txn-web                        # host tests of txn-web's state module
cargo clippy --all-targets -- -D warnings
cargo clippy -p txn-desktop --all-targets -- -D warnings
cargo clippy -p txn-web --target wasm32-unknown-unknown -- -D warnings
cargo fmt --all

cargo run -p txn-tui
cargo run -p txn-desktop
cargo run -p txn-server                      # http://127.0.0.1:3000 (after `trunk build`)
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
- There is no `.env`. Every UI opens on a sign-in page (`txn_core::signin::SignInForm`);
  `Store::sign_in` connects to `postgres://user:pass@host:5432/transactions`, creating the
  database if missing and running migrations. The web UI signs in through
  `POST /api/session` (per-browser session cookie on `txn-server`). Only the server
  address and username are ever remembered, never the password.
- Platform: development happens on Windows (PowerShell). Per-user settings and import
  drafts go under the OS config directory (`dirs::config_dir()`).
