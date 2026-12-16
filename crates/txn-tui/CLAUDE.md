# txn-tui

Terminal interface built with ratatui 0.30 and crossterm. It is an HTTP client of
`txn-server` through `txn_client::Client` (no database access, no `db` feature, no sqlx).
There is no `.env`: the app opens on a sign-in screen (Server URL, Username, Password,
Remember me) and signs in with `Client::sign_in`.

## Architecture: pure key handling, commands executed outside

```
sign in:       draw(ui::signin::render(&screen)) → key → screen.handle_key(&key) -> Option<SignInAction>
               Submit{server, credentials} → draw ("Signing in…") → Client::sign_in → Err → screen.failed(&ClientError)
               Ok → save Remember me (settings.toml) → client.settings() → build App
               (.with_settings(UserSettings) .with_import_drafts(DraftStore::for_user) .with_session) → Reload → main loop
main.rs loop:  draw(ui::render(&app))  →  key  →  app.handle_key(key) -> Option<Command>
               → command::execute(&client, &command).await -> Result<Completion, ClientError>
               → Unauthorized? → Exit::SessionEnded (sign-in screen saying NOT_SIGNED_IN)
               → else app.complete(&command, result.map_err(to_string))   (status, Snapshot, …)
```

- **State never touches the store.** Pages handle keys and return a `Reaction`
  (`reaction.rs`): `Ignored`, `Handled`, `Run(Command)`, `Confirm{message, command}`,
  `Error`, `Notice`, `Cancel` or `SetStartPage`. `App` turns a `Reaction` into a `Command`
  or a y/N confirmation.
- **Rendering never changes state.** Everything under `ui/` takes `&App`.
- `Command::Quit` and `Command::SignOut` are handled by the loop, not `execute`. Sign out
  (Settings page, `s`) makes `run` return `Exit::SignOut`; `main` calls `client.sign_out()`
  and shows `SignInScreen::signed_out` (pre-filled from remembered values, says `SIGNED_OUT`).
  Quit also ends the session (best effort, 3 s timeout).
- `ClientError::Unauthorized` from **any** command, the settings load or a reload means the
  session is gone: `Exit::SessionEnded` → `SignInScreen::session_ended` (server and username
  pre-filled, says `NOT_SIGNED_IN`). `BadLogin` (wrong current password) is just a status error.
- User settings live on the server (`UserSettings`, shared with desktop/web). The Settings
  page returns `Reaction::SetStartPage`/`SetPieSlices`; `App` turns them into
  `Command::SaveSettings { settings, change }` with the **whole** `UserSettings` (theme and
  colours kept). `App::preferences` changes only when the save succeeds (`complete`).
  `Page` ↔ `txn_core::StartPage` via `From` in `app.rs`.
- `Completion::data` is `Option<Snapshot>`: `SaveSettings` and `ChangePassword` don't reload.
- That split lets almost every behaviour be unit tested by sending `KeyEvent`s to `App`
  or to a page and checking the state or the returned `Command`.

## Files (`src/`)

