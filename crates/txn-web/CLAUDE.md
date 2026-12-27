# txn-web

Browser interface: yew 0.23 (client-side rendering), compiled to `wasm32-unknown-unknown`
with **trunk**. It talks to `txn-server` over `/api` and depends on `txn-core` **without**
the `db` feature, so it reuses all the core logic but not `Store`.

It isn't a default workspace member. Commands:

```sh
cargo test -p txn-web                                        # host tests of src/state
cargo clippy -p txn-web --target wasm32-unknown-unknown -- -D warnings
cd crates/txn-web && trunk build                             # → dist/, served by txn-server
cd crates/txn-web && trunk serve                             # dev on :8080, proxies /api → :3000
cd crates/txn-web/e2e && npx playwright test                 # browser tests, see e2e/README.md
```

`e2e/` holds Playwright tests (TypeScript, own `package.json`): sign in, add a transaction,
Summary and every page at desktop and phone width (no sideways scroll, every `table.sheet`
header on its table), and the Details tooltip. `global-setup.ts` builds, copies the
`txn_e2e_template` database into a throwaway one, starts `txn-server` on :3100 and seeds data
(`seed.ts`). When you add a page or a scrolling box, these catch a header left out of the
`top: 0` list in `style.css`; run them after layout changes.

## Architecture: `state` (pure) vs `ui` (yew) vs `http`

