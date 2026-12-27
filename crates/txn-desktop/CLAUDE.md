# txn-desktop

Desktop interface built on gpui through **`gpui-kit` 0.11** (re-exports gpui and
gpui-component widgets: `Select`, `DataTable`, date picker, inputs, dialogs, theme). It
is an HTTP client of `txn-server` through `txn_client::Client` (it depends on `txn-core`
without `db`, so no sqlx). There is no `.env` or `DATABASE_URL`: the window opens on a
sign-in page (Server URL, Username, Password, Remember me) and signs in with
`Client::sign_in` (User-Agent `txn-desktop/<version>`). A user with two-factor sign-in gets a
second step on the same page (see "Two-factor sign-in" below).

It isn't a default workspace member, so run `cargo test -p txn-desktop` and
`cargo clippy -p txn-desktop --all-targets -- -D warnings` explicitly. The build is slow.

## Installer

`cargo packager -p txn-desktop --release` builds a Windows NSIS `setup.exe` (current-user
install) into `target/release/`. The config is `[package.metadata.packager]` in this crate's
`Cargo.toml`; it uses cargo-packager's camelCase keys (careful: the kebab-case alias for
`installMode` is `installer-mode`).

The `Desktop installer` workflow (`.github/workflows/desktop-installer.yml`) runs the same
command on `windows-latest` for every push to `trunk` (and on manual dispatch) and uploads
the `setup.exe` as an artifact. A pushed `v<version>` tag also attaches it to a GitHub Release
(the tag must match the workspace `version`, or the run fails). Keep the output path (`target/release/*-setup.exe`) in step
with it if the packager config changes.

- `build.rs` embeds `assets/icon.ico` as icon resource **id 1** (gpui's Windows backend
  loads that id for the window and taskbar icon) plus version info, via `winresource`.
  Other targets skip it.
- `main.rs` sets `windows_subsystem = "windows"` in release builds only, so the installed
  app opens no console. Debug builds keep the console, so `eprintln!` output still shows up
  during `cargo run`.
- `assets/icon.png` and `assets/icon.ico` are a placeholder made by `assets/make_icon.py`
  (Pillow). To change the icon, replace both files. `icon.png` is also the web app's
  favicon (`crates/txn-web/index.html` links to it), so moving it breaks `trunk build`.

## Architecture

```
main.rs: tokio runtime (2 workers), settings load
         gpui application → window → Shell (ui/shell.rs)

Shell: SignInView ──SignInRequested{server, credentials, remember}──►
       Client::sign_in + client.settings() (SettingsResponse) on tokio ──JoinHandle──► gpui task
       ok → save remembered server/username + cached theme/colours (settings.toml)
          → Backend + TxnApp(UserSettings, settings_version, per-user draft path), status signed_in(username)
       err → SignInView::failed(message, failure_focus(&error))
       TxnApp ──SignedOut(Status)──► Shell → SignInView again (SIGNED_OUT or NOT_SIGNED_IN)
       TxnApp ──SettingsSaved(UserSettings)──► Shell (refreshes the cached theme/colours)

Shell: sign_in sends the remembered device token (settings.devices) ──► SignIn::TwoFactor(challenge)
       ──► SignInView::ask_for_code ──CodeRequested{code, remember}──► Challenge::verify + settings()
       ok → save Verified.device, status signed_in / recovery_codes_left(user, n)
       WrongCode → SignInView::wrong_code (stay, clear box); SignInAgain → SignInView::failed (password step)
SettingsPage ⊃ TwoFactorPanel ──Backend (own)──► two_factor / setup / enable / disable / ... ;
       ──TwoFactorEvent──► SettingsPage ──PageEvent / SessionEnded / LocalDeviceForgotten──► TxnApp
       ──DeviceForgotten──► Shell (forgets the local token)
SettingsPage ⊃ SessionsPanel ──Backend (own)──► signed_in_devices / sign_out_other_devices ;
       ──SessionsEvent──► SettingsPage ──PageEvent / SessionEnded──► TxnApp

TxnApp poll_timer (every POLL_INTERVAL, 30 s) ──Backend::versions──► SyncTracker::check
       ──► snapshot reload (Reason::Auto, silent) and/or settings reload (apply_server_settings)

page view ──emit PageEvent::Run(Command)──► TxnApp
TxnApp ──backend: cmd.execute(&client)──► tokio  ──JoinHandle──► gpui task
       ◄── Outcome ── outcome.message() (txn_core::messages), reload Snapshot, push to pages
SettingsPage ──SettingsChanged{settings, notice}──► TxnApp ──SaveQueue──► save_settings
SettingsPage ──ChangePasswordRequested──► TxnApp ──► change_password ──► password_change_finished
SettingsPage ──BackUpRequested──► TxnApp ──► Backend::backup ──► prompt_for_new_path ──► write_backup
             ◄── back_up_finished (reopens Delete all data if it started from "Back up first")
SettingsPage ──ProtectedRequested{DeleteAll | Restore(Backup), password}──► TxnApp ──► Backend::reset_all / restore
             ◄── protected_finished(Ok | Err(text for the dialog)); a restore also calls settings_restored
SettingsPage ──UndoListRequested──► TxnApp ──► Backend::undo_points ──► SettingsPage::show_undo (UndoDialog)
UndoDialog ──Confirm(point)──► SettingsPage ──UndoRequested──► TxnApp ──► Backend::undo ──► undo_finished + reload
SettingsPage ──AutoBackupsRequested──► TxnApp ──► Backend::automatic_backups ──► SettingsPage::show_auto_backups
AutoBackupsDialog ──Download/Restore(b)──► SettingsPage ──AutoBackupRequested──► TxnApp ──► Backend::automatic_backup
             ──► Download: prompt_for_new_path + write_download; Restore: close_auto_backups + request_restore (normal password dialog)
             ◄── auto_backup_finished(error) re-enables the list
```

