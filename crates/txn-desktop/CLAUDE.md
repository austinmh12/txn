# txn-desktop

Desktop interface built on gpui through **`gpui-kit` 0.11** (re-exports gpui and
gpui-component widgets: `Select`, `DataTable`, date picker, inputs, dialogs, theme). It
talks to Postgres directly through `txn_core::Store` (feature `db`). There is no `.env` or
`DATABASE_URL`: the window opens on a sign-in page and connects with `Store::sign_in`.

It isn't a default workspace member, so run `cargo test -p txn-desktop` and
`cargo clippy -p txn-desktop --all-targets -- -D warnings` explicitly. The build is slow.

## Architecture

```
main.rs: tokio runtime (2 workers), settings load
         gpui application → window → Shell (ui/shell.rs)

Shell: SignInView ──SignInRequested──► Store::sign_in on tokio ──JoinHandle──► gpui task
       ok → save remembered host/username → Backend + TxnApp (start page, status "Signed in…")
       TxnApp ──SignedOut(Settings)──► Shell → SignInView again ("Signed out")

page view ──emit PageEvent::Run(Command)──► TxnApp
TxnApp ──backend: cmd.execute(&store)──► tokio  ──JoinHandle──► gpui task
       ◄── Outcome ── outcome.message() (txn_core::messages), reload Snapshot, push to pages
```

- `ui/shell.rs`: `Shell` is the window's content. It owns the tokio `Handle` and the
  `Settings`, shows `SignInView` until sign-in succeeds, then swaps in a fresh `TxnApp`.
  Sign out (Settings page → `SignOutRequested` → `TxnApp` stops the auto-sync timer,
  calls `Backend::close` and emits `SignedOut` with the current settings) drops the
  `TxnApp`, which ends all its tasks.
- `backend.rs`: `Backend` bridges gpui's executor and tokio. DB futures are spawned on
  tokio, and the `JoinHandle` is awaited from a gpui task. Never `block_on` inside gpui.
- Pages hold plain state structs (from `txn-core` or this crate) and ask the root to change
  data **only** by emitting `ui::PageEvent` (`Run(Command)`, `Error`, `Notice`). The root
  runs the command, sets the status bar and reloads.
- Logic that needs no window lives outside `ui/` so it can be unit tested without gpui:
  `grid.rs`, `import_flow.rs`, `export_flow.rs`, `command.rs`, `settings.rs`,
  `import_draft.rs`, `dates.rs`.

## Files (`src/`)

| File | Purpose |
|---|---|
| `main.rs` | tokio runtime, settings load, opens the 1440×900 window on `Shell` |
| `backend.rs` | `Backend` (tokio handle + `Store`): `load`, `run`, `close` |
| `command.rs` | `Command` (DB mutations) with `Command::execute(store)`; `Outcome` with `message()` for the status bar |
| `grid.rs` | Window-independent table models (`Grid`) for the Accounts and Transactions pages |
| `import_flow.rs` | `ImportFlow`: all Import page state as plain Rust (file, CSV options, mapping, `ImportSession`) |
| `export_flow.rs` | Export transactions helpers: `date_text` (picker date → `ExportForm` box, blank = no limit) and `write_export` (writes `Export::csv`, returns the `transactions_exported` notice or a "Could not save" error) |
| `import_draft.rs` | `DraftStore`: `<config dir>/txn-desktop/import-draft.json`, `.bad` on corruption |
| `settings.rs` | `settings.toml` in `<config dir>/txn-desktop/` (theme, start page, sync minutes, colours, `remember_host`/`remember_username`; never the password). Lenient parser; remembered values are quoted with `\"`/`\\`/`\n` escapes |
| `dates.rs` | chrono ↔ jiff conversion (the gpui-component date picker uses `jiff`) |
| `sync_state.rs` | `SyncState`: one manual/auto Sync at a time, `Ticket`s so a stale reload never replaces newer data, which `Reason` (Startup/Command/Manual/Auto) reports what |
| `fixtures.rs` | Test builders |
| `ui/shell.rs` | `Shell`: sign-in page or `TxnApp`; runs `Store::sign_in`, saves remembered values, handles sign out |
| `ui/sign_in.rs` | `SignInView`: Server, Username, Password (masked), Remember me, Sign in (Enter too). Mirrors `txn_core::SignInForm`; emits `SignInRequested`; `failed(message)` re-enables it |
| `ui/app.rs` | `TxnApp` signed-in view: tabs (`Page` enum, 10 pages), status bar, runs commands, reloads |
| `ui/mod.rs` | `PageEvent`, `row_id` (unique per-row element ids such as `edit-bill-7`) |
| `ui/*_page.rs` | One view per page: summary, details, entry, lookahead (Days applies on Enter/blur; grid from `grid::lookahead_grid`), transactions, bills, categories, accounts, import (largest; also the Export transactions panel: cleanable From/Until date pickers feeding an `ExportForm`, "Export…" runs `ExportForm::export` on the Snapshot, errors go to `PageEvent::Error` with no dialog, otherwise `prompt_for_new_path` with `Export::file_name`), settings (also Sign out) |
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
- Save dialogs are tested with `cx.did_prompt_for_new_path()` and
  `cx.simulate_new_path_selection(..)` (see `import_page` tests `export_transactions`).
- File-based tests use `tempfile`. There are no database tests in this crate, so the
  successful sign-in path (`Shell::signed_in`) is only exercised by running the app.