- **`src/state/`**: all page logic and request building, with **no browser APIs**, so it
  runs in ordinary host tests. Each page has a state module (`entry`,
  `categories`, `accounts`, `transactions`, `import`, `export` (Import page's Export
  transactions: `ExportState` over core's `ExportForm`, keeps the last `ExportError` to
  highlight its date box), `summary` (`SummaryState { month, chart, details }`: the page's ONE month, shared by the balances, chart, Budgets panel and the Details part; `SummaryAction::Details(DetailsAction)`), `details` (`DetailsState { view, scope }`, no month, with `DetailsAction::{View, ShowAll}`: the Category | Account toggle
  (`aria-pressed` buttons from `view_buttons()`) and the "Show all categories/accounts"
  checkbox (`RowScope`; both tables list `DetailsState::rows`; `details(data, today, month)`); held in the Summary page's `use_state`, so it
  survives syncs but resets on leaving the page, like the month; section header cells use core's
  `Details::first_column_heading`, e.g. "Debit · Category"), `lookahead`,
  `settings` (`SettingsEdit` (`Theme`, `StartPage`, `PieSlices`, colours) + `edited` on the user's `UserSettings`,
  `save_message` (status after saving an edit: `pie_slices_set(n)` or `SETTINGS_SAVED`),
  `PieSlicesSetting` (typed text + error of the "Pie charts show the top [N]" input; `follow(n, editing)` adopts a count changed on another device unless the input has focus) and
  `pie_slices_commit` (`Save`/`Unchanged`/`Invalid`), `appearance_cache`,
  `AmountWordsSetting` (typed text + error of the "Match the amount too for descriptions containing" input over core's `parse_amount_words`; `follow(words, editing)` like the pie box) and `amount_words_commit` (`Save`/`Unchanged`/`Invalid`); `SettingsEdit` is no longer `Copy` (`AmountWords(Vec<String>)`), `save_message(&edit)`,
  `PasswordForm` for Change password with `PasswordOutcome`, `LEGACY_STORAGE_KEYS`),
  `budgets` (`BudgetDialog` over core's `BudgetForm` for the Categories page's Budget… dialog: `open` (None for "Start"), `set_amount`, `pick_month(MonthAction)`, `save()`/`call(change)` -> `BudgetCall { request, message }` (`ApiRequest::set_budget`, `messages::budget_saved`), `refuse`, `history(&Snapshot) -> HistoryRow { label, removal }`; `bar_style` for the Summary bars; `CategoryEditor::budgeting` holds it; `format::role_class` maps a `ColorRole` to the `pos`/`neg`/`flat` cell fill class, `format::text_class` to the `text-good`/`text-bad` text colour),
  `low_balance` (Accounts page's Low balance… dialog: `LowBalanceDialog { form: LowBalanceForm, name, tracked, error }` with `open(account, data)`, `title()`, `note()` (`LOW_BALANCE_UNTRACKED` for an untracked account), `set_limit`, `save() -> LowBalanceCall { request, message }` (`ApiRequest::set_low_balance_limit`, `messages::low_balance_saved`; blank removes), `refuse`; `warning_lines(data, today, days)` for the Summary panel, `table_warning_lines(table, data, today)` and `cell_class` (`"low"`) for Lookahead. The Lookahead page's `LookaheadState` is kept by `SignedInApp` (prop `state`) so Summary (prop `lookahead_days`) warns for the same window; `ui/lookahead.rs::low_balance_list` draws the list on both pages, hidden when empty),
  `backup` (Settings' Back up / Restore / Delete all data: `backup_file(&Backup, today)` -> `BackupFile { file_name, json, message }`, `read_backup(text)` (core's `BackupError` text), `restored_status`, and `PasswordDialog { kind: DialogKind::{Restore(Rc<Backup>), DeleteAll}, prompt, password, error, busy }` with `can_confirm`, `begin() -> Option<ApiRequest>`, `failed(&ApiError) -> session_lost`: a 401 `BAD_LOGIN` keeps the dialog with `WRONG_PASSWORD` and clears the password, 429 and other errors show their text, any other 401 is a lost session),
  `auto_backups` (Settings' Automatic backups… dialog: `AutoBackupDialog { backups, busy: Option<(AutoBackupId, AutoBackupAction::{Download, Restore})>, error }` with `loading`, `loaded`, `rows(offset) -> AutoBackupRow { id, line }`, `empty_note` (`NO_AUTO_BACKUPS`), `backup(id)`, `begin(id, action) -> Option<ApiRequest>` (`GET /api/backups/automatic/{id}`), `finished`, `failed(&ApiError) -> session_lost` (404 drops the row); `list_request`, `download_file(&Backup, &AutoBackup, offset) -> BackupFile` (`auto_backup::file_name`, `auto_backup_saved`)),
  `undo` (Settings' Undo… dialog: `UndoDialog { points, chosen, busy, error }` with `loading`, `loaded`, `rows(now) -> UndoRow { id, label, time, since }`, `empty_note` (`NO_UNDO`), `choose`, `back`, `confirm_text(now)` (`confirm_undo`), `begin() -> Option<ApiRequest>` (`POST /api/undo/{id}`), `failed(&ApiError) -> session_lost` (404 drops the point); `list_request`, `undone_status`),
  `signin` (`SignInState` over core's `SignInForm` with no Server field: `server` stays
  empty and `first_focus` replaces `first_empty_field`; the two-factor code step is
  `code_step() -> Option<&CodeStep>` (challenge + core's `TwoFactorForm`): `challenged` (drops the
  typed password), `edit_code(CodeEdit)`, `submit_code() -> Option<TwoFactorVerify>`,
  `code_failed(&ApiError)` (401 `WRONG_CODE` keeps the step and clears the code, 401
  `SIGN_IN_AGAIN` returns to the password step, neither is a lost session), `back`;
  `Screen` = sign-in page or app (`App { status, username, settings }`) with the transitions
  `signed_in(username, settings, restored, recovery_codes_left)`/`session_lost`/`after_sign_out`,
  remembered JSON),
  `two_factor` (Settings' Two-factor sign-in panel: `TwoFactorDialog { flow: Flow::{SetUp, TurnOff, NewCodes}, step }`
  with `begin() -> Option<Call { request, reply: Reply }>`, `setup_received`, `codes_received`, `turned_off`,
  `failed(&ApiError) -> session_lost` (401 `BAD_LOGIN` = `WRONG_PASSWORD`, kept like `PasswordDialog`),
  `scan()` (`Scan { key, qr: Result<QrImage, String> }`; `qr_image` makes one SVG path from core's `QrMatrix`
  with a 4-module border), `codes()`/`copy_text`/`file_text`; `status_line`, `device_rows`, `forget_request`,
  `forget_all_request`, `forgot_status`),
  `sessions` (Settings' Signed-in devices panel over core's `txn_core::sessions`: `device_rows(devices, offset) -> DeviceRow { line, current }`
  (`sessions::line`, dates at the given `FixedOffset`; the UI passes the browser's local offset), `list_request` (`GET /api/sessions`),
  `sign_out_others_request` (`DELETE /api/sessions`), `can_sign_out_others`, `confirm_text` (`confirm_sign_out_others`, `None` when alone),
  `signed_out_status(ended)` (`signed_out_others`)),
  `sync` (`LoadTracker` tickets so stale loads never overwrite newer data; `SyncKind`
  Manual/Auto/AfterSave decides the status message, Auto = silent reload; `poll_outcome(&mut VersionTracker, result, today) -> PollOutcome { needs, clear_error, show, session_lost }`
  turns a `GET /api/version` answer into actions, `VersionTracker` is core's `SyncTracker`),
  `suggest` (`Suggest` open/highlight state and `Key` handling for the name
  suggestion list), `pie` (SVG geometry of the Details pies: `slice_path` annular sectors in a
  200x200 viewBox, clockwise from 12 o'clock, full ring = two circles with `evenodd`;
  `pie_point` maps a pointer in the drawn svg to `Pie::slice_at` coordinates; the hover tooltip
  is core's `Slice::tooltip`; `DetailsSection` gets the user's `pie_slices` as a prop (not in
  `Ctx`) and calls `Section::pie(limit)`; the combined "Everything else" slice/legend swatch
  (`rest`) is coloured `format::slice_color` = `var(--pie-rest)` (grey, set in both dark
  blocks of `style.css`), shown by `ui/details.rs` `PieFigure` on pointer move or tap.
  It measures the svg through a `NodeRef`: yew delegates events to the app root, so
  `event.current_target()` is not the svg. A touch `pointerleave` doesn't hide it), plus `month`, `rename`, `repeats` (`RepeatEditor` over core's `RepeatForm` for the Repeats page's Edit Repeat dialog: `RepeatAction`, `save_request` = `update_repeat`, `note(today)`; `repeat_header`; `delete_prompt` = `confirm_delete_repeat` with `Snapshot::repeat_upcoming`; Suggested repeats: `suggestion_rows(data, today) -> SuggestionRow { suggestion, text }` over `Snapshot::repeat_suggestions` (`describe_suggestion`), `accept_request`/`accepted_status` (`ApiRequest::accept_suggestion`, `suggestion_accepted`), `dismiss_request`/`dismissed_status` (`ApiRequest::dismiss_suggestion`, `suggestion_dismissed`)), `reconcile` (`ReconcileDialog { form, error, step: Step::{Setup, Ticking(Reconcile)} }` over core's `ReconcileForm`/`Reconcile`: `ReconcileAction`, `apply(action, &snapshot)`, `refresh` after a sync, `finish_request` (`ApiRequest::reconcile`, only when `can_finish`), `finished(count)`; the form is kept on Back), `chart`, `colors`, `theme`, `pages`, `status`,
  `format`, `error`).
- **`src/state/api.rs`**: re-exports `ApiRequest`, `ApiError` and `Method` from
  `txn_core::api::request` (shared with `txn-client`; the builders and their tests live
  there). `ApiError::is_unauthorized()` = status 401; a 401 whose message is `BAD_LOGIN`
  (wrong current password) is not a lost session.
- **`src/http.rs`**: the only code that sends requests (gloo-net `fetch`). Keep it minimal.
- **`src/ui/`**: thin yew function components that render state and forward events.
  - `ui/signin.rs`: Username, Password, Remember me (same origin, so no Server field).
    Submitting sends `POST /api/session` (`SignInResponse`), then `GET /api/settings`;
    failing either fails the sign-in, so the app never runs on settings that aren't the
    user's. A `SignInResponse::TwoFactor` challenge swaps the form for the code step
    ("Authentication code" with `autocomplete="one-time-code"`, "Remember this device for 30
    days", Sign in / Back) that sends `POST /api/session/two-factor`, then loads the settings;
    after a recovery code the status says how many are left. The device token is the
    `HttpOnly` `txn_device` cookie the server sets and reads: the web never sees or stores it.
  - `ui/two_factor.rs`: `TwoFactorSection`, the Settings "Two-factor sign-in" panel (between
    Change password and Sign out): status line, Set up… (when off) or New recovery codes… /
    Turn off… (when on), the remembered devices (`device_line`, this device marked) with Forget /
    Forget all, and one `Modal` for the dialog. Set up: password -> QR (inline SVG, black on white,
    drawn by `qr_view`) + `format_secret` key + code -> the recovery codes (Copy via
    `navigator.clipboard`, Save to file… via `download`, "I've saved them"); Esc/Cancel can't
    close the codes step. The status is fetched on mount and after each change (`refresh` counter).
  - `ui/sessions.rs`: `SessionsSection`, the Settings "Signed-in devices" panel (after Two-factor sign-in, before Sign
    out): `SIGNED_IN_DEVICES_HINT`, one `device-row` per live session (this browser first, marked "this device"; rows stack
    on phones like the remembered devices), `NO_OTHER_DEVICES` when alone, and **Sign out other devices** (danger,
    disabled when alone or while busy): browser `confirm` with `confirm_sign_out_others`, then `DELETE /api/sessions`, the
    status line shows `signed_out_others(n)` and the list is fetched again. Fetched on mount (`refresh` counter); any 401
    goes to `ctx.failed` (lost session).
  - `ui/app.rs`: `App` holds the `Screen`: the sign-in page until signed in, then
    `SignedInApp`, the app shell (navigation, status line, loads `Snapshot`, applies the
    theme and palette, holds Import and Export state so they survive switching pages).
    `SignedInApp` is only mounted when signed in, so no load or sync timer runs before
    that. It holds the user's `UserSettings` (a `use_mut_ref` as the source of truth plus
    a `use_state` copy for rendering); Settings changes go through `on_edit` (apply and
    `PUT /api/settings` the whole settings; `SETTINGS_SAVED` or the error in the status
    line) or `on_preview` (apply only, used while a colour picker is open; its `change`
    event saves). Sign out (Settings) sends `DELETE /api/session`.
  - `ui/settings.rs`: the Settings page and `ChangePassword` (`PUT /api/password`).
  - `ui/backup.rs`: `DataSection` (Back up and restore panel + Delete all data panel + their `Modal`). Back up = `GET /api/backup` then `download` (application/json). Restore… is a hidden-style `<input type=file accept=".json,application/json">` read with `http::read_text`, parsed with `read_backup` (errors go to the status line, nothing sent), then the password dialog; success reloads the snapshot and calls `on_restored`, which `SignedInApp` uses to re-fetch `GET /api/settings` (theme, colours apply). Delete all data uses the same dialog plus "Back up first" (runs Back up and keeps the dialog).
    **Automatic backups…** (after Undo…) opens a `Modal` like Undo… (list fetched on every open, generation counter): each row has Download (fetch, then `download`) and Restore (fetch, close the list, open the Restore `PasswordDialog` with it).
    **Undo…** (next to Restore…) opens a `Modal`: the list is fetched (`GET /api/undo`) on every open (a generation counter drops a late answer after closing), each row has Undo, which shows `confirm_undo` with Undo / Cancel; success reloads the snapshot and shows `undone`. Time uses `Local::now().fixed_offset()`.
  - Undoable changes (account merge, Rename accounts, Rename descriptions, edit dialog's Also apply with matches, category delete, repeat edit/delete, non-empty import) wrap their status in `messages::with_undo_hint`. The import batch carries `file_name` (`ImportState::import_request`).
  - Track new accounts: the Settings page's "New accounts" panel (after Matching transactions) is a
    `label.track-new-accounts` checkbox sending `SettingsEdit::TrackNewAccounts(checked)` through `on_edit`;
    `save_message` is `track_new_accounts_set(on)`. The store applies it; the web only saves it.
  - Amount words: `Ctx::rule` (`Rc<AmountRule>`, memoised in `SignedInApp` on `settings.amount_words`) is passed to `apply_label`/`save_with_matching_request` and to `ImportState::apply_with_history`/`refresh_history` (which call `ImportSession::set_amount_rule`; the refresh effect is keyed on the snapshot and the rule, so a settings change from another device reaches the import). The Settings page's "Matching transactions" panel (`ui/settings.rs`) saves on the input's `change` event. `UserSettings` isn't `Copy`: clone it.
  - Upcoming days: `state::settings::UpcomingDaysSetting` (`follow` like the pie box) and `upcoming_days_commit` (`Save(Option<u32>)`/`Unchanged`/`Invalid`), `SettingsEdit::UpcomingDays` (`save_message` = `upcoming_days_set`). The Settings page's "Upcoming Transactions" panel (`label.upcoming-days`, number input, blank = no limit) saves on `change`. `EntryPage` takes `EntryProps { ctx, upcoming_days }` from `SignedInApp` and lists `Snapshot::upcoming(today, days)` under `messages::upcoming_heading(days)`.
  - Transactions edit dialog: "Only this and later ones" checkbox under Also apply (disabled until it is ticked, reset on each Edit); `apply_label(state, data, scope)` and `save_with_matching_request(state, data, scope)` take a core `BulkScope`.
  - `ui/mod.rs`: `Ctx { data, rule, today, notify, reload, session_lost, on_go: Callback<Page> }` passed
    to every page through `PageProps`. `Ctx::submit(request, on_success)` sends a request,
    then reports and reloads. `Ctx::failed` sends any 401 to `session_lost` (back to
    sign-in with `NOT_SIGNED_IN`); the snapshot load does the same.
  - The session is an `HttpOnly` cookie set by the server; fetches are same-origin (also
    through trunk's proxy), so the browser sends it automatically.
  - Empty states: every empty table, list or panel uses core's `txn_core::empty::*` text (never a literal). `widgets::empty_note(ctx, EmptyState)` draws the text plus one `messages::go_to_page` button per page (`ctx.on_go`, the same callback as the Summary checklist, built in `SignedInApp`); `empty_row(ctx, columns, state)` wraps it in `<tr><td class="empty">`. Filter-hidden states have no pages and sit next to the page's own clear-filter control. Summary's Budgets section is drawn by `budgets_section`: when `empty::budgets` is `Some` it shows a foldable panel with that state (so the jump bar's Budgets entry works), else the bars panel or nothing.
  - `ui/widgets.rs`: pieces shared by several pages. Each other file is one page.
    `account_input`/`category_input` render `NameInput`, our own suggestion list under
    the input (`Callback<String>` for typed or picked text), never a `<datalist>`: phones
    show a datalist badly or not at all.
    `Modal` is the dialog every edit opens in (focuses the first field, Esc calls
    `on_close` unless something inside used the key, page behind stops scrolling);
    `rename_modal` is the Categories/Accounts Rename dialog. New-item forms stay on the page.
  - Summary folding, section lines and checklist: each of the six `SummarySection`s (Balances, Chart, Net worth, Budgets in `ui/summary.rs`; Month and Year in `ui/details.rs`) has a `<section class="panel" id="summary-<key>">` whose heading is `widgets::fold_heading` (a button with ▾/▸, `aria-expanded`, tooltip `fold_toggle`); folded = heading only (`.panel.folded`). Clicking sends `SettingsEdit::Fold(section, folded)` through `on_edit` (`SignedInApp` applies and PUTs the whole settings; `saves_quietly(&edit)` means no status text on success, only errors; `SettingsEdit::ChecklistHidden(bool)` likewise), so folds from another device arrive with the settings poll. The jump bar (`.jump-bar`, wraps on phones) under the month picker unfolds a folded section and `scrollIntoView`s it; `html { scroll-padding-top: var(--nav-height) }` keeps it below the sticky tab bar. Above each month table `section_line` draws `Details::section_line` pieces as spans coloured by `text_class`. `checklist_panel` (when `Checklist::visible`) is the "Getting started" panel with a button per `step.pages()` calling the `on_go: Callback<Page>` that `SignedInApp` builds from its page state, and "Hide this".
  - Net worth: `ui/summary.rs` `net_worth_section` (after the balances grid, before Budgets) titles the panel
    `NetWorth::title()`, shows `NetWorth::line()` under the heading and draws `NetWorthChart`: one SVG line through
    `Snapshot::net_worth(ctx.today)`'s totals on `state::chart::ChartGeometry` (one column per month; x labels
    `NetWorth::x_labels(NET_WORTH_LABELS)` placed by `index_ticks`), a crosshair and a `.chart-tooltip` with core's
    `NetWorth::hover(index)`; `empty::net_worth` when there is nothing to chart.
  - Category groups: `ui/categories.rs` lists `groups::category_rows` (`tr.group` rows with the group's budget,
    Budget… (`CategoryEditor::start_group_budget`, `BudgetDialog::open_group`, `ApiRequest::set_group_budget`), Rename group…
    (`renaming_group`, `rename_modal`), Delete group (browser `confirm` with `group_delete_prompt`)); every category row has
    Group… opening a `Modal` with `widgets::group_input` (suggests group names; no datalist) and `GROUP_HINT`, saved by
    `GroupDialog::request` (`PUT /api/categories/{id}/group`, status `saved_message`). Summary: `DetailsState::open_groups`
    (so `DetailsState` is `Clone`, not `Copy`), `DetailsAction::ToggleGroup`, `rows` = `Details::grouped_rows`; a group's
    first cell is a `button.group-toggle` (`aria-expanded`); budget cells read `Snapshot::budget_book()`.
  - Budgets: `ui/categories.rs` has the Budget column, Budget… button (also on "Other") and its `Modal` (Amount, `MonthPicker` for From month, history with Remove; Save closes it, Remove keeps it open). `ui/details.rs` (`DetailsSection`, rendered by `SummaryPage` below the Budgets panel with the page's month, `DetailsState` and an action callback as props; there is no Details tab, `Page::Details` is gone and a stored `details` start page reads as Summary) adds two comparison columns right after Month (headings `Compare::heading(month)`, cells `Compare::text`, coloured as TEXT (no fill) by `format::text_class(Compare::role(flow, &totals))` = `text-good`/`text-bad`/none, also on the Total row; the `pos`/`neg`/`flat` fill classes stay for other pages) and, at the end of a Debit section's row when `Details::shows_budgets`, Budget · Left · YTD Budget · YTD Left (`messages::YTD_BUDGET_COLUMN`/`YTD_LEFT_COLUMN`; Left cells show `BudgetProgress::left_text()` in `text_class(role())`). Jan-Dec cells with a budget get coloured text (no fill); the others are shaded by `state::details::shade_style`, which sets inline custom properties `--shade-light`/`--shade-dark` (`r, g, b` of `Flow::shade_color()`/`shade_color_dark()`, never red) and `--shade-alpha` on a `td.shaded`; `style.css` picks the light or dark one (the dark rule is repeated for `[data-theme="dark"]` and the `prefers-color-scheme` block). **Tooltips**: change, Budget/Left and YTD Budget/YTD Left cells (Total rows too) carry `data-tip` (text from `Compare::explain(month, &totals)` or `state::details::budget_tip` over `LineBudget::explain_month`/`explain_year_to_date`) and `aria-description`. One `pointerover`/`pointerdown` handler on `.details` finds the nearest `[data-tip]` (`tip_at`) and shows a single `position: fixed` `.cell-tip` placed by `state::details::tip_place` (centred on the cell, above it unless near the screen top, clamped to the viewport); leaving hides it for a mouse, a touch keeps it until the next tap. No `title` attribute (it would double the tooltip). `ui/summary.rs` `budgets_panel` draws CSS bars (`.budget-track`/`.budget-fill`, no SVG, so they fit phones).
  - Transactions on phones: `ui/transactions.rs` renders BOTH the `table.sheet` (in `.table-scroll.txn-table`) and a `ul.txn-cards` (one `li.txn-card` per row: date + amount coloured by `money_class`, description, `From → To` via `account_cell`, category, Delete) plus a `.sort-bar` ("Sort by" `<select>` and a direction button) from the same `TransactionView`; `style.css` hides the cards and bar by default and, inside `max-width: 700px`, hides the table instead. A card opens the same Edit dialog (`open_edit`), also on Enter/Space. The sort controls send `FilterAction::SortBy(sort_value(column))`/`FlipSort` (`state::transactions`: `parse_sort`, `direction_label`). The launch scroll keeps one `NodeRef` per layout and scrolls whichever has a box (`client_height() > 0`).
  - `ui/repeats.rs`: `RepeatsPage`, the Repeats page (sortable headers via
    `RepeatView`/`RepeatColumn`, in a `.table-scroll`), Edit in a `Modal` (status
    `repeat_updated`) and Delete (browser confirm, status `repeat_deleted` with the server's
    `removed`). Above the table, `suggestions_panel` (hidden when there are none) is a
    `.panel.suggestions` with `SUGGESTIONS_TITLE`, `SUGGESTIONS_HINT` and one `li.suggestion-row`
    per suggestion: Make repeat / Dismiss go through `ctx.submit` (reload + status; not
    undoable, so no undo hint); rows stack on phones. The Transactions edit dialog shows `state::transactions::repeat_note`
    (`messages::part_of_repeat`) for an occurrence of a repeat.
  - `ui/reconcile.rs`: `ReconcileModal`, opened by the Accounts page's "Reconcile…" button
    (mounted while open, so each open starts fresh). Step 1 uses `tracked_account_input`; step 2
    is a `.reconcile-list` (scrolls, max 50vh) of checkbox rows with Tick all / Untick all, the
    live footer, Finish (disabled until the difference is 0, with `finish_hint`) and Back. An
    effect keyed on `ctx.data` calls `refresh`. Finish sends `ReconcileResponse` → `finished(count)`.
    Transactions From/To cells use `account_cell` (trailing ✓ when cleared); the edit dialog
    (`TransactionForm` with `editing`) has "Cleared on <From>/<To>" checkboxes
    (`EntryAction::FromCleared/ToCleared`).
  - Import profiles (`state::import`): `ImportState { profiles, picked, profile_name }`; `set_profiles` (from the
    snapshot effect in `SignedInApp`, which also stores the state when the profiles changed; a picked profile that is
    gone is dropped), `ImportAction::UseProfile(Option<String>)` (reads the file the profile's way and loads the rows;
    `apply_with_history` returns `profile_applied`, and a misfit goes to `mapping_error`), `OpenSaveProfile` (name box
    starts with the picked name), `ProfileName`, `CancelSaveProfile`, `save_profile_call() -> ProfileCall { request,
    confirm }` (core `validate` text as the error; `confirm_replace_profile` when the name is taken),
    `profile_saved(&ProfileSaved)` (closes the box, picks it), `delete_profile_call() -> ProfileDelete { request,
    confirm, message }`. Choosing a file keeps the picked profile and applies it. `ui/import.rs` `profile_picker`: a
    Profile `<select>` (No profile + names; `RELOAD_PROMPT` first when rows are loaded), Save as profile… (inline name
    form; browser `confirm` before replacing), Delete profile (browser `confirm`), hint or `NO_PROFILES_YET`.
  - Import history: `ImportState::apply_with_history(action, &ctx.data.transactions)` calls
    `ImportSession::set_history` whenever an action builds a session (load rows, header,
    skip or column changes) and returns the `filled_from_history` status;
    `ImportState::refresh_history` does it for a restored draft and after every sync (an
    effect in `SignedInApp` keyed on the snapshot, which also announces the fill once for a
    restored import). History isn't in the draft. The preview shows history-filled accounts
    and categories (`from-history` cell) with the `FROM_HISTORY` label.
  - Import transfers: `ImportAction::{KeepOneTransfer(TransferKey), KeepBoth(TransferKey), KeepAllTransfers}` (save
    the draft; notices `transfer_kept`, `BOTH_KEPT`, `transfers_kept`); `refresh_history` adds `transfers_found` to its
    message. `ui/import.rs` `transfers` draws `section.panel.transfers` (a `ul.transfer-list`, no table, wraps on
    phones) after the rows to fix.
  - `ui/transactions.rs` scrolls to today once per sign-in: `state::transactions::launch_scroll`
    picks the row (core's `launch_row`) until `scrolled`, an `Rc<Cell<bool>>` owned by
    `SignedInApp` (the page unmounts when you leave it), is set by the effect that calls
    `scrollIntoView({ block: "center" })` on that row's `NodeRef`. An empty table (first load
    still running) or only future rows doesn't use it up.
  - `ui/import.rs` has the only file-saving helper, `download(name, mime, text)` (a Blob URL on a temporary
    `<a download>`), used by Save copy, Export transactions and Back up. Export needs no server
    route: it runs `ExportForm::export` on `ctx.data.transactions`.
- **`index.html`** (trunk entry, with a pre-paint script that applies the saved theme and
  colours; its favicon is the desktop app's `../txn-desktop/assets/icon.png`, bundled by
  trunk) and **`style.css`** (all styling; light and dark palettes as CSS custom
  properties).

## Browser storage

The user's settings live on the server; the browser keeps only these localStorage keys:

- `txn-web.theme` and `txn-web.colors`: a **cache** of the user's theme and colours, written
  whenever the settings load or change, read only by `index.html`'s pre-paint script.
- `txn-web.sign-in`: JSON `Remembered { server: "", username }` when "Remember me" is
  ticked, removed when it isn't; **never the password**. Older `{ host, username }` values
  still read (the host is ignored).
- `txn-web.import-draft.<username lowercased>` (`state::import::draft_storage_key`): each
  user's unfinished import.

`LEGACY_STORAGE_KEYS` (`txn-web.start-page`, `txn-web.sync-minutes`, the old shared
`txn-web.import-draft`) are removed when the app starts. Storage helpers (`stored`, `store`,
`forget`, `cache_appearance`, `forget_legacy_storage`) are in `ui/settings.rs`.

All snapshot loading in `ui/app.rs` goes through one `sync: Callback<SyncKind>` (`ctx.reload` is
`AfterSave`); the Sync button (`Manual`) also reloads the settings. Change detection: every
`POLL_INTERVAL` (30 s, a `gloo_timers` `Interval`) a `poll` calls `GET /api/version` and
`poll_outcome` says what to reload (snapshot silently via `sync(Auto)`, settings via
`fetch_settings(apply)`). The poll runs only while `document.hidden` is false (a
`visibilitychange` `EventListener` feeds a `visible` state; the effect keyed on it
starts/drops the interval and polls at once on becoming visible again, but not on first
mount). A core `SyncTracker` (`versions`) records the versions of every snapshot load (with
the local date, kept in `today_state` so `Ctx::today` follows midnight) and settings load;
after this app's own settings save, `fetch_settings(false)` re-reads only the version. A
poll's error shows once per failure streak and is cleared when a later poll succeeds if the
status line still shows it (`shown` mirrors the status). Sign-in carries the settings version
(`SettingsResponse`) into `SignedInApp`. Page state
lives in each component's `use_state` and must survive a new `ctx.data`: never reset it
in an effect keyed on the snapshot. Storage may be missing or refused, so every
access must fall back quietly to the default.

- The theme is applied as `<html data-theme="light|dark|system">`.
- Colours are applied as CSS custom properties on `<html>` (`state::colors::palette_properties`).
  **`index.html` repeats that mapping in its pre-paint script. Keep the two in step.**

## Adding a feature

1. Put the logic in `txn-core` if another UI needs it, otherwise in `state/<page>.rs`.
2. Build the request with a `txn_core::api::request` builder (the route must exist in
   `txn-server`; route list in `txn_core::api`).
3. Render it in `ui/<page>.rs`. Keep logic out of components.
4. Add tests in `src/state/tests/<page>.rs` (shared builders in `state/tests/fixtures.rs`).

## Gotchas

- Phones: `style.css` has a `max-width: 700px` block (tabs wrap; inputs at 16px so iOS
  doesn't zoom on focus; `.table-scroll` scrolls sideways). Wrap every new `table.sheet`
  in `<div class="table-scroll">` so its panel fits the screen; the balance grids sit in
  `.scroll` panels instead (a wrapper would unpin their sticky header and Date column).
  Check new layouts at phone width.
- The tab bar (`nav`) is sticky with a fixed height `--nav-height` (36px; 0 on phones, where the
  tabs wrap). Anything else that sticks to the page must use `top: var(--nav-height)`, and the bar
  sits at `z-index: 5`, under modals (10) and popups (20). `table.sheet th` sticks under it; inside
  a scrolling box it must stick at `top: 0` instead: any `overflow` (even `overflow-x` alone) makes the
  box the sticky container, so add every new scrolling box that holds a table to the `top: 0` list in
  `style.css` (`.scroll`, `.year-grid`, `.mapping-preview`, `.modal-backdrop`, `.reconcile-list`,
  `.undo-list`), or its header slides down 36px over the rows.
- chrono needs the `wasmbind` feature so `Local::now()` reads the browser clock. Use
  `Ctx::today` in components rather than calling the clock directly.
- Add any new `web-sys` API to the feature list in `Cargo.toml`.
- Anything that pulls in tokio or sqlx breaks the wasm build. Run the wasm clippy after
  changing core.