- `ui/shell.rs`: `Shell` is the window's content. It owns the tokio `Handle` and the
  local `Settings`, shows `SignInView` until sign-in succeeds, then swaps in a fresh `TxnApp`.
  Sign out (Settings page → `SignOutRequested` → `TxnApp` stops the poll timer,
  calls `Backend::sign_out` and emits `SignedOut`) drops the `TxnApp`, which ends all its tasks.
- **Lost session:** any `ClientError::Unauthorized` from a command, reload, settings save
  or password change makes `TxnApp` emit `SignedOut(Status::Error(NOT_SIGNED_IN))` (once;
  `ui/app.rs` `flatten` maps it to `Failure::SessionEnded`). `BadLogin` (wrong current
  password) is only a status-bar error.
- **Settings** are the user's `txn_core::UserSettings`, loaded from the server right after
  sign-in (start page ↔ `Page` via `From`, pie slices, theme, colours). Each Settings page
  change applies at once and emits `SettingsChanged`; `TxnApp` saves the whole struct with
  `save_settings`, one save at a time (`SaveQueue`, newest waiting change wins), and shows
  the notice or "Settings not saved: …". Before sign-in no user is known, so the sign-in
  page uses the theme/colours cached in `settings.toml` (System by default).
- `backend.rs`: `Backend` bridges gpui's executor and tokio. Client futures are spawned on
  tokio, and the `JoinHandle` is awaited from a gpui task. Never `block_on` inside gpui.
- Pages hold plain state structs (from `txn-core` or this crate) and ask the root to change
  data **only** by emitting `ui::PageEvent` (`Run(Command)`, `Error`, `Notice`). The root
  runs the command, sets the status bar and reloads.
- Logic that needs no window lives outside `ui/` so it can be unit tested without gpui:
  `grid.rs`, `import_flow.rs`, `export_flow.rs`, `command.rs`, `settings.rs`,
  `import_draft.rs`, `save_queue.rs`, `dates.rs`, `backup_flow.rs`.

## Files (`src/`)

