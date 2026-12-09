# txn-desktop

Desktop interface built on gpui through **`gpui-kit` 0.11** (re-exports gpui and
gpui-component widgets: `Select`, `DataTable`, date picker, inputs, dialogs, theme). It
talks to Postgres directly through `txn_core::Store` (feature `db`).

It isn't a default workspace member, so run `cargo test -p txn-desktop` and
`cargo clippy -p txn-desktop --all-targets -- -D warnings` explicitly. The build is slow.

## Architecture

```
main.rs: tokio runtime (2 workers) + Store::connect → Backend
         gpui application → window → TxnApp (ui/app.rs)

page view ──emit PageEvent::Run(Command)──► TxnApp
TxnApp ──backend: cmd.execute(&store)──► tokio  ──JoinHandle──► gpui task
       ◄── Outcome ── outcome.message() (txn_core::messages), reload Snapshot, push to pages
```

- `backend.rs`: `Backend` bridges gpui's executor and tokio. DB futures are spawned on
  tokio, and the `JoinHandle` is awaited from a gpui task. Never `block_on` inside gpui.
- Pages hold plain state structs (from `txn-core` or this crate) and ask the root to change
  data **only** by emitting `ui::PageEvent` (`Run(Command)`, `Error`, `Notice`). The root
  runs the command, sets the status bar and reloads.
- Logic that needs no window lives outside `ui/` so it can be unit tested without gpui:
  `grid.rs`, `import_flow.rs`, `command.rs`, `settings.rs`, `import_draft.rs`, `dates.rs`.

## Files (`src/`)

| File | Purpose |
|---|---|
| `main.rs` | Env, tokio runtime, `Store::connect`, settings load, opens the 1440×900 window |
| `backend.rs` | `Backend` (tokio handle + `Store`) |
| `command.rs` | `Command` (DB mutations) with `Command::execute(store)`; `Outcome` with `message()` for the status bar |
| `grid.rs` | Window-independent table models (`Grid`) for the Accounts and Transactions pages |
| `import_flow.rs` | `ImportFlow`: all Import page state as plain Rust (file, CSV options, mapping, `ImportSession`) |
| `import_draft.rs` | `DraftStore`: `<config dir>/txn-desktop/import-draft.json`, `.bad` on corruption |
| `settings.rs` | `settings.toml` in `<config dir>/txn-desktop/` (theme, start page, colours). Lenient parser |
| `dates.rs` | chrono ↔ jiff conversion (the gpui-component date picker uses `jiff`) |
| `sync_state.rs` | `SyncState`: one manual/auto Sync at a time, `Ticket`s so a stale reload never replaces newer data, which `Reason` (Startup/Command/Manual/Auto) reports what |
| `fixtures.rs` | Test builders |
| `ui/app.rs` | `TxnApp` root view: tabs (`Page` enum, 10 pages), status bar, runs commands, reloads |
| `ui/mod.rs` | `PageEvent`, `row_id` (unique per-row element ids such as `edit-bill-7`) |
| `ui/*_page.rs` | One view per page: summary, details, entry, lookahead (Days applies on Enter/blur; grid from `grid::lookahead_grid`), transactions, bills, categories, accounts, import (largest), settings |
| `ui/transaction_form.rs` | The New Transaction form, shared by Entry and the Transactions edit dialog. Mirrors `txn_core::EntryForm` into inputs |
| `ui/table.rs` | `DataTable` delegate that draws a `Grid` (sheet styling, sortable headers, Edit/Delete) |
| `ui/style.rs` | Spreadsheet-like styling helpers (header cells, borders, money cells) for light and dark |
| `ui/palette.rs` | User `Palette` as gpui colours, stored in a gpui `Global`. Pure functions plus thin `App` helpers |
| `ui/name_input.rs` | Text input with autocomplete for account and category names |
| `ui/countdown.rs` | `repeat_every(period, …) -> Task`: the auto-sync timer; replacing the stored `Task` restarts it |
| `ui/month_picker.rs` | ◀ Month Year ▶ / "This month", shared by Summary and Details |
| `ui/choice.rs` | Item types for `Select` dropdowns |

## Conventions

- Field state lives in core form structs. Views only mirror them into gpui-component inputs
  and send edits back, so validation is identical to the other UIs.
- Colours go through `ui::style` and `ui::palette`, never hard-coded at call sites. Money
  and balance cells use the user's Good, Neutral and Bad colours, with text contrast
  picked automatically.
- Repeated per-row controls need unique ids from `ui::row_id`.
- A page's `set_data` runs on every reload, including auto sync. It may replace data and
  suggestion lists but must never rewrite inputs the user is editing, close dialogs or
  reset sorts, filters or the chosen month.

## Tests

- Plain unit tests cover the window-free modules.
- View tests use `#[gpui_kit::test]` with `TestAppContext`/`VisualTestContext`
  (dev-dependency `gpui-kit` feature `test-support`). See the `Harness`/`mount` helpers in
  `ui/transaction_form.rs` for the pattern.
- File-based tests use `tempfile`. There are no database tests in this crate.
