# txn-core

The domain model and every piece of logic shared by the three interfaces, plus Postgres
storage. If two UIs need the same behaviour, it belongs here. Start with `src/lib.rs`: its
module list and re-exports are the public API.

## Features

| Feature | Enables | Used by |
|---|---|---|
| `db` (default) | `store` module, sqlx + tokio | tui, desktop, server |
| `testing` | `testing::TestDb` (implies `db`) | dev-dependency of core and server |
| *(none)* | pure logic, no native deps, compiles to `wasm32-unknown-unknown` | web |

Anything outside `store`/`testing` must compile without `db`, so keep sqlx and tokio out
of the other modules. Check with
`cargo clippy -p txn-web --target wasm32-unknown-unknown`.

## Modules (`src/`)

| Module | Purpose |
|---|---|
| `model` | `Category`, `Account`, `Bill`, `Transaction`, their `*Id` newtypes, `TransactionDraft`/`BillDraft` (names, not ids), `ValidationError`, `OTHER_CATEGORY`/`START_CATEGORY`, `names_match` |
| `money` | `Money` (exact cents, `i64`), parsing of user input with 2-decimal rounding, `Tone` (up/down/flat colouring) |
| `forms` | `EntryForm`/`BillForm`: editable text state behind the Entry, Bills and edit dialogs; Save rules (`EntrySave`, `FormError`), bill auto-fill on memo, `BalanceCheck` |
| `schedule` | Repeating entries (every N days/weeks/months/years, until a date; at most 1,000) |
| `matching` | Case-insensitive `find_by_name`, autocomplete (`complete`, `completions`, `suggest`), list filters |
| `table` | Sorting and regex/text filtering for the transactions and bills tables (`TransactionView`, `BillView`, `TextSearch`) |
| `accounts` | Track/Untrack all (`TrackAll`), merging an account into another (`AccountMerge`), regex bulk rename (`RenameAccounts`) |
| `balances` | Per-day running balances (`BalanceSheet`) for the Accounts page |
| `lookahead` | Lookahead page: `Lookahead::build(accounts, txns, today, days)`, tracked accounts × days from today through today + days; `parse_days`, `DEFAULT_DAYS` (14), `MAX_DAYS` (365) |
| `summary` | `Month`, start and end balances per tracked account (`MonthSummary`), month picker helpers |
| `chart` | Summary chart: which accounts are plotted (max `MAX_SERIES` = 8), stable colour slots, y axis and labels |
| `details` | Details page: money moved per category split into Income, Debit and Transfers for a month, year to date, all time and Jan–Dec |
| `snapshot` | `Snapshot`: everything a UI loads at once, plus Entry-page views (today, upcoming, totals) and `CategoryUsage` |
| `signin` | Sign-in page: `SignInForm` (server, username, password, remember; `submit` → `Credentials`, `SignInError`), `SignInFocus` tab order, `Credentials::connection_string` (port `PORT` 5432, database `DATABASE_NAME` "transactions", percent-encoded login), `Remembered` (server + username only) |
| `messages` | **All** user-facing status lines and confirmation prompts. UIs never write their own wording |
| `sync` | Sync action + auto-sync interval: `SYNCED` and `interval_set(n)` messages, `parse_minutes` (1–60), `minutes_or_default` (60), `interval` → `Duration` |
| `dates` | `parse_date` / `format_date` for user-typed dates |
| `colors` | User colour `Palette` (accent, good, neutral, bad) as `#rrggbb`; each UI maps it to its own types |
| `import` | CSV import pipeline (the largest module, see below) |
| `export` | Import page's Export transactions: `ExportForm` (From/Until text, blank = no limit) → `DateRange` → `Export { csv, count, file_name }` in the import's columns, oldest first; `ExportError` (`BadDate`, `Reversed`, `Empty`) |
| `bulk` | Matching transactions by description (ignoring case and spaces; "PayPal" also needs the same amount, `MATCH_AMOUNT_TOO`), `BulkEdit`, `UpdateWithMatching`, regex description renames |
| `api` | JSON request and response bodies shared by `txn-server` and `txn-web`. The module docs list every route |
| `store` | `Store` (feature `db`) |
| `testing` | `TestDb` (feature `testing`) |