| File | Purpose |
|---|---|
| `main.rs` | Loads `settings.toml`, runs the sign-in screen, signs in, saves Remember me, loads `UserSettings`, builds the `App` (settings, per-user import draft, session), runs the event loop; loops back to sign-in after Sign out or an ended session |
| `signin.rs` | `SignInScreen` (wraps `txn_core::SignInForm` + `SignInFocus`, invalid `SignInField`, status; `new`, `signed_out`, `session_ended`, `failed(&ClientError)`: `BadLogin` → cursor in Password, `Unreachable` → Server marked) and `SignInAction` (`Submit { server: ServerUrl, credentials }`, `Quit`); pure key handling |
| `app.rs` | `App` (all page states + `Snapshot` + status + pending `Confirm`), the `Page` enum (Summary, Details, Entry, Lookahead, Repeats, Categories, Accounts, Transactions, Import, Settings), global key routing, `complete` |
| `command.rs` | `Command` (Reload, Create/Update/Delete…, Merge/Rename accounts, ResetAll, SaveSettings, ChangePassword(`PasswordChange`, Debug hides it), Quit, SignOut), `SettingChange`, `execute` over `txn_client::Client`, `Outcome` (`BackedUp(Box<Backup>)`, `Restored { created_on, counts, settings }`), `Completion`, `error_text` (a `BadLogin` from ResetAll/Restore is `messages::WRONG_PASSWORD`, any other error its own text, 429 included).  Status text comes from `txn_core::messages` |
| `reaction.rs` | `Reaction` and `Confirm` |
| `pages/` | Per-page state and key handling: `summary`, `details` (`DetailsTable` Month/Year via Tab/`v`, and `txn_core::details::DetailsView` Category/Account rows via `a`; the view lives only in page state, survives syncs and month changes, and is passed to `Snapshot::details`; `s` toggles `RowScope` Active/All (also page state; both tables list `Details::rows(section, scope, categories, accounts)`, `row_count` uses the same rows; the header line shows `s: <RowScope::toggle_label(view)> [ ]/[x]`); `ui/details.rs` heads the first column with `view.label()` and sections with `Details::heading`. The Month table also draws each non-empty section's `Section::pie(limit)` (three rings; `limit` is the user's `pie_slices` setting, the rest is one "Everything else" slice/legend entry coloured `REST_COLOR_DARK` via `slice_color`) on a ratatui `Canvas` with the Braille marker: every dot is hit-tested with `Pie::slice_at` (pie twice as many cells wide as tall so it is round) and painted in `series_color(slot)` (dots are grouped by `(slot, rest)`), with a legend (`Pie::legend`, `format_share`) and a ring key. Pies sit beside the table at width >= 110, below it when the terminal is tall enough, otherwise are left out; the Year table has none), `lookahead` (Days input, always active for digits), `repeats` (the Repeats table with its `RepeatView` sort, ←/→ header cursor and selection; `e`/Enter opens a `RepeatEditor`, `d`/Delete confirms with `messages::confirm_delete_repeat` and `Snapshot::repeat_upcoming`; there is no `n`, new repeats come from the Entry page's Repeat field), `categories`, `accounts` (`c` opens the `reconcile` dialog, below), `transactions`, `import` (the largest), `settings` (incl. `PasswordDialog`: Current/New/Confirm, masked, `validate_new_password`, Debug hides the text), plus `reconcile` (`ReconcileDialog`, the Accounts page's Reconcile dialog), `month_picker`, `rename` (the regex description rename dialog shared by Transactions and Import) `backup` (Settings dialogs: `Password`, `PathPrompt`, `RestoreDialog`, `DeleteDialog`), `undo` (`UndoDialog`, the Settings Undo… list), and `export` (the Import page's Export transactions dialog, Ctrl+E: From/Until/File boxes over `txn_core::export::ExportForm`; writes the file directly like Save copy, path follows `DateRange::file_name` until typed into). `pages/mod.rs` has `ListFilter` (`/` filter) and `move_selection` |
| `editor.rs` | `EntryEditor` (Entry page and Transactions edit dialog; `part_of_repeat` adds the "Part of the repeat …" note under Date for an occurrence), and `RepeatEditor` (Repeats page → Edit; the Repeat field is the unit Day..Year, no Never; no date, the start is fixed), which wrap `txn_core::EntryForm`/`RepeatForm` behind the `FormEditor` trait. `FormEditor::note_after` takes the app's `today` (the repeat note); `render_form` takes it too |
| `fields.rs` | Name autocomplete for category and account fields |
| `text.rs` | Text and date input editing (cursor stays at the end; Backspace; Ctrl+U clears) |
| `prompt.rs` | One-line name prompt (add or rename a category, rename an account) |
| `settings.rs` | Device-only `settings.toml` in `<config dir>/txn-tui/`: just `remember_server` / `remember_username` (the old `remember_host` is read as a fallback; old `start_page`/`sync_minutes` keys are ignored; never a password). Lenient `key = "value"` parser |
| `draft.rs` | Import draft persistence, one file per server + username: `DraftStore::for_user(dir, &ServerUrl, username)` → `<config dir>/txn-tui/import-draft-<host>-<user>-<fnv1a hash>.json` (username lower-cased; the FNV-1a hash is stable across Rust versions, don't change it); an unreadable file is moved to `.json.bad`. `DraftStore::new(dir)` (plain `import-draft.json`) is test-only |
| `ui/` | ratatui drawing, one file per page plus `form.rs` (transaction and repeat forms) and `signin.rs` (the sign-in screen, takes `&SignInScreen`). `ui/mod.rs` has the shared layout, tabs, status line and dialogs |
| `test_support.rs` | Unit-test fixtures: `key`/`ch`/`ctrl`/`alt` key events, `today`, sample `data()` snapshot |

## Conventions

- Reconcile (Accounts page, `c`; state and rules are `txn_core::reconcile`, `pages/reconcile.rs` is key
  handling only, `ui/accounts.rs` draws it). Step 1: Account (autocomplete over tracked accounts),
  Statement date (`DateInput`), Statement balance; Tab/Shift-Tab move, Enter on Balance or Ctrl+S
  continues (`ReconcileFormError` text goes to the status line), Esc closes. Step 2: ↑↓/PgUp/PgDn/Home/End
  move, Space ticks, `a` tick all, `A` untick all, Enter/Tab focus the Finish control, Enter/Space
  there or Ctrl+S from anywhere finishes only when `can_finish` (else the status shows
  `finish_hint`), Esc goes back to step 1 without saving. Finish returns `Command::Reconcile {
  account, request }` (status `messages::reconciled` via `Outcome::Reconciled`; the dialog closes on
  success and stays open on an error). `App::set_data` calls `AccountsPage::refresh_reconcile`, so a
  sync keeps ticks of rows still listed. The dialog swallows every key (a `q` never quits from it).
- Cleared marks: the Transactions table's From/To cells use `txn_core::account_cell`; the edit dialog
  (`ENTRY_FIELDS`) ends with two checkboxes (`Field::ClearedFrom`/`ClearedTo`, labelled by
  `FormEditor::checkbox` with `messages::cleared_on`), Space toggles, they bind `EntryForm::from_cleared`
  / `to_cleared`.
- Repeats page keys: ↑↓ select, ←/→ pick a header and `s` sorts by it, `e`/Enter edit, `d`/Delete delete
  (with confirmation); no Tab switch and no `n`. Edit Repeat: Tab/Shift-Tab fields, ←/→ or
  Space on Repeat changes the unit, Ctrl+S or Enter on Save saves (`Command::UpdateRepeat`),
  Esc cancels; saving replaces the upcoming transactions (`messages::repeat_updated`).
- Key bindings are listed in the README's Behaviour notes (e.g. `/` filter, `R` rename,
  Ctrl+B apply to matching, Ctrl+L clear, F1–F10 / Alt+1–9, Alt+0 pages). Keep the README in step
  when you add one.
- Typing a printable character into a focused text field must win over single-letter
  shortcuts. Use `text::is_plain` and check whether a field is being edited before you
  treat a letter as a command.
- Destructive actions go through `Reaction::Confirm`. Delete-all and Restore instead open a Settings dialog with a masked Password field (Enter only with a password typed, Esc cancels); a wrong password (`messages::WRONG_PASSWORD`) or a 429 comes back as an error status and the dialog stays open, a success closes it.
- Back up/Restore (Settings page): `b` or Enter on "Back up…" opens a path prompt (suggested `suggested_file_name(today)`; Enter or Ctrl+S sends `Command::BackUp`, which fetches the backup; `App::complete` writes the file, relative to the current folder, reports `messages::backed_up` and closes the prompt, or shows the write error and leaves it open). `r` or Enter on "Restore…" opens a path prompt; Enter reads the file and parses it with `Backup::from_json` (errors go to the status, nothing is sent), then shows the confirmation (`messages::confirm_restore`, local date of `created_at`) with the Password box; Enter sends `Command::Restore`; success reloads the snapshot, applies the restored `UserSettings` (`preferences`, pie input) and says `messages::restored`. In the delete dialog Ctrl+B (letters are typed into the password) opens the Back up… prompt on top; closing it returns to the delete dialog with the password kept. `SettingsPage::handle_key` takes the snapshot and today for these texts.
- Undo (Settings page, `u` or Enter on "Undo…"): `Command::LoadUndo` fetches `Client::undo_points`
  (no data reload; `Outcome::UndoPoints`), and `App::complete` opens `UndoDialog` with
  `Local::now()` (for `messages::undo_time`/`confirm_undo`). ↑↓/Home/End choose, Enter shows the
  confirmation (`messages::confirm_undo`), `y` sends `Command::Undo(point)` (only `y`; Enter does
  nothing there), `n`/Esc goes back, Esc on the list closes; an empty list shows `NO_UNDO`. Success
  reloads the snapshot, closes the dialog and says `messages::undone`; an error leaves it open.
  Outcomes of undoable bulk changes (merge, rename accounts, rename descriptions, edit with
  matches, category delete, repeat edit/delete, non-empty import) are wrapped in
  `messages::with_undo_hint` in `Outcome::message`. The import batch carries the file name
  (`ImportBatch::with_file_name`) for the restore point label.
- Edit dialog bulk scope: Ctrl+L toggles "Only this and later ones" (`TransactionsPage::only_this_and_later`,
  only while Ctrl+B "Also apply" is on; reset when the dialog opens). `apply_label` uses
  `bulk::apply_label_for` with the form as typed; saving uses `BulkEdit::plan_in` and sends
  `Command::UpdateTransactionWithMatching { scope }`.
- The Settings page is taller than a short terminal, so it scrolls: `SettingsPage::scroll` (a `Cell<u16>`, set
  while drawing since rendering takes `&App`) is moved the minimum needed to keep the selected item's title and
  note rows in view, and `▲`/`▼` scrollbar ends show only when the content is clipped.
- Theme and colours are desktop and web only (but are preserved when saving settings). The
  TUI settings page has the start page, Pie charts show the top N categories or accounts (typed digits, Enter applies), "Match the amount too for descriptions containing" (the third item; see below), a dim note that other devices' changes arrive within about 30 seconds and F12 syncs now, Change password (`p`, or Enter
  on the item), Back up… (`b`), Restore… (`r`), Undo… (`u`), Delete all data (`d`) and Sign out (`s`, or Enter on the item).
