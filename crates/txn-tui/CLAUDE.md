# txn-tui

Terminal interface built with ratatui 0.30 and crossterm. It is an HTTP client of
`txn-server` through `txn_client::Client` (no database access, no `db` feature, no sqlx).
There is no `.env`: the app opens on a sign-in screen (Server URL, Username, Password,
Remember me) and signs in with `Client::sign_in` (User-Agent `txn-tui/<version>`, sending the
remembered device token for that server + username). A `SignIn::TwoFactor(Challenge)` opens the
code step (below).

## Architecture: pure key handling, commands executed outside

```
sign in:       draw(ui::signin::render(&screen)) → key → screen.handle_key(&key) -> Option<SignInAction>
               Submit{server, credentials} → draw ("Signing in…") → Client::sign_in → Err → screen.failed(&ClientError)
               TwoFactor(challenge) → screen.asks_for_code() → Verify{code, remember} → challenge.verify → Verified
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
| `signin.rs` | `SignInScreen` (wraps `txn_core::SignInForm` + `SignInFocus`, invalid `SignInField`, status, and the code step: `step: SignInStep`, `code: TwoFactorForm`, `code_focus: CodeFocus`; `new`, `signed_out`, `session_ended`, `asks_for_code`, `failed(&ClientError)`: `BadLogin` → cursor in Password, `Unreachable` → Server marked; on the code step `WrongCode` clears the code and stays, `SignInAgain` goes back to the password step) and `SignInAction` (`Submit { server: ServerUrl, credentials }`, `Verify { code, remember }`, `Back`, `Quit`); pure key handling |
| `app.rs` | `App` (all page states + `Snapshot` + status + pending `Confirm`), the `Page` enum (Summary, Entry, Lookahead, Repeats, Categories, Accounts, Transactions, Import, Settings), global key routing, `complete` |
| `command.rs` | `Command` (Reload, Create/Update/Delete…, Merge/Rename accounts, ResetAll, SaveSettings, ChangePassword(`PasswordChange`, Debug hides it), Quit, SignOut), `SettingChange`, `execute` over `txn_client::Client`, `Outcome` (`BackedUp(Box<Backup>)`, `Restored { created_on, counts, settings }`), `Completion`, `error_text` (a `BadLogin` from ResetAll/Restore is `messages::WRONG_PASSWORD`, any other error its own text, 429 included).  Status text comes from `txn_core::messages` |
| `reaction.rs` | `Reaction` and `Confirm` |
| `pages/` | Per-page state and key handling: `summary` (the one Summary page: one `MonthPicker` month and `SummaryPart` Balances → Month → Year cycled by Tab / Shift+Tab (folded parts skipped, see Summary folding below), which resets `scroll`; month keys work in every part; Balances keys ↑↓ pick, Space toggles the chart, `a` back to the largest; Month table keys ↑↓/PgUp/PgDn/Home/End **select a row** (`selected`, over the lines and Total rows, not the section headings; reset by Tab, clamped when rows shrink; `offset`, a `Cell` set while drawing, keeps it in view) and Year table keys scroll (`scroll`), `a` `txn_core::details::DetailsView` Category/Account, `s` `RowScope` Active/All. `view`, `scope`, `scroll`, `selected`, `part` and the chart selection live only in page state and survive syncs and month changes; `row_count` is the number of rows of the Year table and `selectable_count` of the Month table (`Details::rows(section, scope, categories, accounts)` plus heading and total per section). `ui/summary.rs` draws the month line, the parts line (`Balances | Month | Year (Tab)`, the focused part reversed) and the focused part; `ui/details.rs` draws the two tables (`controls` is the `a`/`s` line) and heads the first column with `view.label()` and sections with `Details::heading`. Layout: a small terminal shows only the focused part; when a table is focused and the body (terminal height minus nav, status, footer and the 2 header rows) is at least `BALANCES_ABOVE_HEIGHT` = 36 rows (terminal of 41 rows or more) the balances part (12 rows) is drawn above it. The focused part's panel border is Cyan, the others DarkGray, and the footer lists the focused part's keys. The Month table columns are Name · Month · vs prev · vs last year · YTD · All Time · [Budget · Left · YTD Budget · YTD Left]: the two comparison headings are `Compare::heading(month)`, cells `Compare::text(&totals)` ("▲ $1,200.00") coloured as text by `Compare::role(section.flow, &totals)` through `role_style` (green good, red bad, plain neutral), also on Total rows; Left and YTD Left cells are `BudgetProgress::left_text()` ("✓ $304.83") coloured by `role()`, never filled. The selected row is highlighted (`SELECTED`) and, when the area is at least `MIN_TABLE_HEIGHT` + `EXPLAIN_HEIGHT` (4) rows tall, explained under the table (and the pies) by `explanation`: `Compare::explain` for both comparisons and, for a budgeted Debit line or total, `LineBudget::explain_month` / `explain_year_to_date`. The Jan-Dec grid shades larger months (bold) in `Flow::shade_color()` (never red). `Columns::fit(width, has_budgets)` drops the comparison columns first, then the budget columns: widths are Name 18, money 13 (All Time 14), comparison 11 each ("▲ $1,200.00"), Budget and YTD Budget 10 ("YTD Budget" just fits), Left and YTD Left 12 ("✗ -$1,200.00"), one space between columns and 2 for the border, so the table needs 63 columns plain, 87 with the comparisons, 111 with Budget/Left and 135 with both. The Month table also draws each non-empty section's `Section::pie(limit)` (three rings; `limit` is the user's `pie_slices` setting, the rest is one "Everything else" slice/legend entry coloured `REST_COLOR_DARK` via `slice_color`) on a ratatui `Canvas` with the Braille marker: every dot is hit-tested with `Pie::slice_at` (pie twice as many cells wide as tall so it is round) and painted in `series_color(slot)` (dots are grouped by `(slot, rest)`), with a legend (`Pie::legend`, `format_share`) and a ring key. Pies sit beside the table when the width left after the table's columns is >= 50, below it when the terminal is tall enough, otherwise are left out; the Year table has none), `lookahead` (Days input, always active for digits), `repeats` (the Repeats table with its `RepeatView` sort, ←/→ header cursor and selection; `e`/Enter opens a `RepeatEditor`, `d`/Delete confirms with `messages::confirm_delete_repeat` and `Snapshot::repeat_upcoming`; there is no `n`, new repeats come from the Entry page's Repeat field), `categories`, `accounts` (`c` opens the `reconcile` dialog, below), `transactions`, `import` (the largest), `settings` (incl. `PasswordDialog`: Current/New/Confirm, masked, `validate_new_password`, Debug hides the text), plus `two_factor` (`TwoFactorDialog`, the Settings Two-factor sign-in dialog, below), `devices` (`DevicesDialog`, the Settings Signed-in devices dialog, below), `reconcile` (`ReconcileDialog`, the Accounts page's Reconcile dialog), `month_picker`, `rename` (the regex description rename dialog shared by Transactions and Import) `backup` (Settings dialogs: `Password`, `PathPrompt`, `RestoreDialog`, `DeleteDialog`), `undo` (`UndoDialog`, the Settings Undo… list), and `export` (the Import page's Export transactions dialog, Ctrl+E: From/Until/File boxes over `txn_core::export::ExportForm`; writes the file directly like Save copy, path follows `DateRange::file_name` until typed into). `pages/mod.rs` has `ListFilter` (`/` filter) and `move_selection` |
| `editor.rs` | `EntryEditor` (Entry page and Transactions edit dialog; `part_of_repeat` adds the "Part of the repeat …" note under Date for an occurrence), and `RepeatEditor` (Repeats page → Edit; the Repeat field is the unit Day..Year, no Never; no date, the start is fixed), which wrap `txn_core::EntryForm`/`RepeatForm` behind the `FormEditor` trait. `FormEditor::note_after` takes the app's `today` (the repeat note); `render_form` takes it too |
| `help.rs` | The `?` help: `Key { keys, does, footer }` lists per page/Summary part (`page_keys`, `sections`, `GLOBAL`), `footer(&keys)` (builds the footer from the entries that carry a footer text, plus `? help`), `can_open(app)` and `HelpOverlay` (scroll, `max_scroll` set while drawing) |
| `fields.rs` | Name autocomplete for category and account fields |
| `text.rs` | Text and date input editing (cursor stays at the end; Backspace; Ctrl+U clears) |
| `prompt.rs` | One-line name prompt (add or rename a category, rename an account) |
| `settings.rs` | Device-only `settings.toml` in `<config dir>/txn-tui/`: `remember_server` / `remember_username` (the old `remember_host` is read as a fallback; old `start_page`/`sync_minutes` keys are ignored) and `devices = {json}` (`RememberedDevices`: the "Remember this device" tokens per server + username, one JSON line; `remember_device`/`forget_device` save). Never a password or an authenticator key. Lenient `key = "value"` parser |
| `draft.rs` | Import draft persistence, one file per server + username: `DraftStore::for_user(dir, &ServerUrl, username)` → `<config dir>/txn-tui/import-draft-<host>-<user>-<fnv1a hash>.json` (username lower-cased; the FNV-1a hash is stable across Rust versions, don't change it); an unreadable file is moved to `.json.bad`. `DraftStore::new(dir)` (plain `import-draft.json`) is test-only |
| `ui/` | ratatui drawing, one file per page plus `form.rs` (transaction and repeat forms) and `signin.rs` (the sign-in screen, takes `&SignInScreen`). `ui/mod.rs` has the shared layout, tabs, status line and dialogs |
| `test_support.rs` | Unit-test fixtures: `key`/`ch`/`ctrl`/`alt` key events, `today`, sample `data()` snapshot, `with_suggestion()`/`with_suggestions()` (one/two repeat suggestions) |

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
  (with confirmation); no `n`. Tab/Shift-Tab switch only while there are suggestions (below). Edit Repeat: Tab/Shift-Tab fields, ←/→ or
  Space on Repeat changes the unit, Ctrl+S or Enter on Save saves (`Command::UpdateRepeat`),
  Esc cancels; saving replaces the upcoming transactions (`messages::repeat_updated`).
- Suggested repeats (Repeats page): `Snapshot::repeat_suggestions(today)` (dismissed ones already left out) is drawn
  by `ui/repeats.rs::render_suggestions` under the table only when non-empty: panel `SUGGESTIONS_TITLE (n)`, the wrapped
  dim `SUGGESTIONS_HINT`, the key line `m MAKE_REPEAT_BUTTON · x DISMISS_SUGGESTION_BUTTON`, one `describe_suggestion`
  line each (height capped at half the column, at least 6). `RepeatsPage::focus` (`RepeatsFocus::Table`/`Suggestions`,
  Tab/Shift-Tab, `suggestions_focused`) and `suggestion` (selection); `App::set_data` calls `clamp_suggestions`, which
  returns focus to the table when none are left. Focused: ↑↓/PgUp/PgDn/Home/End select, `m`/Enter sends
  `Command::AcceptSuggestion(s)` (`Client::accept_suggestion(&s.accept())` → `Outcome::SuggestionAccepted`,
  `messages::suggestion_accepted`), `x` sends `Command::DismissSuggestion(s)` (`dismiss_suggestion(&s.key())` →
  `Outcome::SuggestionDismissed`, `messages::suggestion_dismissed`); no confirmation, both reload the snapshot, errors
  are the usual error status. `help.rs`: `repeats_keys` (footer `SUGGESTIONS` keys while focused, `TO_SUGGESTIONS` Tab
  entry while there are some) and a "Repeats · Suggested repeats" overlay section.
- Two-factor sign-in code step (`SignInStep::Code`, drawn by `ui/signin.rs::render_code`): "Authentication code" box
  (6 digits or a recovery code, checked by core `parse_code`; a bad one shows `CODE_MISSING`/`CODE_INVALID` and sends
  nothing) and the "Remember this device for 30 days" tick box. Tab/↑↓ switch, Space ticks, Enter signs in, Esc goes
  back to the password step (`SignInAction::Back`: main drops the `Challenge`; the typed password is cleared, the
  username kept), Ctrl+C quits. `main.rs::sign_in` keeps the `Challenge` + `ServerUrl` in `Pending`. Errors:
  `WrongCode` keeps the step and clears the code, `SignInAgain` returns to the password step with its message,
  other errors (429/503) show their text. `Verified.device` is saved with `Settings::remember_device` under the
  client's username; `recovery_codes_left` becomes the first status (`messages::recovery_codes_left`). If a stored
  token still got a challenge, it is forgotten locally. Sign out keeps the token.
- Settings → Two-factor sign-in (`SettingsItem::TwoFactor`, after Change password; key `t` or Enter on the item; the
  item title shows `messages::two_factor_status` once `SettingsPage::two_factor` is loaded, which `run_session` does
  at launch with `Command::LoadTwoFactor`, best effort). `t` opens `TwoFactorDialog` at once and returns
  `Command::LoadTwoFactor` (status "Loading…" until it arrives). Steps (`pages/two_factor.rs`, drawn by
  `ui/two_factor.rs`): **List** (status, remembered devices with ↑↓ selection, this device marked by
  `messages::device_line`): `s` Set up…, `o` Turn off…, `n` New recovery codes…, `f`/Delete forget the selected
  device, `F` forget all, Esc closes. **Password** (masked; Enter sends `StartTwoFactorSetup`/`DisableTwoFactor`/
  `NewRecoveryCodes`, a wrong password is `WRONG_PASSWORD` and the step stays, Esc back). **Setup**: the QR code
  (`QrMatrix::half_block_lines`, black on white; quiet zone 4 if the terminal has the rows, else
  `QR_QUIET_ZONE`, else a "too small (needs W columns by H rows)" line; the key is always shown in groups of four) and
  the confirmation code box (Enter sends `EnableTwoFactor`, only a 6-digit code counts). **Codes** (shown once, in two
  columns): `s`/Ctrl+S opens a path prompt (suggested `RECOVERY_CODES_FILE_NAME`; Enter writes
  `messages::recovery_codes_file` via `Command::SaveRecoveryCodes`, which `App::complete` writes like Back up),
  Enter "I've saved them" returns to the list; Esc does nothing there so the codes can't be dismissed by accident.
  No Copy key (a terminal can't reach the clipboard; select with the mouse). `Command::forgets_this_device`
  (forget this device, forget all, turn off) makes the event loop drop the local token (`main::forget_device`).
  `q` and `?` are typed/ignored while the dialog is open.
- Settings → Signed-in devices (`SettingsItem::Devices`, after Two-factor sign-in; key `v` or Enter on the item):
  opens `pages/devices.rs` `DevicesDialog` at once and returns `Command::LoadDevices` ("Loading…" until
  `Outcome::Devices` arrives; `SettingsPage::devices_loaded`). The dialog (drawn by `ui/settings.rs`
  `render_devices_dialog`) shows `SIGNED_IN_DEVICES_HINT`, one `sessions::line` per session (local dates, this one
  first) and `NO_OTHER_DEVICES` when alone. `o` asks (`sessions::confirm_sign_out_others`; alone it is a notice
  instead), `y` sends `Command::SignOutOtherDevices` (`execute` signs them out, then re-reads the list:
  `Outcome::OtherDevicesSignedOut { ended, devices }`, status `messages::signed_out_others`), `n`/Esc goes back,
  Esc closes. The dialog swallows every other key.
- Key bindings are listed in the README's Behaviour notes (e.g. `/` filter, `R` rename,
  Ctrl+B apply to matching, Ctrl+L clear, F1–F9 / Alt+1–9 pages). Keep the README in step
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
- Automatic backups (Settings item `SettingsItem::AutoBackups` after Undo…, `a` or Enter on it): opens
  `pages/auto_backups.rs` `AutoBackupsDialog` at once ("Loading…") and returns `Command::LoadAutoBackups`
  (`Outcome::AutoBackups`, `SettingsPage::auto_backups_loaded`). Drawn by `ui/settings.rs` `render_auto_backups_dialog`
  (`AUTO_BACKUPS_HINT`, one `auto_backup::line` per backup with local dates, or `NO_AUTO_BACKUPS`; keys
  `AUTO_BACKUPS_KEYS`). ↑↓/Home/End choose; `s`/Enter opens the Back up… path prompt on top with
  `auto_backup::file_name` and sets `SettingsPage::download`, so its Enter sends `Command::DownloadAutoBackup { backup, path }`
  (`Outcome::BackedUp`; `App::finish_download` writes it and says `messages::auto_backup_saved`; Esc on the prompt goes
  back to the list); `r` sends `Command::FetchAutoBackup` (`Outcome::AutoBackupFetched`), and
  `SettingsPage::auto_backup_fetched` closes the list and opens the normal Restore confirmation (`open_restore`, shared with
  reading a file). Esc closes; every other key is swallowed.
- Edit dialog bulk scope: Ctrl+L toggles "Only this and later ones" (`TransactionsPage::only_this_and_later`,
  only while Ctrl+B "Also apply" is on; reset when the dialog opens). `apply_label` uses
  `bulk::apply_label_for` with the form as typed; saving uses `BulkEdit::plan_in` and sends
  `Command::UpdateTransactionWithMatching { scope }`.
- The Settings page is taller than a short terminal, so it scrolls: `SettingsPage::scroll` (a `Cell<u16>`, set
  while drawing since rendering takes `&App`) is moved the minimum needed to keep the selected item's title and
  note rows in view, and `▲`/`▼` scrollbar ends show only when the content is clipped.
- Theme and colours are desktop and web only (but are preserved when saving settings). The
  TUI settings page has the start page, Pie charts show the top N categories or accounts (typed digits, Enter applies), "Match the amount too for descriptions containing" (the third item; see below), a dim note that other devices' changes arrive within about 30 seconds and F12 syncs now, Change password (`p`, or Enter
  on the item), Two-factor sign-in (`t`), Signed-in devices (`v`), Back up… (`b`), Restore… (`r`), Undo… (`u`), Delete all data (`d`) and Sign out (`s`, or Enter on the item).
- The Transactions table selects `txn_core::launch_row` (today's row) the first time it is shown
  with loaded data in a session (`App::scroll_to_today_once`, run from `set_data` and page
  switching, guarded by `launch_scrolled`); later shows and syncs keep the selection. Signing in
  again builds a new `App`, so it counts as a new start.
- Import profiles: `ImportPage::set_profiles` (from `App::set_data`; a picked profile that is gone is dropped).
  `ImportFocus::Profile` (after Path, once a file is loaded): ←→ move `profile_cursor` over No profile + the profiles,
  Enter applies (`Change::Profile(name)`, a y/N first when rows are loaded, except for No profile), `d`/Delete asks
  (`confirm_delete_profile`) then `Command::DeleteImportProfile`. `use_profile`: options, skip text, default account,
  `columns_for` the file, rows loaded (`profile_applied` + the load message; a misfit is an error and focuses
  Columns). `picked` survives `reset`, and `load_text` applies it to the next file. Ctrl+P (file loaded) opens the
  `save_profile` name box (prefilled with the picked name; Enter validates, then `Command::SaveImportProfile` or a
  `confirm_replace_profile` confirmation; Esc closes); `App::complete` calls `ImportPage::profile_saved`. `ui/import.rs`
  draws the Profile line (`in use` / `Enter to use`) and the Save import profile popup.
- Import history: `ImportPage` keeps a copy of the user's transactions (`ImportPage::set_history`,
  called by `App::set_data` on every load, sync and reload) and hands it to its `ImportSession`
  (`set_history`) when rows are loaded and when a draft is restored (history isn't in the
  draft). `load_rows` reports `messages::filled_from_history`; the first data after restoring a
  draft appends it to the "Restored…" status. The preview shows History accounts and categories
  like the default account (cyan) plus a grey `messages::FROM_HISTORY` label.
- Import transfers: `ImportFocus::Transfers` (after Answer, only while `transfer_offers()` is non-empty):
  ↑↓ `transfer_selected`, Enter/`k` `keep_one_transfer` (`transfer_kept`), `b`/Delete `keep_both` (`BOTH_KEPT`;
  focus moves to Rows when none are left), `a` `keep_all_transfers` (`transfers_kept`). `loaded_message` adds
  `transfers_found`. `ui/import.rs::render_transfers` draws the panel between the rows to fix and the preview.
- F12 (`app::SYNC_KEY`) is checked before dialogs and pages and returns `Command::Sync`
  (reloads the snapshot and the settings, reports `txn_core::sync::SYNCED`; `Outcome::Synced`
  carries the `SettingsResponse`, which `App::complete` applies). `Command::Reload` is the silent
  version used at launch and by polls. A reload only calls `set_data`, which must never close forms
  or dialogs, only clamp selections.

- Budgets: Categories page `b` opens `pages/budget.rs` `BudgetDialog` (Amount, From month with ←→ and `[ ]`,
  Save, then the category's history with Remove; Tab/↑↓ move, Enter or Ctrl+S saves, Enter/Delete on a history line
  removes it, Esc closes) over `txn_core::budgets::BudgetForm`; `Command::SetBudget` (`Outcome::BudgetSaved`,
  `messages::budget_saved`) closes the dialog on a save but not on a removal. The Categories table has a Budget
  column (`budgets::current`). Summary's Month table adds Budget, Left, YTD Budget and YTD Left after All Time when
  `Details::shows_budgets`, dropped when the area is too narrow (see `Columns::fit`); the Jan-Dec grid colours a budgeted month's
  text green/red by `BudgetProgress::role` (no fill) (also the Total row). Summary draws the Budgets panel (block bars) under
  the Accounts table only when it has room for a bar and the total line.

- Category groups: the Categories table lists `groups::category_rows` (group rows bold, Budget column
  `budgets::group_current`). `g` on a category opens a prompt (`CategoriesPage::group`, prefilled by `GroupForm::new`;
  Enter sends `Command::SetCategoryGroup`, blank = no group). On a group row `r`/Enter renames (`group_rename`,
  `Command::RenameGroup`), `b` opens `BudgetDialog::for_group` (`Budgeted::Group`, `Command::SetGroupBudget`), `d`
  confirms `confirm_delete_group` then `Command::DeleteGroup`. Statuses come back as `Outcome::GroupChanged(text)`;
  `CategoriesPage::saved(command)` closes the prompt/dialog. Summary: `SummaryPage::open_groups` and `rows(details,
  section, data)` (`Details::grouped_rows`) feed both tables, `selectable_count`/`row_count`; Enter or Space on a group
  row of the Month table toggles it; cells use `Line::label()` and budgets `Snapshot::budget_book()`.

- Low balance: Accounts page `l` opens `pages/low_balance.rs` `LowBalanceDialog` for the highlighted account (one
  "Warn below" box over `txn_core::lookahead::LowBalanceForm`, prefilled; typing edits it, so letters aren't shortcuts;
  Enter or Ctrl+S saves, a bad amount is an error status and the dialog stays; Esc closes); `ui/accounts.rs::render_low_balance`
  draws it (hint, `LOW_BALANCE_UNTRACKED` for an untracked account). `Command::SetLowBalanceLimit { account, change }` →
  `Outcome::LowBalanceSaved` (`messages::low_balance_saved`), closes the dialog. `ui/lookahead.rs::warning_lines` (title +
  `LowBalanceWarning::text` lines, red) is drawn under the Days line from `Lookahead::warnings`, and cells where
  `Lookahead::is_low` are red bold (`LOW_BALANCE`). Summary draws the same lines above the month line from
  `Snapshot::low_balance_warnings(today, app.lookahead.days)` (nothing when empty).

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

- Net worth (`ui/summary.rs::render_net_worth`): inside the Balances part, right of the accounts table with the chart,
  `Snapshot::net_worth(app.today)` as one Braille line (`series_color(0)`) titled `NetWorth::title()` with `NetWorth::line()`
  as the bottom title; x labels are the first and last `NetWorth::label`, y labels `compact_dollars`. With both charts open
  they are stacked when the area has `STACKED_CHARTS_HEIGHT` (20) rows, else side by side (the 12-row tall layout); either
  takes the whole area when the other is folded. Nothing to chart → `empty::net_worth`. No hover in a terminal.
- Summary folding (`UserSettings::folded`, saved per user): `SummaryPart::section()` maps Balances/Month/Year to the
  `SummarySection` of the same name; `next_open(forward, settings)` skips folded parts. `SummaryPage::handle_key` takes
  `&UserSettings`: `f` folds the focused part (`SettingChange::Folding`, focus moves to the next open part), `u` unfolds every
  section (`unfold_all`, `Handled` without a save when nothing is folded), Tab/Shift+Tab skip folded parts. These return
  `Reaction::Run(Command::SaveSettings { whole settings, change })`; `Folding`/`ChecklistHidden` have no status message
  (`Outcome::message` is `None`), `App::preferences` changes when the save succeeds. `SummaryPage::focused(settings)` is the part
  to draw and key: `page.part` unless folded (by `f`, Settings or a sync from another device, since `apply_settings` replaces
  `preferences`), then the next open one, `None` when all three are folded: the page then draws just
  `messages::ALL_PARTS_FOLDED` and only month keys, `u` and `q` work. Folded parts show as `▸ Month` in the parts line; the tall
  layout leaves a folded Balances part out; inside Balances a folded Chart, Net worth or Budgets is not drawn (no key for these three, only
  the Settings item). Footer hints end with `f fold · u unfold all` (`messages::FOLD_KEYS`).
- Settings item `SettingsItem::FoldedSections` (after the amount words): title `FOLDED_SECTIONS_LABEL: folded_sections(..)`,
  a row of six `[x] Label` boxes, then the hint. ←/→ move `SettingsPage::fold_cursor` over `SummarySection::ALL`, Space or
  Enter toggles that section and saves at once (`SettingChange::Folding`); letters stay page shortcuts. Its title and box row
  are the rows kept in view when scrolling.
- Upcoming days (`UserSettings::upcoming_days`, `SettingsItem::UpcomingDays` after the folded sections): `SettingsPage::upcoming_input` (`format_upcoming_days`, blank = no limit). Digits and Backspace edit it while selected; other letters stay page shortcuts. Enter runs `parse_upcoming_days` (an error goes to the status, the text is kept); a changed value returns `Reaction::SetUpcomingDays` -> `Command::SaveSettings` with `SettingChange::UpcomingDays` (status `messages::upcoming_days_set`). Esc restores the saved value. `show_upcoming_days` refreshes the box on sign-in, restore and `apply_settings` (not while it is selected); `ui/settings.rs` draws "label [days] days" plus "Enter to apply" while it is pending, else the hint. `ui/entry.rs` titles the Upcoming panel `messages::upcoming_heading(days)` and lists `Snapshot::upcoming(today, days)`.
- Settings item `SettingsItem::TrackNewAccounts` (after the folded sections): `[x] TRACK_NEW_ACCOUNTS_LABEL` and the hint.
  Space or Enter flips `UserSettings::track_new_accounts` and saves at once (`SettingChange::TrackNewAccounts(on)`, status
  `messages::track_new_accounts_set`); letters stay page shortcuts.
- Section line: `ui/details.rs` draws `Details::section_line(section, &budgets)` over each section's heading row of the Month
  table (`render_section_lines`: a `Clear` + `Paragraph` over the whole row at the heading's screen row from the table's
  offset, because a cell is only as wide as its column). Pieces joined by `SECTION_LINE_SEPARATOR`, coloured by `role_style`
  (the total plain).
- First-run checklist (`ui/summary.rs::checklist_lines`): while `Checklist::visible(&data, &preferences)` a "Getting started ·
  N of 3 done" panel tops the Summary page (every part). Each step is `✓`/`☐` + title; unfinished steps add the help
  (wrapped by `wrap_words`) and `Go to Entry (F2) · Go to Accounts (F6)` (`messages::checklist_go_key` with `Page::index() + 1`).
  Terminals under 30 rows get titles only, under 14 none. `h` (Summary page, only while it shows) sets `checklist_hidden`
  and saves (`SettingChange::ChecklistHidden`); the last panel line shows `h Hide this`.

- Empty states (`ui/mod.rs::empty_text`, `render_empty`, `go_hints`): every empty table/list/panel draws a `txn_core::empty::*`
  text, dim and wrapped, inside the panel (under the header). When its `pages` is non-empty the page keys follow:
  `Go to Entry (F2) · Go to Import (F8)` (`messages::go_to_page_key`, `F{Page::index()+1}`, shared with the checklist). A filter
  that hides everything has no pages and names the clear key (Transactions: "Press / for the filters (Ctrl+U clears a box)",
  Categories: "Press / then Ctrl+U to clear the filter"). Places: Summary Balances table, chart, Budgets panel and the Month/Year
  tables (a 4-row note under them when income and debit have no lines), Entry Balances / Today's / Upcoming, Lookahead,
  Repeats, Categories (plus the `own_categories` note under the rows), Accounts Balances by day, Transactions, Import preview
  (no rows). Summary's Budgets area draws `empty::budgets` (title `BUDGETS_TITLE`) when there are no budgets, unless the
  Budgets section is folded.
- Help overlay (`?`): `App::help: Option<HelpOverlay>`. `App::handle_key` opens it when `?` is plain and `help::can_open`
  (no question or dialog, no text box: Entry only on Repeat/Save/cleared boxes, Settings not on the pie or amount-words
  box, Transactions only with the table focused, Categories/Accounts not while filtering, Import not on Skip/Default/Answer
  and on the path box only while it is empty, Summary not in the month prompt). While open: Esc or `?` close, ↑↓ scroll a
  row, PgUp/PgDn 10, Home/End; F12 and Ctrl+C still work, a page key (F1-F9, Alt+1-9) closes it and switches, every other
  key is ignored. `ui::render_help` draws the page's sections (`help::sections`: Summary titles its part, Transactions adds
  its filter keys, Import lists every focus) and "Everywhere" over the body.
- Footers: `ui::hints` returns the overlay's close hint, or, where `can_open` is true, `help::footer(&page_keys)` for Summary
  (per focused part), Lookahead, Repeats, Categories, Accounts and Transactions (only entries with a `footer` text appear, so
  the footer and the list can't drift), or the old per-field/item hint plus `· ? help` for Entry, Settings and Import. Dialog,
  prompt and filter-typing hints are unchanged and don't mention `?`. The Summary footer plus the global prefix is at most 100
  columns (tested). Add a key to the page's list in `help.rs`; give it a `footer` text only if it belongs in the footer.

## Tests

`cargo test -p txn-tui` (also part of the root `cargo test`). These are unit tests only,
with no server or database (`execute` itself is covered by `txn-client`'s tests). File-based
tests (settings, drafts) use `tempfile`.
