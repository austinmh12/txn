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

Put the database URLs in `.env` at the repo root (migrations run automatically on connect):

```
DATABASE_URL=postgres://postgres:postgres@localhost:5432/transactions
DATABASE_TEST_URL=postgres://postgres:postgres@localhost:5432/transactionsTest
```

`DATABASE_URL` holds your real data. Tests only use `DATABASE_TEST_URL`.

## Run

```sh
cargo run -p txn-tui                 # terminal
cargo run -p txn-desktop             # desktop
cd crates/txn-web && trunk build     # web: build once…
cargo run -p txn-server              # …then open http://127.0.0.1:3000
# web dev mode: run txn-server, then `trunk serve` in crates/txn-web → http://127.0.0.1:8080
```

## Test and lint

DB tests create a throwaway `txn_test_*` database per test on the `DATABASE_TEST_URL`
server (`txn_core::testing::TestDb`) and drop it afterwards. They never touch `DATABASE_URL`, and
refuse to run if both URLs name the same database.

```sh
cargo test                            # core, server, tui (default members)
cargo test -p txn-desktop
cargo test -p txn-web
cargo clippy --all-targets -- -D warnings
cargo clippy -p txn-web --target wasm32-unknown-unknown -- -D warnings
```

## Behaviour notes

- Save needs a positive amount and both From and To. Unknown account and category names are created on save, matched ignoring case. A blank category saves as "Other".
- Typing a memo that matches a bill fills in the bill's amount, category and accounts.
- "Other" is built in and can't be renamed or deleted. Deleting a category moves its transactions and bills to "Other".
- Accounts marked untracked (e.g. payees) are left out of the balance totals.
- Every interface opens on the Summary page: each tracked account's balance at the start of the chosen month (end of the previous day) and at the end of its last day. End balances are green when up, red when down and yellow when unchanged. Future months include scheduled transactions. Pick the month with ◀/▶, the month/year picker or "This month" (terminal: ←→ month, `[`/`]` year, `t` this month, `g` type a month).
- The Details page totals money moved per category for the chosen month, its year to date (Jan 1 through the end of that month) and all time — both up to today, leaving out future-dated transactions —, with a bar for each category's share of the month's section total, plus a Jan–Dec grid for that year with larger months shaded deeper. **Income** is money moving from an untracked account into a tracked one, **Transfers** move between two tracked accounts (car loan, credit card payments), and everything else is **Debit**. Categories are alphabetical; a section lists every category that has ever had a transaction of that kind. Terminal: Tab or `v` switches between the month and year tables, ↑↓ scroll.
- The Import page reads a CSV file (desktop/web: file dialog; terminal: type the path and press Enter). Date, Description (or Memo) and Amount columns are required; Category, From and To are optional; other columns are ignored. Dates are `M/D/YYYY` or `YYYY-MM-DD`; amounts may use `$`, commas, a minus sign or `(parentheses)`. Any unreadable row blocks the import and every problem row is listed. The default account fills the From side of negative amounts and the To side of positive ones; for any other blank account you type one, Skip (use the row's description) or Skip all. An answer also fills the same side of every other row with the same description (ignoring case and spaces) that has no answer yet; blank descriptions are never matched, and descriptions containing "PayPal" (debits and transfers to PayPal) only match rows with the same amount too (`MATCH_AMOUNT_TOO` in `txn-core/src/import.rs`). Accounts created from descriptions start untracked; other new accounts and categories are created as usual. Rows identical to an existing transaction (date, description, amount, From and To) are skipped, and the whole import is saved in one database transaction. Terminal keys: Tab move · Enter load/use/import · Ctrl+K skip · Ctrl+A skip all · Ctrl+S import · Esc close file.
- The Summary chart plots daily balances of up to 8 accounts on one dollar axis. It starts with the 8 largest; toggle accounts with the swatch/checkbox beside each row (terminal: ↑↓ pick, Space toggle, `a` back to the largest). An account keeps its colour while it stays charted.