### Import pipeline (`import.rs`)

1. `read_csv(bytes, CsvOptions)` gives a `CsvTable` (header on/off, skip rows, real line numbers kept).
2. A `ColumnMap` from file columns to `Field`s (Date, Description and Amount required;
   Category, From and To optional). `CsvTable::detect_columns` fills it in from header names.
3. `CsvTable::session` gives an `ImportSession` holding good `ImportRow`s and `BadRow`s
   (the user fixes or removes these).
4. The default account fills one side of each row by amount sign. The session asks
   about every other missing account, or the user can skip it and use the description
   instead. One answer applies to every row with a matching description (via `bulk`).
   A row may never end up with the same From and To.
5. `ImportSession::plan` gives an `ImportBatch`, dropping rows that duplicate an existing
   transaction. It refuses while bad rows or missing accounts remain.

`ImportDraft` is the JSON form of an unfinished import. Each UI stores it (desktop and tui
on disk, web in browser storage). `ImportSession::to_csv` writes a "Save copy".

## Store (`src/store/`)

- `mod.rs`: `Store` is a cheap-to-clone `PgPool` wrapper. `Store::sign_in(&Credentials)` /
  `Store::connect_or_create(url)` create the database if missing, run migrations and sort
  failures into `ConnectError` (`BadLogin`, `Unreachable`, `CreateDatabase`, `Store`), whose
  messages are shown on the sign-in page. `Store::close` signs out.
  There is one async method per operation (categories, accounts, bills, transactions,
  `snapshot`, `import_transactions`, `create_transactions`, `bulk_edit`,
  `update_transaction_with_matching`, `merge_accounts`, `rename_accounts`, `reset_all`).
  Operations that change several rows run in a single DB transaction.
- Drafts carry account and category **names**. The store resolves them ignoring case and
  creates any that don't exist yet. A blank category becomes "Other".
- `rows.rs`: flat `sqlx::FromRow` rows and their conversion into model types.
- `error.rs`: `StoreError` (`Validation`, `NotFound`, `Duplicate`, `ProtectedCategory`,
  `Migration`, `Database`). The server maps these to HTTP statuses.
- Queries use runtime `sqlx::query_as` (no compile-time `query!` macros, so no
  database is needed at build time). Migrations are embedded with `sqlx::migrate!`,
  so changing a migration needs a rebuild.

## Schema (`migrations/`)

- `categories(id, name, is_protected)`: unique `lower(name)`. A trigger blocks updating
  or deleting protected rows ("Other", "Start").
- `accounts(id, name, tracked)`: unique `lower(name)`. Untracked accounts (payees,
  opening balances) are left out of balance totals.
- `bills(id, memo, amount_cents, category_id, from_account_id?, to_account_id?)`: unique
  `lower(memo)`.
- `transactions(id, date, memo, amount_cents > 0, category_id, from_account_id,
  to_account_id)`, with a check that from ≠ to.

Amounts are always positive. Direction comes from From → To. A tracked account's balance
is money in minus money out.

**Never modify an applied migration.** Add a new timestamped file instead (see the root
CLAUDE.md).

## Tests

- Unit tests sit next to the code in `#[cfg(test)] mod tests`, often with a nested module
  per function under test.
- `tests/store.rs`: integration tests against a real Postgres through `TestDb::new().await`,
  one fresh migrated database per test on the test server (`testing::TEST_DATABASE_URL`,
  `postgres://postgres:postgres@localhost:5432/transactionsTest`).
- `tests/connect.rs`: signing in (`connect_or_create`) — creating a missing database
  (`testing::MissingDb`), wrong password, unreachable host.
- Test helpers are allowed to use `unwrap`/`expect`/`panic` (`clippy.toml`).