- The Transactions table selects `txn_core::launch_row` (today's row) the first time it is shown
  with loaded data in a session (`App::scroll_to_today_once`, run from `set_data` and page
  switching, guarded by `launch_scrolled`); later shows and syncs keep the selection. Signing in
  again builds a new `App`, so it counts as a new start.
- Import history: `ImportPage` keeps a copy of the user's transactions (`ImportPage::set_history`,
  called by `App::set_data` on every load, sync and reload) and hands it to its `ImportSession`
  (`set_history`) when rows are loaded and when a draft is restored (history isn't in the
  draft). `load_rows` reports `messages::filled_from_history`; the first data after restoring a
  draft appends it to the "Restored…" status. The preview shows History accounts and categories
  like the default account (cyan) plus a grey `messages::FROM_HISTORY` label.
- F12 (`app::SYNC_KEY`) is checked before dialogs and pages and returns `Command::Sync`
  (reloads the snapshot and the settings, reports `txn_core::sync::SYNCED`; `Outcome::Synced`
  carries the `SettingsResponse`, which `App::complete` applies). `Command::Reload` is the silent
  version used at launch and by polls. A reload only calls `set_data`, which must never close forms
  or dialogs, only clamp selections.

- Budgets: Categories page `b` opens `pages/budget.rs` `BudgetDialog` (Amount, From month with ←→ and `[ ]`,
  Save, then the category's history with Remove; Tab/↑↓ move, Enter or Ctrl+S saves, Enter/Delete on a history line
  removes it, Esc closes) over `txn_core::budgets::BudgetForm`; `Command::SetBudget` (`Outcome::BudgetSaved`,
  `messages::budget_saved`) closes the dialog on a save but not on a removal. The Categories table has a Budget
  column (`budgets::current`). Details month table adds Budget/Left after Month and YTD when
  `Details::shows_budgets`, dropped below `BUDGET_TABLE_WIDTH` columns; the Jan-Dec grid colours a budgeted month's
  text green/red by `BudgetProgress::role` (also the Total row). Summary draws the Budgets panel (block bars) under
  the Accounts table only when it has room for a bar and the total line.