| File | Purpose |
|---|---|
| `main.rs` | tokio runtime, settings load, opens the 1440×900 window on `Shell` |
| `backend.rs` | `Backend` (tokio handle + `Client`): `load`, `versions`, `load_settings`, `run`, `save_settings`, `change_password`, `sign_out`, `username` and the two-factor calls (`two_factor`, `start_two_factor_setup`, `enable_two_factor`, `disable_two_factor`, `new_recovery_codes`, `forget_device`, `forget_all_devices`) and the signed-in devices calls (`signed_in_devices`, `sign_out_other_devices`) |
| `two_factor_flow.rs` | Window-free two-factor helpers: `qr_rows` (`QrMatrix` as run-length rows inside a 4-module light border, so the view draws one box per run), `status_text`, `device_rows` (`messages::device_line`, local dates), `is_current`, `setup_code` (six digits only), `codes_text`, `write_codes` (`messages::recovery_codes_file`), and the few texts core lacks (`TURN_ON_BUTTON`, `NEW_CODES_PROMPT`, `MAKE_CODES_BUTTON`, `CODES_COPIED`) |
| `sessions_flow.rs` | Window-free Signed-in devices helpers over core's `sessions`: `device_lines` (`sessions::line`, local dates), `has_others`, `confirmation` (`confirm_sign_out_others`, `None` when alone) |
| `ui/sessions_panel.rs` | `SessionsPanel` (Settings → "Signed-in devices", after Two-factor sign-in: `SIGNED_IN_DEVICES_HINT`, one line per session (this one first, marked), `NO_OTHER_DEVICES` when alone, and **Sign out other devices** (danger, disabled when alone or busy) which opens an alert with `confirm_sign_out_others` and then calls `Backend::sign_out_other_devices`; the status bar shows `signed_out_others(n)` and the list reloads). Loads on `set_backend`; emits `SessionsEvent` (`Notice`, `Error`, `SessionEnded`), which `SettingsPage` turns into `PageEvent`s / `SessionEnded` |
| `ui/two_factor_panel.rs` | `TwoFactorPanel` (Settings → "Two-factor sign-in": status, Set up… / Turn off… / New recovery codes…, remembered devices with Forget / Forget all; calls the server through its own `Backend`, emits `TwoFactorEvent`), `SetupDialog` (QR boxes + `format_secret` key + code box, emits `SetupEvent::Confirm`), `CodesDialog` (recovery codes shown once: Copy, Save to file…, "I've saved them"). Passwords use `PasswordDialog`. Each open dialog has an id so an older dialog's `on_close` never clears a newer one |
| `command.rs` | `Command` (data changes) with `Command::execute(&Client)`; `Outcome` with `message()` for the status bar |
| `save_queue.rs` | `SaveQueue`: one settings save in flight, the newest waiting change sent next; `is_busy()` |
| `grid.rs` | Window-independent table models (`Grid`) for the Accounts and Transactions pages |
| `import_flow.rs` | `ImportFlow`: all Import page state as plain Rust (file, CSV options, mapping, `ImportSession`). `load_rows`, `apply` and `from_draft` take the user's transactions and call `ImportSession::set_history` (history isn't in drafts); `set_history` refreshes it after a sync |
| `import_flow.rs` (profiles) | `ImportFlow::apply_profile(&ImportProfile, history) -> Result<String, String>`: options, columns fitted to the file (`columns_for`), rows loaded with the profile's default account; `Ok(profile_applied)` or the error text (`profile_columns_missing`, read/load errors) |
| `backup_flow.rs` | Back up / Restore / Delete all data without a window: `write_backup` ("Backed up …" status), `read_backup` (`Backup::from_json`, errors go to the status and nothing is sent), `restore_prompt`/`restored_message` (backup's local date), `ProtectedAction`, `classify` (`BadLogin` becomes `WRONG_PASSWORD` for the dialog, 429 keeps the server text, `Unauthorized` ends the session), `can_submit` |
| `export_flow.rs` | Export transactions helpers: `date_text` (picker date → `ExportForm` box, blank = no limit) and `write_export` (writes `Export::csv`, returns the `transactions_exported` notice or a "Could not save" error) |
| `auto_backup_flow.rs` | Automatic backups without a window: `rows(backups)` (`AutoBackupRow { id, line }`, `auto_backup::line` at local dates), `file_name(listed)`, `write_download(path, listed, backup)` (`messages::auto_backup_saved` or "Could not save …") |
| `ui/auto_backups_dialog.rs` | `AutoBackupsDialog`: content of Settings → Your data → Automatic backups… (`AUTO_BACKUPS_HINT`, rows with Download / Restore, or `NO_AUTO_BACKUPS`, Close). Emits `AutoBackupsEvent::{Download, Restore}(AutoBackup)`, then stays busy until `finished(error)` |
| `undo_flow.rs` | Undo list without a window: `now()` (local time as `FixedOffset`), `rows(points, now)` (`UndoRow`: label, `undo_time`, `changes_since`), `confirmation(points, id, now)` (`messages::confirm_undo`) |
| `ui/undo_dialog.rs` | `UndoDialog`: content of the Undo dialog (Settings → Your data → Undo…). Lists restore points newest first with an Undo button each, or `NO_UNDO`; Undo swaps in the confirmation with Cancel / Undo; emits `UndoEvent::Confirm(UndoPoint)`; `rejected(message)` shows an error and allows a retry |
| `import_draft.rs` | `DraftStore` plus `path_for(dir, server, username)`: one draft per server + username, `<config dir>/txn-desktop/import-draft-<readable>-<fnv1a hash>.json` (username case-insensitive), `.bad` on corruption |
| `settings.rs` | `settings.toml` in `<config dir>/txn-desktop/`: `remember_server`/`remember_username` (old `remember_host` still read; never the password) plus `devices` (one JSON line of `RememberedDevices`: the remembered-device tokens per server + username; never the password or the TOTP key) plus a cache of the last user's `theme` and `color.*` for the sign-in page; old `start_page`/`sync_minutes` keys are ignored. Also `THEMES`, `theme_label`, `theme_mode` for `txn_core::Theme`. Lenient parser; remembered values are quoted with `\"`/`\\`/`\n` escapes |
| `dates.rs` | chrono ↔ jiff conversion (the gpui-component date picker uses `jiff`) |
| `sync_state.rs` | `SyncState`: one Sync (manual or poll-triggered, `Reason::Auto`) at a time, `begin_poll`/`end_poll` (one version poll at a time, never during a Sync), `Ticket`s so a stale reload never replaces newer data, which `Reason` (Startup/Command/Manual/Auto) reports what |
| `fixtures.rs` | Test builders |
| `ui/shell.rs` | `Shell`: sign-in page or `TxnApp`; runs `Client::sign_in` + `settings()`, saves remembered values and the appearance cache, handles sign out / lost session |
| `ui/sign_in.rs` | `SignInView`: Server, Username, Password (masked, show/hide), Remember me, Sign in (Enter too); second `Step::Code` (Authentication code, "Remember this device for 30 days", Sign in / Back; `parse_code`, emits `CodeRequested` / `BackRequested`). Mirrors `txn_core::SignInForm` (`server_url`, `credentials`, `to_remember`); validation errors focus `SignInError::field()`; emits `SignInRequested`; `failed(message, focus)` re-enables it; `failure_focus` sends `Unreachable`/`Decode`/404 to Server and the rest (e.g. `BadLogin`) to Password |
| `ui/app.rs` | `TxnApp` signed-in view: tabs (`Page` enum, 9 pages, `From`/`Into` `StartPage`), status bar, runs commands, reloads, saves settings, changes the password, ends the session on `Unauthorized` |
| `ui/mod.rs` | `PageEvent`, `row_id` (unique per-row element ids such as `edit-repeat-7`) |
| `ui/*_page.rs` | One view per page: summary (also hosts the details section, see below), entry, lookahead (Days applies on Enter/blur; Settings' pie-count box works the same; grid from `grid::lookahead_grid`), transactions (see below), repeats (see below), categories, accounts, import (largest; blank From/To/Category filled from history show the `messages::FROM_HISTORY` label beside the name; `set_data` refreshes the history on every sync; loading rows and restoring a draft report `messages::filled_from_history`; also the Export transactions panel: cleanable From/Until date pickers feeding an `ExportForm`, "Export…" runs `ExportForm::export` on the Snapshot, errors go to `PageEvent::Error` with no dialog, otherwise `prompt_for_new_path` with `Export::file_name`), settings (theme, start page, Details pie charts count, colours, Change password with Current/New/Confirm checked by `validate_new_password`, Sign out, and a "Your data" panel with Back up…, Restore… and Delete all data; see below) |
| `ui/password_dialog.rs` | `PasswordDialog`: content of the Restore… and Delete all data dialogs: confirmation text, masked Password box, error line, confirm (disabled until a password is typed and while a request is out), Cancel and optionally "Back up first". Emits `PasswordEvent::Submit(password)` / `BackUpFirst`; `rejected(message)` shows the error and allows another try |
| `ui/repeat_editor.rs` | `RepeatEditor`: the Edit Repeat dialog's content, mirroring `txn_core::RepeatForm` (Description, Amount, Category, From, To, read-only start date, Every + unit `Select`, Until with the `REPEAT_UNTIL_HINT`, `form.note(today)`); emits `RepeatEvent::Submit(RepeatDraft)` or `Invalid` |
| `ui/transaction_form.rs` | The New Transaction form, shared by Entry and the Transactions edit dialog. Mirrors `txn_core::EntryForm` into inputs. `.editing()` (edit dialog only) adds the "Cleared on <From>" / "Cleared on <To>" checkboxes bound to `EntryForm::from_cleared`/`to_cleared` (`messages::cleared_on`; a side shows once its account is filled in) |
| `ui/reconcile_dialog.rs` | `ReconcileDialog`: the Reconcile dialog's content, mirroring `txn_core::reconcile`. Step 1 is a `ReconcileForm` (account `AccountInput` over tracked accounts, statement date and balance text inputs, last-reconciled line, `RECONCILE_SIGN_HINT`, `ReconcileFormError` text, Continue); step 2 is a `Reconcile` (scrollable rows with a `Checkbox` each, Tick all / Untick all, live `footer()`, Finish enabled only at `can_finish()` with `finish_hint()` beside it, Back, Cancel). Emits `ReconcileEvent::Finish(Command::Reconcile{..})` or `Cancel`; `set_data` calls `Reconcile::refresh` so a sync keeps the ticks |
| `ui/budget_dialog.rs` | `BudgetDialog`: content of the Budget… dialog (Categories page). Mirrors `txn_core::budgets::BudgetForm`: Amount box (`BUDGET_AMOUNT_HINT`), From month (`MonthPicker`), Save, inline `BudgetFormError` text, then the history (`messages::budget_entry` lines, `BUDGET_REMOVE` each, or `NO_BUDGET_HISTORY`). Emits `BudgetEvent::Submit/Remove(BudgetChange)`; `set_data` refreshes only the history |
| `ui/table.rs` | `DataTable` delegate that draws a `Grid` (sheet styling, sortable headers, Edit/Delete) |
| `ui/style.rs` | Spreadsheet-like styling helpers (header cells, borders, money cells) for light and dark; `series_color`/`swatch` map a `txn_core::chart` colour slot to the light or dark series palette (Summary chart, Details pies) |
| `ui/palette.rs` | User `Palette` as gpui colours, stored in a gpui `Global`. Pure functions plus thin `App` helpers |
| `ui/name_input.rs` | Text input with autocomplete for account and category names |
| `ui/countdown.rs` | `repeat_every(period, …) -> Task`: the 30-second poll timer; replacing the stored `Task` restarts it |
| `ui/fold.rs` | Summary section folding: `fold_panel` (bordered panel whose title bar is the clickable `▾`/`▸` heading, `fold_toggle` tooltip, emits nothing itself), `FoldToggled(SummarySection)`, `SectionMarks` (shared jump request + page `ScrollHandle`) and the pure `scroll_target` |
| `ui/month_picker.rs` | ◀ Month Year ▶ / "This month", one picker on the Summary page for both its parts |
| `ui/choice.rs` | Item types for `Select` dropdowns |

### Two-factor sign-in (`ui/shell.rs`, `ui/sign_in.rs`, `ui/two_factor_panel.rs`)

- **Sign-in:** `Shell::sign_in` sends `settings.devices.get(server, username)` with the password. A
  `SignIn::TwoFactor(challenge)` is kept in `Shell::pending` (an `Arc<Challenge>`, plus server and the
  Remember-me values) and the page switches to the code step; if a token was sent and a challenge
  came anyway, the token is dead and is forgotten. `send_code` runs `Challenge::verify` then
  `settings()`; success stores `Verified.device` (always, whatever Remember me says) and shows
  `recovery_codes_left(user, n)` instead of `signed_in` after a recovery code. `WrongCode` stays and
  clears the box; `SignInAgain` drops `pending` and shows the password step with the message; other
  errors (429, 503, unreachable) keep the typed code. Back (`BackRequested`) drops `pending`.
  Signing out keeps tokens; `DeviceForgotten` (Forget of this device, Forget all, Turn off…) makes
  `Shell` `forget_device_token` and save.
- **Settings:** `SettingsPage::set_backend` (called by `TxnApp::new`) gives the panel the backend and
  loads the status. Set up…: password -> `SetupDialog` -> `CodesDialog`; New recovery codes…:
  password -> `CodesDialog`; Turn off…: password. A wrong password keeps the dialog (`WRONG_PASSWORD`);
  `Unauthorized` ends the session (`SessionEnded`). Texts come from core `messages`; only four short
  strings are local (`two_factor_flow.rs`).

### Sync (`ui/app.rs`, `sync_state.rs`)

- `TxnApp` owns a `txn_core::sync::SyncTracker` (new per sign-in; the sign-in `settings_version`
  is recorded in `TxnApp::new`). Every snapshot that is shown records `data_version` with today's
  local date (`reloaded`; a stale ticket's data records nothing). Every 30 s `poll` asks
  `Backend::versions`; `needs.snapshot` runs `reload(Reason::Auto)` (silent), `needs.settings` runs
  `reload_settings`, which applies via `apply_server_settings` (same path as a restore) only when
  they differ from the page's and no own save is queued (`SaveQueue::is_busy`; the next poll retries).
- After this app's own settings saves (last one in the queue) and after a restore,
  `record_settings_version` re-reads the settings version without applying them, so its own change
  doesn't cause a reload.
- Errors: a failed poll, a failed poll-triggered reload or settings reload goes through
  `SyncTracker::poll_failed` (status bar once per streak); the next good poll clears the status
  line if it still shows that error. `Unauthorized` signs out as usual.
- The Sync button (`sync_now`) reloads snapshot and settings and shows `SYNCED`. There is no
  "Sync every N minutes" setting any more.
- `SettingsPage::apply_settings` (restore, other device) leaves the pie-count box alone while it
  has focus.

### Back up, Restore and Delete all data (`ui/settings_page.rs`, `ui/app.rs`)

- **Back up…** emits `BackUpRequested`; `TxnApp::back_up` fetches `Client::backup`, asks for a
  path with `prompt_for_new_path` (`suggested_file_name(today)`), writes `to_json_pretty()` and
  shows `messages::backed_up`. Cancelling the save dialog does nothing.
- **Restore…** (`SettingsPage::choose_restore_file`): `prompt_for_paths`, `read_backup`; a bad
  file is a `PageEvent::Error` and nothing is sent. Otherwise the password dialog opens with
  `messages::confirm_restore` (via `restore_prompt`). Submit emits `ProtectedRequested`; on success
  `TxnApp` shows `messages::restored`, applies `backup.settings` (`SettingsPage::apply_settings`
  without saving (`apply_server_settings`), pie count, `SettingsSaved` so the shell
  re-caches theme/colours) and reloads the snapshot.
- **Delete all data** opens the same dialog with `messages::confirm_delete_all_data` and a
  "Back up first" button: it closes the dialog, runs Back up… and `back_up_finished` reopens the
  dialog. There is no `Command::ResetAll` any more (the password stays out of `Command`).
- A wrong password (`ClientError::BadLogin`) never ends the session: the dialog stays open showing
  `WRONG_PASSWORD`; 429 shows the server's text. Only `Unauthorized` signs out.

### Undo (`ui/undo_dialog.rs`, `ui/settings_page.rs`, `ui/app.rs`)

- **Undo…** (`messages::UNDO_BUTTON`, next to Back up… / Restore…) emits `UndoListRequested`;
  `TxnApp::show_undo_list` fetches `Client::undo_points` every time and calls
  `SettingsPage::show_undo`, which opens the dialog. Confirming emits `UndoRequested`;
  `TxnApp::undo` calls `Client::undo`, shows `messages::undone` and reloads (settings are
  unchanged by an undo). A failure (e.g. 404) stays in the dialog; `Unauthorized` signs out.
- After an undoable change `Outcome::message()` appends `messages::with_undo_hint`: merge,
  rename accounts, rename descriptions and the edit dialog's Also apply (only when something
  changed), category delete, repeat edit/delete, import (when something was saved).
- Transactions edit dialog: "Only this and later ones" checkbox (`messages::ONLY_THIS_AND_LATER`)
  under "Also apply…", enabled only when that is ticked. The label is recomputed on each render
  with `bulk::apply_label_for` from the form's current draft and `BulkScope`; `update_command`
  plans with `BulkEdit::plan_in` and `Command::UpdateTransactionWithMatching` carries the `scope`.
- **Amount words** (`UserSettings::amount_words`, default `PayPal`): the Settings page's "Matching
  descriptions" panel has a box (`AMOUNT_WORDS_LABEL`/`HINT`, text = `format_amount_words`) that
  applies like the pie box (Enter or blur, `apply_amount_words`: `parse_amount_words` then save and
  `amount_words_set`, or a `PageEvent::Error` with the text kept; `apply_settings` leaves it alone
  while focused). `TxnApp::apply_derived_settings` (at start, on every `SettingsChanged` and every
  `apply_server_settings`) gives `settings.amount_rule()` to `TransactionsPage::set_amount_rule`
  (edit dialog label and plan) and `ImportPage::set_amount_rule` (set before the draft is restored;
  `ImportFlow::set_amount_rule` after `load_rows`/`from_draft`, as drafts don't keep it).
  `UserSettings` is no longer `Copy`.
- **Upcoming days** (`UserSettings::upcoming_days`): the Settings page's "Upcoming Transactions" panel has a box (`UPCOMING_DAYS_LABEL`, `UNIT`, `HINT`; text = `format_upcoming_days`, blank = no limit) that applies like the pie box (`apply_upcoming_days`: `parse_upcoming_days`, then save with `upcoming_days_set`, or a `PageEvent::Error`; `apply_settings` leaves it alone while it has focus). `apply_derived_settings` calls `EntryPage::set_upcoming_days`, and the Entry page lists `Snapshot::upcoming(today, days)` under `messages::upcoming_heading(days)`.
- **Track new accounts** (`UserSettings::track_new_accounts`): the Settings page's "New accounts" panel (after
  Matching descriptions) has a `Checkbox` (`TRACK_NEW_ACCOUNTS_LABEL`, note `TRACK_NEW_ACCOUNTS_HINT`);
  `set_track_new_accounts(on)` saves with the notice `track_new_accounts_set(on)`. The store applies it; the app
  only saves it.
- Import sets `ImportBatch::with_file_name` so the undo label names the file.
- **Import profiles** (`ui/import_page.rs`): a Profile `Select` (`profile_choices`: No profile + `Snapshot::import_profiles`)
  above the read options, Save as profile… (dialog with a name box, prefilled with the picked name; `save_profile`
  validates, closes, and emits `Command::SaveImportProfile` at once or after a `confirm_replace_profile` alert) and
  Delete profile (alert, then `Command::DeleteImportProfile`). Picking one (`pick_profile`; with rows loaded a "Reload
  rows?" alert first) runs `use_profile`: default account input set, `ImportFlow::apply_profile`, `profile_applied`
  notice or the error in the problems. `picked` stays for later files (`load_text` applies it); `set_data` refreshes
  the dropdown when the profiles change and drops a deleted one; `command_succeeded(SaveImportProfile)` picks the
  saved name.

- **Import transfers** (`ui/import_page.rs`): a "Possible transfers" panel (`transfers_list`) between Rows to fix
  and the preview while `ImportSession::transfer_offers()` is non-empty: `TRANSFERS_HINT`, `KEEP_ALL_TRANSFERS`
  while any is open, one row per offer (`TransferOffer::text`) with `KEEP_ONE_TRANSFER` (or the `TRANSFER_KEPT`
  label) and `KEEP_BOTH`. `keep_one_transfer`, `keep_both`, `keep_all_transfers` save the draft and emit a notice;
  `load_rows` and `restore_draft` add `transfers_found`.

### Folding, jump bar, checklist (`ui/fold.rs`, `ui/summary_page.rs`, `ui/details_page.rs`, `ui/app.rs`)

- The six `SummarySection`s are panels from `fold_panel`: Balances (accounts table), Chart, Net worth,
  Budgets (all in `SummaryPage`), Month ("Month to Date") and Year ("Year to Date") (in `DetailsPage`).
  Folded = only the heading bar (`▸`); the body is simply not added. Clicking the bar emits
  `FoldToggled(section)` (`DetailsPage`'s is re-emitted by `SummaryPage`). `TxnApp::subscribe_summary`
  turns it into `SettingsPage::toggle_summary_section`, which flips `UserSettings::folded` and emits
  `SettingsChanged` with an **empty notice** (so the normal save path runs and `send_settings` leaves
  the status bar alone on success; errors still show "Settings not saved: …"). Every `SettingsChanged`
  and `apply_server_settings` (restore, other device) calls `apply_derived_settings`, which gives
  `SummaryPage::set_settings` the folded list and `checklist_hidden` (the page keeps no state of its own).
- **Jump bar** ("Jump to" + a button per `SummarySection::ALL`): `jump_to` emits `FoldToggled` first when
  the section is folded, then `SectionMarks::request`. Each `fold_panel` has an absolute `canvas` filling
  it; while it is prepainted and its section is the requested one it sets the page's `ScrollHandle`
  offset (`scroll_target`: current offset minus the panel's top relative to the scroll area, clamped to
  `0..=-max_offset`) and calls `window.refresh()`. It applies for 2 frames so an unfolded section's
  extra height is in the clamp. The handle is the `Scrollable`'s own: `SummaryPage::render` fetches it
  with `window.use_keyed_state(SCROLL_ID, ..)` (the same key `Scrollable::id(SCROLL_ID)` uses).
  Budgets does nothing when the panel isn't shown.
- **Empty states:** every empty table, list or panel draws a `txn_core::empty::*` `EmptyState` through
  `style::empty_state(state, id, cx)` (muted text plus a `messages::go_to_page(page)` button per
  `state.pages`; `id` keeps button ids unique). The button emits `PageEvent::GoToPage(page)`, which
  `TxnApp::on_page_event` turns into a page switch, so any page (and `DetailsPage`, whose events
  `SummaryPage` re-emits) can use it. Text-only places (Entry's Today's/Upcoming, Import preview) use
  `empty_note(state.text)`. Filter-hidden states have no pages (Transactions keeps its "Clear filters"
  button in the filter row). The Summary Budgets panel is shown with `empty::budgets` text when there
  are no budgets, so `SummaryPage::has_budgets_panel` (used by `jump_to`) counts it; the Details tables
  show `empty::details` in both panels when no table has lines and no pie has money.
- **Section line:** `section_line_view` in `details_page.rs` draws `Details::section_line(section,
  budgets)` pieces above each section's month table, joined by `SECTION_LINE_SEPARATOR`, coloured by
  `role_text_cell` like the change and Left cells.
- **Checklist:** `SummaryPage::checklist_visible` = data has arrived (`loaded`, so it doesn't flash
  while loading) and `Checklist::visible`. `checklist_view`: "Getting started · 1 of 3 done", each step
  (`✓`/`☐`, title, help, and for open steps a `checklist_go(page)` button per `step.pages()`), and
  "Hide this". Buttons emit `GoToPage(StartPage)` (`TxnApp` switches page); Hide emits `HideChecklist`
  (`SettingsPage::hide_checklist` saves `checklist_hidden = true`).

- **Net worth:** a full-width `fold_panel` between the balances/chart row and the Details section, titled
  `NetWorth::title()`; `net_worth_chart` draws `SummaryPage::net_worth()` (`Snapshot::net_worth(today())`) as one
  `AreaChart` line (`series_color(0)`, x labels `NetWorth::label` with `x_tick_count` of `x_labels(NET_WORTH_LABELS)`,
  tooltip title `NetWorth::hover(i)`, value the total) under the muted `NetWorth::line()`; `empty::net_worth` when empty.

### Details section of the Summary page (`ui/details_page.rs`)

- There is no Details tab: `SummaryPage` owns the one `MonthPicker` and a child `Entity<DetailsPage>`
  rendered below the balances table, chart and Budgets panel. The page scrolls as a whole
  (`overflow_y_scrollbar` on `summary-page`). A picker change calls `DetailsPage::set_month`; syncs
  call `set_data` (no window needed), so the Category | Account view, row scope and chart selection
  survive. `TxnApp` sets the pie count through `SummaryPage::set_pie_slices`.
- Month table columns: Name, Month, vs prev, vs last year, YTD, All Time, [Budget, Left,
  YTD Budget, YTD Left] (`budget_heading_texts`; the headings are `messages::BUDGET_COLUMN`,
  `LEFT_COLUMN`, `YTD_BUDGET_COLUMN`, `YTD_LEFT_COLUMN`, each `BUDGET_WIDTH` = 120 wide; comparison
  columns `COMPARE_WIDTH` = 125, sized for "✗ -$12,345.00" / "▲ $123,456.00"). The comparison columns use
  `Compare::ALL` (`heading(month)`, `text(&totals)` with the arrow). Change cells, Left and YTD Left
  (`BudgetProgress::left_text()`, ✓/✗) are coloured **text only, never a fill**: `role_text_cell` uses
  `Compare::role` / `BudgetProgress::role` and `palette::role_text(palette, role, dark)` (Neutral = normal
  text colour; Good/Bad use the user's colour when it reads on the theme, dark on light and light on dark,
  else a built-in green or red, since the default Good/Bad are pale cell fills). The Total row has them too.
- **Tooltips** (`explained(cell, id, text)`: `.id(..).tooltip(..)` with gpui-component's `Tooltip`, the
  ordinary gpui hover tooltip, not the pie's hand-made one): change cells show `Compare::explain(month,
  &totals)`; Budget and Left show `LineBudget::explain_month(month)`; YTD Budget and YTD Left
  `explain_year_to_date(month)` (rows via `Details::line_budget`, Total via `total_budget`). Ids come from
  `MonthRow::key` (`month-<flow>-<row>` / `-total`). Budgeted Jan–Dec cells also show `explain_month`.
- A "Details" label, then a Category | Account `ButtonGroup` and a "Show all categories/accounts"
  `Checkbox` (`RowScope::toggle_label`, checked = `RowScope::All`). The page holds a
  `DetailsView` and a `RowScope` that month changes and `set_data` keep and that aren't
  saved. First column heading is `"{Details::heading} · {view.label()}"`.
- Both the month table and the year grid list `Details::rows(section, scope, categories,
  accounts)`; totals rows are always `section.total`.
- Each section's month table has a tiered pie beside it (wraps below when narrow):
  `Section::pie(limit)` (limit = the user's `pie_slices`, kept in `DetailsPage::pie_slices`; `TxnApp` sets it at start and on every `SettingsChanged` via `set_pie_slices`, which clears the hover) drawn as three gpui-component `PieChart`s stacked absolutely in one
  200 px square, one per ring, radii from `Period::radii()`, colour through
  `style::pie_color(slot, rest, dark)` (the "Everything else" slice and legend swatch use `REST_COLOR_LIGHT/DARK`, other slices their slot colour), `interactive(false)` (their own tooltips would fight: stacked
  hitboxes). `PieChart` starts at 12 o'clock and goes clockwise in data order, like core.
  Under it a ring key and a legend (swatch, name, "M 40% · YTD 35% · All —" via
  `format_share`). Empty pies (`Pie::is_empty`) are skipped.
- **Hover:** the pie square (id + debug selector `pie_selector(flow)`) tracks the mouse
  itself. A `canvas` child filling the square stores its window `Bounds` in an
  `Rc<Cell<..>>` each prepaint; `on_mouse_move` maps `MouseMoveEvent::position` with the
  pure `hover_at` (`pie_coordinates`: centre (0,0), half the side = 1, y down) and
  `Pie::slice_at`. The page keeps one `hovered: Option<PieHover>` (flow, position in the
  square, slice name, `Slice::tooltip(period)` text) across all pies and notifies only when
  it changes; a ring gap, outside the circle or `on_hover(false)` clears it, and `set_data`,
  month and view changes reset it. The tooltip (debug selector `details-pie-tooltip`) is an
  absolute popover-styled box 12 px from the cursor, opening towards the pie's centre; the
  slice's legend row gets `list_hover` as background.

### Budgets (`ui/categories_page.rs`, `ui/budget_dialog.rs`, `ui/details_page.rs`, `ui/summary_page.rs`)

- **Categories:** a Budget column (`budgets::current(.., today())`, blank when none) and a
  **Budget…** button per row (not for Start, `can_budget`; "Other" has it beside "Locked"). It opens
  a dialog titled `budget_title(name)` around a `BudgetDialog`; its events become
  `Command::SetBudget { category, change }` (`Client::set_budget`, status `messages::budget_saved`).
  A saved entry (amount `Some`) closes the dialog in `command_succeeded`; a removal keeps it open
  so the reloaded history shows it. Deleting the category closes it.
- **Details:** when `details.shows_budgets(section, budgets)` the Debit month table gets Budget and
  Left (month) and YTD Budget and YTD Left (year to date) after All Time, from `line_budget(..)` / `total_budget(..)`;
  Left is `left_text()` in Good/Bad text colour. In the
  Jan–Dec grid a month with a budget (`by_month[i]`) has Good/Bad coloured text and no fill (no size
  shading), total row included; other months are shaded by size with `style::shade_colors` (the
  section's `Flow::shade_color()` / `shade_color_dark()` blended over the window background, text picked
  to read on it; never red).
- **Summary:** `Snapshot::budgets_panel(month, today())` (None hides it, unless `empty::budgets` is `Some`: then the panel holds that state) draws a Budgets panel under
  Accounts: name, bar (width `fill()`, colour `role()`), `amounts()`, and a coloured `total_line()`.

### Category groups (`ui/categories_page.rs`, `ui/details_page.rs`)

- **Categories:** rows come from `groups::category_rows` (group rows bold with the group's `group_current` budget and
  Budget… / Rename (inline, shares `rename_input`; `Command::RenameGroup`) / Delete (alert `confirm_delete_group`,
  `Command::DeleteGroup`)). Every category row (built-ins too) has **Group…** (`open_group`): a dialog with one box
  (`GROUP_LABEL`, `GROUP_HINT`, prefilled by `GroupForm::new`), Save or Enter emits `Command::SetCategoryGroup`;
  `command_succeeded` closes it. `BudgetDialog::new(BudgetTarget, ..)` serves categories and groups
  (`Command::SetGroupBudget`). Group commands run in `command.rs::run_group_command` and report
  `Outcome::GroupChanged(text)`.
- **Details:** `DetailsPage::rows` is `Details::grouped_rows` with `open_groups` (kept through syncs and month changes);
  a group's name cell (`name_cell`) is clickable (`toggle_group`, tooltip `GROUP_TOGGLE_HINT`) in both tables; budgets
  read `Snapshot::budget_book()`.

### Repeats page (`ui/repeats_page.rs`)

- One table of repeats (`RepeatView`/`RepeatColumn`, sortable headers, Next column depends
  on `today`). A stored start page `"bills"` opens this page (handled in core).
- Repeat Edit opens a dialog holding a fresh `RepeatEditor`; Save emits
  `Command::UpdateRepeat(id, draft)` and the dialog closes in `command_succeeded` (also closes
  if that repeat is deleted). Delete confirms with `confirm_delete_repeat(repeat,
  snapshot.repeat_upcoming(id, today))`, then `Command::DeleteRepeat(repeat)`. Statuses come
  from `Outcome::RepeatUpdated/RepeatDeleted` (`messages::repeat_updated/deleted`).
- **Suggested repeats:** `set_data` keeps `Snapshot::repeat_suggestions(today())` (dismissed ones
  already left out). When there are any, a `SUGGESTIONS_TITLE` panel above the table shows
  `SUGGESTIONS_HINT` and one row per suggestion (`describe_suggestion`, `MAKE_REPEAT_BUTTON`,
  `DISMISS_SUGGESTION_BUTTON`; ids `make-repeat-<i>` / `dismiss-suggestion-<i>`). `make_repeat(i)`
  emits `Command::AcceptSuggestion(Box<RepeatSuggestion>)` (`Client::accept_suggestion(&s.accept())`,
  status `Outcome::SuggestionAccepted` → `suggestion_accepted(repeat, attached, created)`, no undo
  hint: the store takes no restore point); `dismiss_suggestion(i)` emits `Command::DismissSuggestion`
  (`Client::dismiss_suggestion(&s.key())`, `Outcome::SuggestionDismissed` → `suggestion_dismissed`).
  `TxnApp::run` reloads afterwards, so the row goes away; errors go to the status bar as usual.
- The Transactions edit dialog shows `messages::part_of_repeat` above the form when the
  transaction has a `repeat` (`TransactionsPage::repeat_note`).

### Accounts page (`ui/accounts_page.rs`)

- The tools row has Rename… and **Reconcile…** (`messages::RECONCILE_BUTTON`). It opens a
  dialog around the page's long-lived `ReconcileDialog` entity (reset to step 1 by `open`).
  `ReconcileEvent::Finish` becomes `PageEvent::Run(Command::Reconcile { account, request })`
  (`Client::reconcile`; status from `Outcome::Reconciled` = `messages::reconciled`); the dialog
  closes in `command_succeeded` and on `Cancel`. A failed reconcile (e.g. a 422 mismatch)
  leaves it open and shows the error in the status bar. `set_data` forwards each sync to it.
- The Transactions table's From/To cells use `txn_core::account_cell(name, cleared)`
  (`grid.rs` `transaction_cell`).

### Transactions page (`ui/transactions_page.rs`)

- `LaunchScroll` (AwaitingData → Pending on the first `set_data` → Done on the first
  render after it): that first render scrolls the table to `txn_core::launch_row` of the
  displayed rows with `TableState::scroll_to_row` (the uniform list applies it when it is
  laid out later in the same frame). Only once per `TxnApp`, i.e. per sign-in; later syncs,
  edits and page switches keep the position. Only the active page renders, so with another
  start page it fires the first time Transactions is opened.

## Conventions

- Field state lives in core form structs. Views only mirror them into gpui-component inputs
  and send edits back, so validation is identical to the other UIs.
- Colours go through `ui::style` and `ui::palette`, never hard-coded at call sites. Money
  and balance cells use the user's Good, Neutral and Bad colours, with text contrast
  picked automatically.
- Repeated per-row controls need unique ids from `ui::row_id`.
- A page's `set_data` runs on every reload, including poll-triggered reloads. It may replace data and
  suggestion lists but must never rewrite inputs the user is editing, close dialogs or
  reset sorts, filters or the chosen month.

## Tests

- Plain unit tests cover the window-free modules.
- View tests use `#[gpui_kit::test]` with `TestAppContext`/`VisualTestContext`
  (dev-dependency `gpui-kit` feature `test-support`). See the `Harness`/`mount` helpers in
  `ui/transaction_form.rs` for the pattern.
- Save dialogs are tested with `cx.did_prompt_for_new_path()` and
  `cx.simulate_new_path_selection(..)` (see `import_page` tests `export_transactions`).
- File-based tests use `tempfile`. There are no server tests in this crate (a `Client`
  only exists after a real sign-in), so `Shell::signed_in` and `TxnApp`'s server calls are
  only exercised by running the app against `txn-server`; their pure parts (`flatten`,
  `SaveQueue`, `failure_focus`, `Page` ↔ `StartPage`, draft paths) are unit tested.
- Settings page panels: text goes in a `flex_1().min_w_0()` div so it wraps, and buttons get
  `flex_shrink_0()` so they stay inside the panel.

### Low-balance warnings (`ui/accounts_page.rs`, `ui/lookahead_page.rs`, `ui/summary_page.rs`, `grid.rs`)

- **Accounts:** each account row has Rename and `messages::LOW_BALANCE_BUTTON` ("Low balance…").
  `open_low_balance(id)` opens a dialog titled `low_balance_title(name)` with one box
  (`LOW_BALANCE_LIMIT_LABEL`, prefilled by `lookahead::LowBalanceForm::new`), `LOW_BALANCE_LIMIT_HINT`,
  `LOW_BALANCE_UNTRACKED` for an untracked account, the refused text, and Save (Enter too).
  `save_low_balance` runs `LowBalanceForm::to_change`: an error stays in the dialog; otherwise it emits
  `Command::SetLowBalanceLimit { id, name, change }` (status `Outcome::LowBalanceSaved` →
  `messages::low_balance_saved`); `command_succeeded` closes the dialog.
- **Lookahead:** a Low balance panel (`style::low_balance_panel`: `LOW_BALANCE_TITLE`, one
  `LowBalanceWarning::text(today)` line each in the Bad text colour, hidden when empty) above the grid;
  `grid::lookahead_grid(&lookahead, limits)` marks `GridCell::low` cells (`Lookahead::is_low`), which
  `ui/table.rs` paints in the Bad cell colour and bold. Every accepted Days value emits
  `LookaheadDaysChanged(days)`; `TxnApp` passes it to `SummaryPage::set_lookahead_days`.
- **Summary:** the same panel under the jump bar from `Snapshot::low_balance_warnings(today,
  lookahead_days)` (`low_balance_lines`; starts at `DEFAULT_DAYS`); not a foldable section.
