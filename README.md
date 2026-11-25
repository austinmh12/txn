# Transaction App

A transaction budgeting app with one shared core and three interfaces: terminal, desktop and web.

| Crate | What it is |
|---|---|
| `crates/txn-core` | Domain model, shared form/sort/balance logic, Postgres store (sqlx, feature `db`) |
| `crates/txn-tui` | Terminal UI (ratatui) |
| `crates/txn-desktop` | Desktop UI (gpui + gpui-kit) |
| `crates/txn-server` | JSON API for the web UI (axum) |
| `crates/txn-web` | Web UI (yew, built with trunk) |

## Setup

Put the database URL in `.env` at the repo root (migrations run automatically on connect):

```
DATABASE_URL=postgres://postgres:postgres@localhost:5432/transactions
```

## Run

```sh
cargo run -p txn-tui                 # terminal
cargo run -p txn-desktop             # desktop
cd crates/txn-web && trunk build     # web: build once…
cargo run -p txn-server              # …then open http://127.0.0.1:3000
# web dev mode: run txn-server, then `trunk serve` in crates/txn-web → http://127.0.0.1:8080
```

## Test and lint

DB tests create throwaway databases from `DATABASE_URL`, so export it first.

```sh
cargo test                            # core, server, tui (default members)
cargo test -p txn-desktop
cargo test -p txn-web
cargo clippy --all-targets -- -D warnings
cargo clippy -p txn-web --target wasm32-unknown-unknown -- -D warnings
```

## Behaviour notes

- Save needs a positive amount and both From and To. Unknown account names are created on save, matched ignoring case.
- Typing a memo that matches a bill fills in the bill's amount, category and accounts.
- "Other" is built in and can't be renamed or deleted. Deleting a category moves its transactions and bills to "Other".
- Accounts marked untracked (e.g. payees) are left out of the balance totals.