- Amount words (`UserSettings::amount_words`, Settings item `SettingsItem::AmountWords`, between the pie item and Change password): a text box
  (`SettingsPage::amount_words_input`, `format_amount_words`) where **every** printable key is typed, so the page's letter shortcuts
  (`p b r u d s q`) are off while it is selected (↑↓ move away, Ctrl+C quits). Enter runs `parse_amount_words`: an error goes to the
  status (text kept), the saved words change nothing, otherwise `Reaction::SetAmountWords` -> `Command::SaveSettings` with
  `SettingChange::AmountWords` (status `messages::amount_words_set`). Esc restores the saved words; `apply_settings` leaves the box
  alone while it is selected. `App::set_preferences` is the one place preferences change: it builds `UserSettings::amount_rule()` and
  gives it to `TransactionsPage::amount_rule` (edit dialog label, Ctrl+B, `BulkEdit::plan_in`) and `ImportPage::set_amount_rule`
  (loaded session and any later or restored one).

- Change-detecting sync: `main.rs::run` waits for keys with the timeout left until the next poll
  (`txn_core::sync::POLL_INTERVAL`, 30 s). `main::poll` calls `Client::versions`, then
  `App::poll_succeeded(&versions, local_today)` (ends a failure streak, clears its error if still
  showing, returns `SyncNeeds`, and moves `App::today` on a new day) and silently runs
  `Command::Reload` and/or `client.settings()` then `App::apply_settings`. Failures go through
  `App::poll_failed` (status shown once per streak); a 401 is `Exit::SessionEnded`. `App::sync` is the
  `SyncTracker`: `set_data` records every snapshot's `data_version`; `apply_settings`,
  `with_settings_version` and Restore record the settings version; `Outcome::SettingsSaved(change,
  Some(version))` (settings are read back after the app's own save) records it too, so its own changes
  don't cause a reload. `apply_settings` leaves the pie box alone while it is the selected Settings item.

## Tests

`cargo test -p txn-tui` (also part of the root `cargo test`). These are unit tests only,
with no server or database (`execute` itself is covered by `txn-client`'s tests). File-based
tests (settings, drafts) use `tempfile`.
