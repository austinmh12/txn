# txn-tui

Terminal interface built with ratatui 0.30 and crossterm. It talks to Postgres directly
through `txn_core::Store` (feature `db`). There is no `.env`/`DATABASE_URL`: the app opens
on a sign-in screen and connects with `Store::sign_in`.

## Architecture: pure key handling, commands executed outside

```
sign in:       draw(ui::signin::render(&screen)) → key → screen.handle_key(&key) -> Option<SignInAction>
               Submit(creds) → draw ("Signing in…") → Store::sign_in(&creds) → Err → screen.failed(&err)
               Ok → save Remember me (settings.toml) → build App (.with_session) → main loop
main.rs loop:  draw(ui::render(&app))  →  key  →  app.handle_key(key) -> Option<Command>
               → command::execute(&store, &command).await -> Result<Completion, StoreError>
               → app.complete(&command, result)   (sets status, reloads the Snapshot, …)
```

- **State never touches the store.** Pages handle keys and return a `Reaction`
  (`reaction.rs`): `Ignored`, `Handled`, `Run(Command)`, `Confirm{message, command}`,
  `Error`, `Notice`, `Cancel` or `SetStartPage`. `App` turns a `Reaction` into a `Command`
  or a y/N confirmation.
- **Rendering never changes state.** Everything under `ui/` takes `&App`.
- `Command::Quit` and `Command::SignOut` are handled by the loop, not `execute`. Sign out
  (Settings page, `s`) makes `run` return `Exit::SignOut`; `main` closes the store and shows
  `SignInScreen::signed_out` (pre-filled from remembered values, says `SIGNED_OUT`).
  Settings changed while signed in carry over to the next sign-in.
- That split lets almost every behaviour be unit tested by sending `KeyEvent`s to `App`
  or to a page and checking the state or the returned `Command`.

## Files (`src/`)

| File | Purpose |
|---|---|
| `main.rs` | Loads settings, runs the sign-in screen, connects, saves Remember me, builds the `App` (settings, import draft, session), runs the event loop; loops back to sign-in after Sign out |
| `signin.rs` | `SignInScreen` (wraps `txn_core::SignInForm` + `SignInFocus`, invalid field, status) and `SignInAction` (`Submit(Credentials)`, `Quit`); pure key handling |
| `app.rs` | `App` (all page states + `Snapshot` + status + pending `Confirm`), the `Page` enum (Summary, Details, Entry, Lookahead, Bills, Categories, Accounts, Transactions, Import, Settings), global key routing, `complete` |
| `command.rs` | `Command` (Reload, Create/Update/Delete…, Merge/Rename accounts, ResetAll, Quit, SignOut), `execute`, `Outcome`, `Completion`. Status text comes from `txn_core::messages` |
| `reaction.rs` | `Reaction` and `Confirm` |
| `pages/` | Per-page state and key handling: `summary`, `details`, `lookahead` (Days input, always active for digits), `bills`, `categories`, `accounts`, `transactions`, `import` (the largest), `settings`, plus `month_picker`, `rename` (the regex description rename dialog shared by Transactions and Import) and `export` (the Import page's Export transactions dialog, Ctrl+E: From/Until/File boxes over `txn_core::export::ExportForm`; writes the file directly like Save copy, path follows `DateRange::file_name` until typed into). `pages/mod.rs` has `ListFilter` (`/` filter) and `move_selection` |
| `editor.rs` | `EntryEditor` (Entry page and Transactions edit dialog) and `BillEditor`, which wrap `txn_core::EntryForm`/`BillForm` behind the `FormEditor` trait |
| `fields.rs` | Name autocomplete for category and account fields |
| `text.rs` | Text and date input editing (cursor stays at the end; Backspace; Ctrl+U clears) |
| `prompt.rs` | One-line name prompt (add or rename a category, rename an account) |
| `settings.rs` | `settings.toml` (`start_page`, `sync_minutes`, `remember_host`, `remember_username`; never a password) in `<config dir>/txn-tui/`. Lenient `key = "value"` parser. `Settings` is `Clone`, not `Copy` |
| `autosync.rs` | `SyncTimer`: pure auto-sync scheduling (takes `now: Instant`); `main.rs` polls with `timer.wait(now)` and runs `Command::Reload` when due |
| `draft.rs` | Import draft persistence: `<config dir>/txn-tui/import-draft.json`; an unreadable file is moved to `.bad` |
| `ui/` | ratatui drawing, one file per page plus `form.rs` (transaction and bill forms) and `signin.rs` (the sign-in screen, takes `&SignInScreen`). `ui/mod.rs` has the shared layout, tabs, status line and dialogs |
| `test_support.rs` | Unit-test fixtures: `key`/`ch`/`ctrl`/`alt` key events, `today`, sample `data()` snapshot |

## Conventions

- Key bindings are listed in the README's Behaviour notes (e.g. `/` filter, `R` rename,
  Ctrl+B apply to matching, Ctrl+L clear, F1–F10 / Alt+1–9, Alt+0 pages). Keep the README in step
  when you add one.
- Typing a printable character into a focused text field must win over single-letter
  shortcuts. Use `text::is_plain` and check whether a field is being edited before you
  treat a letter as a command.
- Destructive actions go through `Reaction::Confirm`. Delete-all needs `DELETE` typed out.
- Theme and colours are desktop and web only. The TUI settings page has the start page,
  Sync every N minutes, Delete all data and Sign out (`s`, or Enter on the item).
- F12 (`app::SYNC_KEY`) is checked before dialogs and pages and returns `Command::Sync`
  (reports `txn_core::sync::SYNCED`). `Command::Reload` is the silent version used at
  launch and for auto sync. A reload only calls `set_data`, which must never close forms
  or dialogs, only clamp selections.

## Tests

`cargo test -p txn-tui` (also part of the root `cargo test`). These are unit tests only,
with no database. File-based tests (settings, drafts) use `tempfile`.
