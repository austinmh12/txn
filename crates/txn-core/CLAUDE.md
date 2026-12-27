# txn-core

The domain model and every piece of logic shared by the three interfaces, plus Postgres
storage. If two UIs need the same behaviour, it belongs here. Start with `src/lib.rs`: its
module list and re-exports are the public API.

## Features

| Feature | Enables | Used by |
|---|---|---|
| `db` (default) | `store` module: sqlx + tokio, argon2 + sha2 + getrandom (passwords, session tokens), hmac + sha1 (TOTP), aes-gcm (key encryption), data-encoding (base32/base64), subtle (constant-time compare) | server, admin, tests |
| `testing` | `testing::TestDb` (implies `db`) | dev-dependency of core and server |
| *(none)* | pure logic, no native deps, compiles to `wasm32-unknown-unknown` (incl. `qrcode` with no default features: QR matrices only) | web |

Anything outside `store`/`testing` must compile without `db`, so keep sqlx, tokio and the
crypto crates out of the other modules. Check with
`cargo clippy -p txn-core --no-default-features --target wasm32-unknown-unknown -- -D warnings`.

## Modules (`src/`)

| Module | Purpose |
|---|---|
| `model` | `Category`, `Account`, `Transaction` (with `repeat: Option<RepeatId>`, `repeat_edited`, per-side `from_cleared`/`to_cleared`, `cleared_on(account) -> Option<bool>`, `signed_amount_for(account)`), `Reconciliation { id, account, statement_date, balance }` (+ `ReconciliationId`), `Repeat` (`start`, `rule: Schedule`, `generated_through`, `next_date(today)`), `Budget { id: BudgetId, category: Category, start_month (a 1st), amount }`, `LowBalanceLimit { account: AccountId, limit: Money }`, `User` (`id`, `username`), their `*Id` newtypes (incl. `UserId`, `RepeatId`), `TransactionDraft` (with `from_cleared`/`to_cleared`, serde default)/`RepeatDraft { transaction, rule }` (names, not ids), `ValidationError` (incl. `Repeat(ScheduleError)`, `Budget(BudgetError)`, `NotOnAccount(TransactionId)`, `Unbalanced { statement, cleared }`), `OTHER_CATEGORY`/`START_CATEGORY`, `names_match` |
| `money` | `Money` (exact cents, `i64`), parsing of user input with 2-decimal rounding, `Tone` (up/down/flat colouring) |
| `forms` | `EntryForm`/`RepeatForm`: editable text state behind the Entry page, the repeat editor (Repeats page) and edit dialogs (`EntryForm::from_cleared`/`to_cleared` carry an edited transaction's marks into the draft); Save rules (`EntrySave::{One, Repeat(RepeatDraft)}`, `FormError`), `EntryForm::repeat_note(today)`, `RepeatForm::{from_repeat, to_draft, note(today)}`, `BalanceCheck`. `memo` is a plain field: typing a memo fills nothing in |
| `schedule` | Repeats: `Schedule { every, interval, until }` (`until: None` = no end), `Interval` (serde lowercase), `dates_in(start, after, through)` (at most `MAX_OCCURRENCES` = 1,000 at once), `horizon(today)` = today + `HORIZON_MONTHS` (12), `every_text()` ("every 2 weeks") |
| `matching` | Case-insensitive `find_by_name`, autocomplete (`complete`, `completions`, `suggest`), list filters |
| `suggest` | Repeat suggestions (pure, wasm-safe): `suggestions(txns, repeats, dismissed, today)` (also `Snapshot::repeat_suggestions(today)`): transactions not in a repeat, dated on or before today, grouped by `bulk::description_key` + amount; suggested when the latest `MIN_MONTHS` (3)+ fall in consecutive months, one per month, the latest in this or last month; skipped with two in one month, a blank memo, a repeat matching memo (`names_match`) and amount, or a dismissed key. Sorted by description key. `RepeatSuggestion { memo, amount, category, from, to (latest's names), start, last, transactions (oldest first) }` (`key()`, `months()`, `rule()` = monthly no end, `draft()`, `accept()`), `SuggestionKey { memo (key), amount }` (`new`, `matches`), `AcceptSuggestion { repeat: RepeatDraft, transactions }` (body of `POST /repeats/suggestions`) |
| `table` | Sorting and regex/text filtering for the transactions and repeats tables (`TransactionView`, `RepeatView` + `RepeatColumn` with `cell(repeat, today)` and `NO_END`, `TextSearch`); `account_cell(name, cleared)` (`"Checking ✓"`, `CLEARED_MARK`) for the From/To cells (the filter still matches plain names); `launch_row(rows, today)`: row index the Transactions table scrolls to at launch |
| `accounts` | Track/Untrack all (`TrackAll`), merging an account into another (`AccountMerge`, `MergePreview` also counts repeats that move or are deleted), regex bulk rename (`RenameAccounts`) |
| `balances` | Per-day running balances (`BalanceSheet`) for the Accounts page |
| `lookahead` | Lookahead page: `Lookahead::build(accounts, txns, today, days)`, tracked accounts × days from today through today + days; `parse_days`, `DEFAULT_DAYS` (14), `MAX_DAYS` (365). Low-balance warnings (pure, wasm-safe): `Lookahead::warnings(&[LowBalanceLimit]) -> Vec<LowBalanceWarning { account, date, balance, limit }>` (first day each tracked account with a limit ends **below** it, equal is fine, column order; `text(today)` = `messages::low_balance_warning`), `is_low(row, column, limits)` (cell colouring), `limits(limits)` (per column), `limit_for`, `is_below`. Summary: `Snapshot::low_balance_warnings(today, days)` (days = the app's current Lookahead days). Dialog: `LowBalanceForm { account, limit }` (`new(account, limits)` prefills, `to_change() -> Result<LowBalanceChange, LowBalanceFormError>`: blank = `None`, negative allowed). Texts in `messages/low_balance.rs`: `LOW_BALANCE_TITLE`, `LOW_BALANCE_BUTTON`, `LOW_BALANCE_LIMIT_LABEL` ("Warn below"), `LOW_BALANCE_LIMIT_HINT`, `LOW_BALANCE_UNTRACKED`, `LOW_BALANCE_BAD_AMOUNT`, `low_balance_title(account)`, `low_balance_saved(account, limit)`, `low_balance_warning(..)` |
| `summary` | `Month` (`contains(date)`, `previous`, `add_years`, …), start and end balances per tracked account (`MonthSummary`), month picker helpers |
| `checklist` | Summary page's first-run checklist (pure, wasm-safe): `Checklist::build(&Snapshot)`, `steps() -> [Step; 3]` (`Step { kind: StepKind, done, title, help }`, `pages()`), `all_done()`, `done_count()`, `progress()` (`"1 of 3 done"`), `Checklist::visible(&Snapshot, &UserSettings)` (some step unfinished and not `checklist_hidden`). `StepKind::{Account (any tracked account; → Accounts), StartingBalance (any Start-category transaction; → Entry), Transactions (any other transaction; → Entry, Import)}` with `ALL`, `title()`, `help()`, `pages() -> &'static [StartPage]`. Texts in `messages` |
| `empty` | What an empty table, list or panel says and where to go next (pure, wasm-safe). `EmptyState { text: &'static str, pages: &'static [StartPage] }` (`new`, `note` = no pages). Two kinds: nothing at all (text says what to do, `pages` lead there: desktop/web one `messages::go_to_page` button each, terminal `go_to_page_key`) and a filter hides everything (`"No … match the filter"`, no pages; the UI adds its own clear-filter control). Call only when the drawn list is empty; the data decides the kind. `transactions(&Snapshot)` (none → Entry, Import; else filter), `accounts(&Snapshot)` (none → Entry; else filter), `tracked_accounts(&Snapshot)` (Entry Balances, Lookahead, Summary Balances: no accounts → Entry, none tracked → Accounts), `balances_by_day(&Snapshot)` (no transactions → Entry, Import; else `tracked_accounts`), `details(&Snapshot)` (Summary category/account tables), `chart(&Snapshot, not_charted)` (no tracked account → `tracked_accounts`, else the UI's `NOT_CHARTED_*`), `categories()` (filter only: built-ins always exist), `own_categories(&Snapshot) -> Option` (only Other/Start → Entry; a note under the list), `repeats()` (→ Entry), `budgets(&Snapshot) -> Option` (no budget entry above 0 → the Summary Budgets panel shows this, foldable, → Categories; `None` → `Snapshot::budgets_panel` as before, hidden in a month none applies to), `on_date()`, `upcoming()` (Entry lists), `import_not_loaded()`, `import_no_rows()`. Already-core notes stay where they are: `messages::NO_UNDO`, `NO_BUDGET_HISTORY`, `Reconcile::empty_note` |
| `net_worth` | Summary's Net worth chart (pure, wasm-safe): `NetWorth::build(accounts, txns, today)` / `Snapshot::net_worth(today)` → `points: Vec<NetWorthPoint { month, taken, total }>` oldest first, one per month from max(first transaction's month (at most this month), today − `NET_WORTH_MONTHS` (24) + 1) through today's month; tracked accounts only; `taken` = the month's last day, today for the current month (later-dated transactions not counted); empty with no tracked account or no transactions (`empty::net_worth`: no tracked → `tracked_accounts`, else no transactions → Entry, Import). `totals()`, `axis()` (`chart::Axis::fit`), `title()` (`messages::net_worth_title`, "Net worth · Jan 2025 – Dec 2026"), `line()` ("$12,345.67 now · ▲ $2,000.00 since Jan 2025"), `hover(i)` ("End of Nov 2026: … · ▲ $200.00 vs Oct 2026", "Today (12/19/2026): …"), `label(i)` ("Jan 2026"), `x_labels(max)` (evenly spread, both ends; UIs pass `NET_WORTH_LABELS` = 6), `index_at(fraction)`. Texts in `messages/net_worth.rs` (`NET_WORTH_TITLE`, `NET_WORTH_HINT`, `net_worth_month`, `net_worth_title`, `net_worth_point`, `net_worth_line`). Section `SummarySection::NetWorth` (key `net_worth`, label `NET_WORTH_TITLE`), after Chart |
| `groups` | Category groups (pure, wasm-safe): `CategoryGroup { id: CategoryGroupId, name, categories: Vec<CategoryId> }` and `GroupBudget { id: GroupBudgetId, group, start_month, amount }` live in `model`. `group_of(groups, category)`, `find_group`, `category_rows(categories, groups, filter) -> Vec<CategoryRow::{Group(&g), Category { category, grouped }}>` (Categories page: groups mixed alphabetically with ungrouped categories, members indented under their group; a group shows when its name or a member matches the filter), `CategoryRow::label()` (`group_row_label` "Food (2 categories)", `member_label` with `MEMBER_INDENT` NBSPs), `GroupForm { category, name }` (`new` prefills, `to_change() -> CategoryGroupChange` trimmed, blank = `None`). `Named` for `CategoryGroup`. Summary: `Details::grouped_rows(section, scope, categories, accounts, groups, open)` (Category view only: `Line::kind` = `LineKind::{Plain, Group { id, open }, Member}`, group totals = members' sums, members follow an open group; `Line::label()` (`▸ Food`/`▾ Food`), `Line::group()`), `details::toggle_group(&mut open, id)`. Texts in `messages/groups.rs` |
| `chart` | Summary chart: which accounts are plotted (max `MAX_SERIES` = 8), stable colour slots, y axis and labels |
| `details` | Details part of the **Summary** page (the separate Details page is gone): money moved per category, or per tracked account (`DetailsView::{Category, Account}`), split into Income, Debit and Transfers for a month, year to date, all time and Jan–Dec. `Totals` also has `previous_month` and `same_month_last_year` (whole months incl. future-dated, like `month`; January's previous month is December of the year before; section totals count everything). Comparison columns (right after Month): `Compare::{PreviousMonth, LastYear}` (`ALL`), `compared(month) -> Month`, `heading(month)` (`"vs Oct"`, `"vs Dec 2025"` when the previous month is in another year; last year always `"vs Nov 2025"`), `amount(&Totals)`, `change(&Totals)` (month − compared), `text(&Totals)` (`"▲ $120.00"`, `"▼ $45.00"`, `"$0.00"` equal and non-zero, `"—"` both zero; arrow on every change, coloured or not), `significant(&Totals)` (|change| ≥ `MIN_CHANGE` $25 **and** ≥ `MIN_CHANGE_SHARE` (10, percent) of the compared month, or the compared month was 0; integer maths), `role(flow, &Totals) -> ColorRole` for the cell's **text** (Neutral unless significant; then Debit up Bad/down Good, Income up Good/down Bad, Transfers Neutral), `explain(month, &Totals)` (tooltip / terminal line: `"Nov 2026 $2,526.99 → Dec 2026 $26.99 (−99%)"`, `"Nov 2026 nothing → Dec 2026 $26.99"`, `"Nothing in Nov 2026 or Dec 2026"`). Jan–Dec grid shading: `Flow::shade_color()` / `shade_color_dark()` (`*_SHADE_LIGHT/DARK`: Income teal, Debit blue-grey, Transfers blue; never red, which means bad only); `Flow::color()` stays the bar/pie colour. Account view: income under the account it arrived in, debit and transfers under the account the money left (heading "Transfers out", `Details::heading`); untracked-to-untracked rows have no account line. Rows are `Line { name, totals }`. Section line (above each month table): `Details::section_line(&Section, &[Budget]) -> SectionLine { total: String, change: Option<Piece>, budget: Option<Piece> }` (`Piece { text, role: ColorRole }`), `pieces()` (total first, Neutral), `full_text()` joined with `messages::SECTION_LINE_SEPARATOR`: `"Debit $100.00 · ▲ $100.00 vs Oct · $120.00 left of $200.00"` (`… · $30.00 over $50.00`); total uses `heading` ("Transfers out" in the Account view); change vs the previous month coloured by `Compare::role` (`None` when both months are 0, `"no change vs Oct"` when equal); budget from `total_budget(..).month` coloured by `BudgetProgress::role` (Debit, Category view, month budgeted). `RowScope::{Active, All}` + `Details::rows(section, scope, categories, accounts)` pick which rows the tables list; `Section::pie(limit)` gives a three-ring `Pie` of the top `limit` lines (ranked by month, YTD, all time; the rest combined into one `rest` slice named `REST_NAME`, coloured `REST_COLOR_LIGHT/DARK`; `Period` Month/YearToDate/AllTime, `Ring`, `Slice`, `legend()` with a trailing rest entry, `slice_at(x, y)` hit test). Pie size setting helpers: `MIN/MAX/DEFAULT_PIE_SLICES` (1/8/5), `parse_pie_slices`, `clamp_pie_slices`, `PieSlicesError`; `format_share` |
| `budgets` | Monthly spending budgets per category (pure, wasm-safe). An entry is an amount from `start_month` on until the category's next entry; 0 = no budget from then on; no rollover; never "Start" (`can_budget`). `budget_for(budgets, category, month)` (latest entry ≤ month, `None` for none or 0), `current(budgets, category, today)` (Categories Budget column), `year_budgets`, `budget_ytd` (sum Jan..=month, `None` if none), `history(budgets, category)` (oldest first; text `messages::budget_entry`). `BudgetProgress { budget, spent, left, over, fraction }` + `fill()` (0..=1), `role()` (`ColorRole::Good`/`Bad`, for coloured text), `amounts()`, `left_text()` (Left/YTD Left cells: `"✓ $304.83"` incl. exactly 0, `"✗ -$45.00"`). Details (Debit section, Category view only): `Details::budgets_apply(section)`, `shows_budgets(section, budgets)` (add Budget/Left columns), `line_budget(section, line, budgets)` and `total_budget(section, budgets)` → `LineBudget { month, year_to_date, by_month: [Option<BudgetProgress>; 12] }` (total = budgeted categories only); explanations `explain_month(month) -> Option<String>` (`"Budget $331.82 for Dec 2026 · spent $26.99 · $304.83 left"` / `"… · $45.00 over"`) and `explain_year_to_date(month) -> Option<String>` (`"Budgets of Jan and Mar–Dec 2026 (the months with one): … · spent in those months … · … left"`; `"Budgets of Jan–Mar 2026: … · spent …"` when every month so far has one; `"Budget of …"` for one month), months from `by_month` up to `month` (for the Total row: any category budgeted). Spent = the Details Debit figures (`Totals::month`/`by_month` count the whole month incl. future-dated). The YTD budget comparison covers **budgeted months only**: budgets of the months Jan..=month that have one against spending up to today in those same months (private `Totals::to_date_by_month`); unbudgeted months (none or 0) add neither, so YTD Left can differ from the YTD column minus the budget. Summary: `BudgetsPanel::build(budgets, txns, month, today)` / `Snapshot::budgets_panel` → `None` (hidden) or `{ month, bars: Vec<BudgetBar { category, name, progress }> (by name), total }`, `total_line()`. Dialog: `BudgetForm { category, amount, month }` (`new(category, budgets, today)` prefills this month's amount, `to_change() -> Result<BudgetChange, BudgetFormError>` (blank = 0), `removal(&Budget)`). `BudgetError` (`StartCategory`, `Negative`). Groups: `BudgetTarget::{Category, Group}`, `BudgetBook { budgets, groups, group_budgets }` (`Snapshot::budget_book()`; a plain `&[Budget]` converts, so `line_budget`/`total_budget`/`shows_budgets`/`section_line`/`BudgetsPanel::build` take `impl Into<BudgetBook>`), `group_budget_for`, `group_current`; a group row's `line_budget` reads the group's budget; totals (section total/line, panel total) count a budgeted group and leave out its categories' budgets in that month (their rows still show them). `BudgetBar::target`, group bars named `group_bar_name` ("Food (group)"). `BudgetForm::target` (was `category`), `BudgetForm::for_group`, `history(book) -> Vec<BudgetHistoryLine { text, removal }>` |
| `reconcile` | Reconcile dialog state: `ReconcileForm { account, statement_date, statement_balance }` (`new(today)`, `find_account`, `last_reconciled` line, `start(snapshot) -> Result<Reconcile, ReconcileFormError>`); `Reconcile::start(snapshot, account_id, date, balance) -> Option<Reconcile>` lists the account's uncleared sides dated ≤ the statement date, oldest first (`rows()` → `ReconcileRow { id, date, memo, other_account, amount }` signed for the account), `cleared_so_far`, `toggle`/`tick_all`/`untick_all`/`is_ticked`, `cleared_balance`, `difference`, `can_finish` (difference 0), `footer`, `finish_hint`, `empty_note`, `finished(count)`, `to_request()`, `refresh(snapshot)` (keeps ticks of rows still listed) |
| `snapshot` | `Snapshot`: everything a UI loads at once (JSON with an old `bills` key still reads; incl. `repeats`, by memo, and `reconciliations`, newest statement first; `budgets` (serde default), by category name then month; `import_profiles` (serde default), by name ignoring case; `low_balance_limits` (serde default), by account name; `dismissed_suggestions: Vec<SuggestionKey>` (serde default), `repeat_suggestions(today)`; `data_version: u64` (serde default 0), the data version read **before** loading; `budgets_panel(month, today)`; `last_reconciliation(account)`), plus Entry-page views (today, `upcoming(today, days)` = after today and, with `Some(days)`, up to today + days inclusive, totals), `CategoryUsage` (counts repeats too), `repeat(id)`, `repeat_of(txn)`, `repeat_upcoming(id, today)` (what deleting a repeat removes) |
| `signin` | Sign-in page: `SignInForm` (server, username, password, remember; `credentials()` → `Credentials { username, password }` = `POST /api/session` body; `server_url()` → `ServerUrl`; `to_remember()`), `ServerUrl` (normalised `http(s)://host[:port]`; no scheme → `http` for localhost/127.0.0.1/[::1], else `https`), `SignInError` (`MissingServer`, `InvalidServer`, `MissingUsername`, `MissingPassword`, `.field()`), `SignInFocus` tab order (web skips Server), `Remembered { server, username }` (reads the old `host` key too), `validate_new_password` → `PasswordError` (`TooShort` under `MIN_PASSWORD_LENGTH` = 8 chars, `Mismatch`). Debug never shows passwords |
| `sessions` | Settings' "Signed-in devices" list (pure, wasm-safe): `other_count(&[SignedInDevice])` (what "Sign out other devices" would end), `line(device, date_fn)` (`messages::session_line` with the UI's own UTC→date mapping), `confirm_sign_out_others(devices) -> Option<String>` (`None` when alone, so the button can be disabled). Texts (`messages/sessions.rs`): `SIGNED_IN_DEVICES_TITLE`, `SIGNED_IN_DEVICES_HINT`, `SIGN_OUT_OTHERS_BUTTON`, `NO_OTHER_DEVICES`, `session_line(label, signed_in, last_used, current)`, `confirm_sign_out_others(n)`, `signed_out_others(ended)` |
| `two_factor` | Two-factor sign-in's shared parts (pure, wasm-safe). Constants: `TOTP_DIGITS` 6, `TOTP_STEP_SECS` 30, `TOTP_SKEW_STEPS` 1, `SECRET_BYTES` 20, `RECOVERY_CODE_COUNT` 10, `RECOVERY_CODE_LEN` 10, `RECOVERY_ALPHABET` (Crockford base32, lower case), `REMEMBER_DEVICE_DAYS` 30, `CHALLENGE_MINUTES` 5, `CHALLENGE_TRIES` 5, `ISSUER` "Transactions". `parse_code(text) -> Result<Code, CodeError>` (`Code::{Totp, Recovery}`, spaces/dashes ignored, any case, `i`/`l`→1, `o`→0; `CodeError::{Missing, Invalid}`), `TwoFactorForm { code, remember }` + `to_request(challenge) -> TwoFactorVerify`, `otpauth_uri(username, secret)`, `QrMatrix::new(text)` (`width`, `is_dark(x, y)`, `rows`, `half_block_lines(quiet)` for the terminal; `QR_QUIET_ZONE`; `QrError`), `format_secret` (groups of 4), `format_recovery_code` (`abcd-efgh-jk`), `recovery_code_from_bytes`, `DeviceToken` (serde transparent, Debug hidden), `RememberedDevices` (per server + username ignoring case: `get`/`set`/`forget`; terminal and desktop keep it in their device settings file), `device_label(user_agent)` ("Terminal (txn-tui)", "Desktop (txn-desktop)", "Firefox on Windows", "Unknown device"), `TwoFactorError` (`WrongCode`, `SignInAgain`, `WrongSetupCode`, `NoPendingSetup`, `NotEnabled`, `MissingSecretKey`, `Code`; texts in `messages`) |
| `settings` | `UserSettings { start_page, pie_slices, theme, colors, amount_words, folded, checklist_hidden, upcoming_days }` (not `Copy`: `amount_words` is a `Vec<String>`; so `api::SettingsResponse` isn't `Copy` either): per-user settings stored on the server, shared by every app. Lenient serde: a missing, unknown or unreadable field falls back to its default (stored JSON with the removed `sync_minutes` key still loads; the key is ignored); `pie_slices` (default 5, 1–8; message `messages::pie_slices_set`) is clamped (`clamped()`). `amount_words` ("Match the amount too for descriptions containing", default `["PayPal"]` = `bulk::DEFAULT_AMOUNT_WORDS`, also when the key is missing or unreadable; an empty list is allowed) is cleaned on load and by `clamped()` (`bulk::clean_amount_words`); `amount_rule()` → `bulk::AmountRule` for every matching call. `folded: Vec<SummarySection>` (Summary sections shown as just their heading; default empty; on load unknown keys are dropped and repeats removed, kept in page order; `clamped()` dedupes too) with `is_folded(s)`, `set_folded(s, bool)`, `toggle_folded(s)`, `unfold_all()`; `SummarySection::{Balances, Chart, NetWorth, Budgets, Month, Year}` (`ALL` in page order, `key()` lowercase, `from_key`, `label()`, serde as the key). `checklist_hidden: bool` (default false): the user hid the first-run checklist for good. `upcoming_days: Option<u32>` (default `None` = no limit; a stored 0 or non-number reads as `None`, above `MAX_UPCOMING_DAYS` (365, = `lookahead::MAX_DAYS`) is clamped, also by `clamped()`): how far ahead the Entry page's Upcoming Transactions looks; `parse_upcoming_days(text)` (blank → `Ok(None)`, 1–365 → `Some`, else `UpcomingDaysError`) and `format_upcoming_days` ("" or "30") back the three UIs' boxes; texts `messages::UPCOMING_DAYS_LABEL`/`UNIT`/`HINT`, `upcoming_days_set(days)`, and `upcoming_heading(days)` for the list's title ("Upcoming Transactions (next 30 days)"). Settings are saved whole, so new fields need no server, client or migration change; backups carry them. `StartPage` (`ALL` = 9 pages, `key`, `from_key`, `label`, serde as the key; `Repeats` took the old Bills position and `from_key("bills")` reads as `Repeats`; there is no Details page any more: `from_key("details")` reads as `Summary`, so stored settings still load and save back as `"summary"`) and `Theme` (System/Light/Dark, lowercase) |
| `settings` | `UserSettings { start_page, pie_slices, theme, colors, amount_words, folded, checklist_hidden, track_new_accounts }` (`track_new_accounts`: default true, also when missing or not a bool; the store reads it in SQL by `TRACK_NEW_ACCOUNTS_KEY`, see Store; texts `TRACK_NEW_ACCOUNTS_LABEL`/`_HINT`, `track_new_accounts_set(on)`) (not `Copy`: `amount_words` is a `Vec<String>`; so `api::SettingsResponse` isn't `Copy` either): per-user settings stored on the server, shared by every app. Lenient serde: a missing, unknown or unreadable field falls back to its default (stored JSON with the removed `sync_minutes` key still loads; the key is ignored); `pie_slices` (default 5, 1–8; message `messages::pie_slices_set`) is clamped (`clamped()`). `amount_words` ("Match the amount too for descriptions containing", default `["PayPal"]` = `bulk::DEFAULT_AMOUNT_WORDS`, also when the key is missing or unreadable; an empty list is allowed) is cleaned on load and by `clamped()` (`bulk::clean_amount_words`); `amount_rule()` → `bulk::AmountRule` for every matching call. `folded: Vec<SummarySection>` (Summary sections shown as just their heading; default empty; on load unknown keys are dropped and repeats removed, kept in page order; `clamped()` dedupes too) with `is_folded(s)`, `set_folded(s, bool)`, `toggle_folded(s)`, `unfold_all()`; `SummarySection::{Balances, Chart, NetWorth, Budgets, Month, Year}` (`ALL` in page order, `key()` lowercase, `from_key`, `label()`, serde as the key). `checklist_hidden: bool` (default false): the user hid the first-run checklist for good. Settings are saved whole, so new fields need no server, client or migration change; backups carry them. `StartPage` (`ALL` = 9 pages, `key`, `from_key`, `label`, serde as the key; `Repeats` took the old Bills position and `from_key("bills")` reads as `Repeats`; there is no Details page any more: `from_key("details")` reads as `Summary`, so stored settings still load and save back as `"summary"`) and `Theme` (System/Light/Dark, lowercase) |
| `messages` | **All** user-facing status lines and confirmation prompts. UIs never write their own wording. Reconcile (one block): `RECONCILE_TITLE`, `RECONCILE_BUTTON`, labels, `RECONCILE_SIGN_HINT`, `TICK_ALL`/`UNTICK_ALL`/`RECONCILE_FINISH`, `RECONCILE_FINISH_HINT`, `NEVER_RECONCILED`, `reconcile_footer`, `reconciled(account, date, count)`, `last_reconciled`, `cleared_on(account)`, `reconcile_mismatch`, `not_on_account`, `nothing_to_reconcile`, form errors. Repeats: `repeat_note`, `REPEAT_UNTIL_HINT`, `repeat_created`, `repeat_updated`, `repeat_deleted`, `confirm_delete_repeat`, `part_of_repeat`, `describe_repeat`. Repeat suggestions (`messages/suggestions.rs`): `SUGGESTIONS_TITLE`, `SUGGESTIONS_HINT`, `MAKE_REPEAT_BUTTON`, `DISMISS_SUGGESTION_BUTTON`, `suggestion_name`, `describe_suggestion`, `suggestion_accepted(repeat, attached, created)`, `suggestion_dismissed`. Backup (one block): `BACK_UP_BUTTON`, `RESTORE_BUTTON`, `RESTORE`, `BACK_UP_FIRST`, `PASSWORD_LABEL`, `WRONG_PASSWORD`, `NOT_A_BACKUP`, `backed_up(counts, file)`, `confirm_restore(created_on, backup, current)`, `restored(created_on, counts)`, `confirm_delete_all_data(&Snapshot)`, `backup_*` errors. Undo: `UNDO_BUTTON`, `UNDO`, `NO_UNDO`, `UNDO_HINT` + `with_undo_hint(status)` (append after every undoable bulk change), `undo_time(point, now)` / `confirm_undo(point, now)` (`now: DateTime<FixedOffset>` gives the user's zone), `changes_since(point)`, `undone(point)`, `undo_label_*` (labels the store saves). Bulk edit: `ONLY_THIS_AND_LATER`, `also_apply(count, same_amount, amount_included)`. Amount words setting: `AMOUNT_WORDS_LABEL` ("Match the amount too for descriptions containing"), `AMOUNT_WORDS_HINT`, `amount_words_set(&[String])` (status after saving), `too_many_amount_words()`, `amount_word_too_long(word)`. Budgets: `BUDGET_COLUMN` ("Budget"), `LEFT_COLUMN` ("Left"), `YTD_BUDGET_COLUMN` ("YTD Budget"), `YTD_LEFT_COLUMN` ("YTD Left") (Summary month table order: Name · Month · comparisons · YTD · All Time · Budget · Left · YTD Budget · YTD Left), `BUDGETS_TITLE`, `BUDGET_BUTTON` ("Budget…"), `BUDGET_AMOUNT_LABEL`, `BUDGET_FROM_LABEL`, `BUDGET_AMOUNT_HINT`, `BUDGET_HISTORY_LABEL`, `BUDGET_REMOVE`, `NO_BUDGET_HISTORY`, `START_NO_BUDGET`, `BUDGET_NEGATIVE`, `BUDGET_BAD_AMOUNT`, `budget_title(category)`, `budget_entry(&Budget)`, `budget_saved(category, &BudgetChange)` (set / none from / removed), `budget_amounts(spent, budget)`, `budget_total(spent, budget)`, `budget_left(left)`, `budget_month_explain(month, budget, spent)`, `month_list(year, &[bool; 12])` (`"Jan–Mar, May and Jul–Dec 2026"`, runs of 2+ collapse), `budget_ytd_explain(month, &budgeted, budget, spent)`, `backup_*budget*` errors. Summary comparisons: `change_text(amount, compared)` (arrows), `percent_change(change, base)` (`"+12%"`, `"−99%"` with a real minus, `"0%"`, empty for base 0), `compare_explain(compared, compared_amount, month, amount)`. Backup counts and `confirm_delete_all_data` add "and N budgets" only when there are some. `plural` groups thousands ("1,234 transactions"). Section lines: `SECTION_LINE_SEPARATOR`, `section_total(heading, amount)`, `section_change(vs, amount, compared) -> Option<String>`, `section_budget(budget, spent)`. Folding: `fold_toggle(folded)` ("Fold this section"/"Unfold this section"), `UNFOLDED_MARK` ▾ / `FOLDED_MARK` ▸, `JUMP_TO`, `FOLD_KEYS` ("f fold · u unfold all"), `ALL_PARTS_FOLDED` (terminal), `FOLDED_SECTIONS_LABEL`/`FOLDED_SECTIONS_HINT` (Settings item), `folded_sections(&[SummarySection])` ("None", "Chart and Year"). Checklist: `CHECKLIST_TITLE` ("Getting started"), `HIDE_CHECKLIST` ("Hide this"), `CHECKLIST_{ACCOUNT,START,TRANSACTIONS}_{TITLE,HELP}`, `checklist_progress(done, total)`, Page links (checklist steps and empty states): `go_to_page(page)` ("Go to Accounts"), `go_to_page_key(page, key)` ("Go to Accounts (F6)"). Empty states (used through `empty`): `NO_TRANSACTIONS_YET`, `NO_TRANSACTIONS_MATCH`, `NO_ACCOUNTS_YET`, `NO_ACCOUNTS_MATCH`, `NO_TRACKED_ACCOUNTS`, `NO_CATEGORIES_YET`, `NO_CATEGORIES_MATCH`, `NO_REPEATS_YET`, `NO_BUDGETS_YET`, `NOTHING_TO_DETAIL`, `NOTHING_ON_DATE`, `NOTHING_UPCOMING`, `NOT_CHARTED_KEYS`/`_TICK`/`_SWATCHES` (terminal/desktop/web chart note), `IMPORT_NOT_LOADED`, `IMPORT_NO_ROWS`. Sign-in ones: `signed_in(username)`, `SIGNING_IN`, `SIGNED_OUT`, `NOT_SIGNED_IN`, `BAD_LOGIN`, `PASSWORD_CHANGED`, `SETTINGS_SAVED`, `server_unreachable(server)`, `schema_out_of_date()`. Two-factor (one block): `TWO_FACTOR_TITLE`, `CODE_LABEL`, `CODE_HINT`, `SETUP_CODE_HINT`, `REMEMBER_DEVICE_LABEL`, `BACK_BUTTON`, `CODE_MISSING`, `CODE_INVALID`, `WRONG_CODE`, `SIGN_IN_AGAIN`, `MISSING_SECRET_KEY`, `WRONG_SETUP_CODE`, `NO_PENDING_SETUP`, `TWO_FACTOR_NOT_ENABLED`, `QR_TOO_LONG`, `TWO_FACTOR_NOT_SUPPORTED` (temporary, until each UI asks for codes), `two_factor_status(enabled, left)`, `recovery_codes_left_text(n)`, `recovery_codes_left(username, n)` (status after a recovery-code sign-in), buttons `SET_UP_TWO_FACTOR_BUTTON`/`TURN_OFF_TWO_FACTOR_BUTTON`/`NEW_RECOVERY_CODES_BUTTON`/`FORGET_DEVICE_BUTTON`/`FORGET_ALL_DEVICES_BUTTON`/`COPY_CODES_BUTTON`/`SAVE_CODES_BUTTON`/`SAVED_CODES_BUTTON`, `THIS_DEVICE`, `REMEMBERED_DEVICES_TITLE`, `NO_REMEMBERED_DEVICES`, `SETUP_PASSWORD_HINT`, `SCAN_QR_HINT`, `SECRET_KEY_LABEL`, `RECOVERY_CODES_TITLE`, `RECOVERY_CODES_HINT`, `RECOVERY_CODES_FILE_NAME`, `recovery_codes_file(username, codes)`, `TWO_FACTOR_ENABLED`, `TWO_FACTOR_DISABLED`, `RECOVERY_CODES_REPLACED`, `ALL_DEVICES_FORGOTTEN`, `CONFIRM_TURN_OFF_TWO_FACTOR`, `device_forgotten(label)`, `device_line(label, last_used, expires, current)` |
| `sync` | Change-detecting sync (pure, wasm-safe): `POLL_INTERVAL` (30 s), `SYNCED` (manual Sync's status), `SyncNeeds { snapshot, settings }` (+ `any()`), `SyncTracker` (`new`/`Default`; `loaded_snapshot(version, today)`, `loaded_settings(version)`, `check(&Versions, today) -> SyncNeeds`: snapshot when the data version differs, nothing loaded yet, or the local date changed since the last snapshot load; settings when their version differs or none loaded; a loaded 0 is a real version. Errors: `poll_failed() -> bool` (show the error only for the first failure of a streak), `poll_succeeded() -> bool` (ends the streak silently; true if one ended), `is_failing()`) |
| `dates` | `parse_date` / `format_date` for user-typed dates |
| `colors` | User colour `Palette` (accent, good, neutral, bad) as `#rrggbb`; each UI maps it to its own types |
| `import` | CSV import pipeline (the largest module, see below) |
| `import_profiles` | A bank's import settings under a name (pure, wasm-safe): `ImportProfile { id: ImportProfileId, name, options: CsvOptions, columns: ColumnMap, default_account }` (`draft()`, `columns_for(column_count) -> (ColumnMap, fits)` drops columns past the file's last, `applied_message(file_name, fits)` → `messages::profile_applied` / `profile_columns_missing`), `ImportProfileDraft { name, options, columns, default_account }` (`PUT /api/import-profiles` body and the backup form; `new` trims; `validate()` → `ProfileError::{MissingName, NameTooLong (over MAX_PROFILE_NAME_CHARS = 60 chars), MissingColumns}`; `replace_prompt(&profiles)` → `messages::confirm_replace_profile` when the name is taken ignoring case), `ProfileSaved { profile, replaced }` (`message()` = `profile_saved`), `find_profile(profiles, name)` (ignoring case). Texts in `messages/import_profiles.rs` (`PROFILE_LABEL`, `NO_PROFILE`, `PROFILE_HINT`, `NO_PROFILES_YET`, `SAVE_PROFILE_BUTTON`, `SAVE_PROFILE_TITLE`, `PROFILE_NAME_LABEL`, `SAVE_PROFILE`, `DELETE_PROFILE_BUTTON`, `confirm_delete_profile`, `profile_deleted`, …). UIs keep the picked profile's name: it reads every file chosen after it until No profile is picked |
| `export` | Import page's Export transactions: `ExportForm` (From/Until text, blank = no limit) → `DateRange` → `Export { csv, count, file_name }` in the import's columns, oldest first; `ExportError` (`BadDate`, `Reversed`, `Empty`) |
| `bulk` | Matching transactions by description (`description_key`: trimmed, lowercase). `AmountRule` (`new(&[S: AsRef<str>])`, `Default` = `DEFAULT_AMOUNT_WORDS` `["PayPal"]`, `needs_same_amount(memo)`, `same_description(memo, amount, other_memo, other_amount)`): descriptions containing one of the user's words (ignoring case) also need the same amount; build it with `UserSettings::amount_rule()`. Every matching function takes `rule: &AmountRule` last: `matching(txns, txn, rule)`, `matching_in(txns, original, date, scope, rule)`, `apply_label(txns, txn, rule)`, `apply_label_for(txns, original, draft, scope, rule)`, `BulkEdit::plan(original, draft, txns, rule)`, `plan_in(original, draft, txns, scope, rule)`. Settings text box: `parse_amount_words(text) -> Result<Vec<String>, AmountWordsError>` (comma-separated, trimmed, blanks and repeats ignoring case dropped; `TooLong(word)` over `MAX_AMOUNT_WORD_CHARS` = 40 chars, `TooMany` over `MAX_AMOUNT_WORDS` = 20; texts from `messages`), `format_amount_words(&[String])` (`"PayPal, Venmo"`), `clean_amount_words` (lenient form for loading). `BulkEdit` (`amount: Option<Money>`, serde default), `UpdateWithMatching { draft, bulk, scope }` (scope serde default `All`), regex description renames. `BulkScope::{All, ThisAndLater}` ("Only this and later ones": matches dated on or after the edited transaction's date **as saved**, i.e. the dialog's date; copies a changed amount too; `All` never copies the amount): `BulkEdit::plan_in` (`plan` = `All`), `matching_in`, `apply_label_for` (count follows the scope and the draft's date; `None` only when nothing matches at all; text from `messages::also_apply`) |
| `undo` | Restore points (pure): `UndoKind` (keys like `merge_accounts`; unknown → `Other`), `UndoPoint { id: UndoId, kind, label, created_at, changes_since }`, `UndoSummary { point, restored: BackupCounts }`, `UNDO_POINTS_KEPT` (10) |
| `auto_backup` | Automatic backups (pure, wasm-safe): `AUTO_BACKUPS_KEPT` (14), `AutoBackup { id: AutoBackupId, created_at, counts: BackupCounts }` (`GET /api/backups/automatic`), `day_start(now)` (UTC midnight), `is_due(latest, now)` (none from now's UTC day), `line(backup, date_fn)` (`messages::auto_backup_line`), `file_name(backup, date_fn)` (`suggested_file_name` of its date). Texts (`messages/auto_backup.rs`): `AUTO_BACKUPS_BUTTON`, `AUTO_BACKUPS_TITLE`, `AUTO_BACKUPS_HINT`, `NO_AUTO_BACKUPS`, `DOWNLOAD_BUTTON`, `auto_backup_line(date, counts)`, `auto_backup_saved(date, file)` |
| `backup` | Full backup file (pure, compiles for wasm): `Backup { format: FORMAT ("txn-backup"), version: VERSION (1), created_at (UTC), settings, categories, accounts, repeats, transactions (oldest first), reconciliations, budgets (serde default; version stays 1), category_groups: Vec<BackupGroup { name, categories (names) }>` and `group_budgets: Vec<BackupGroupBudget { group, start_month, amount }>` (both serde default; validated: unique names, categories known and in one group (`GroupedTwice`), budgets of listed groups on a 1st, ≥ 0 (`BadGroupBudget`), one per month (`DuplicateGroupBudget`); `BackupCounts.groups`, group budgets count in `budgets`), import_profiles: Vec<ImportProfileDraft> (serde default; validated with `ImportProfileDraft::validate` → `BadProfile { index, error }`, names unique ignoring case → `DuplicateProfile`) }` with `BackupCategory`/`BackupAccount`/`BackupRepeat` (file-local `id`, `unit`)/`BackupTransaction` (`repeat` = file id)/`BackupReconciliation` (keeps `created_at`)/`BackupBudget { category, start_month, amount }` (validated: category resolves, not Start, a 1st, ≥ 0, one per category and month; errors `StartBudget`, `BudgetMonth`, `NegativeBudget`, `DuplicateBudget`). `BackupCounts.budgets` (serde default). References by **name** (ignoring case), never database ids; money in cents and ISO dates as everywhere. `Backup::from_json` (header first: other JSON → `NotABackup`, `version` > 1 → `NewerVersion`, bad JSON → `Unreadable` with serde's line/column) then `validate()`; `to_json_pretty`, `counts() -> BackupCounts` (`BackupCounts::of_snapshot` for current data), `created_on()` (UTC day), `suggested_file_name(date)`. `BackupError` (displays a `messages` text; also `ValidationError::Backup`). "Other"/"Start" references always resolve; a blank category means Other |
| `api` | JSON request and response bodies shared by `txn-server` and its clients (`SessionResponse { token, username, device?, recovery_codes_left? }` (Debug hides token and device), `SignInRequest { username, password, device? }` (`POST /session`; plain `Credentials` still read), `SignInResponse` (untagged: `Session(SessionResponse)` or `TwoFactor { two_factor: TwoFactorChallenge { challenge } }`), `TwoFactorVerify { challenge, code, remember }`, `PasswordRequest { password }`, `CodeRequest { code }`, `TwoFactorSetup { secret, uri }`, `RecoveryCodes { recovery_codes }`, `TwoFactorStatus { enabled, recovery_codes_left, devices: Vec<RememberedDevice { id: DeviceId, label, created_at, last_used_at, expires_at, current }> }`, `SignedInDevice { label, created_at, last_used_at, current }` (`GET /sessions`), `SessionsEnded { ended }` (`DELETE /sessions`), `DEVICE_COOKIE` (`txn_device`); every secret-carrying type hides it in Debug; `Versions { data, settings }` (`GET /api/version`), `SettingsResponse { settings (flattened), settings_version (serde default 0) }` (`GET /api/settings`; old clients read it as plain `UserSettings`), `ReconcileRequest { statement_date, balance, transactions }`, `ReconcileResponse { reconciliation, cleared }`, `PasswordChange { current, new }` (Debug hides both), `ResetRequest { password }` and `RestoreRequest { password, backup }` (Debug hides the password), `RestoreSummary { deleted: DataReset, restored: BackupCounts }`, `BudgetChange { from_month, amount: Option<Money> }`, `BudgetSaved { budget: Option<Budget> }`, `SESSION_COOKIE`, …). The module docs list every route |
| `api::request` | Pure request builders, one per route: `ApiRequest { method, path, body }` (`ApiRequest::sign_in(&Credentials)`, `sign_in_with_device(&Credentials, Option<&str>)`, `verify_two_factor(&TwoFactorVerify)` (`POST /api/session/two-factor`), `two_factor_status()`, `start_two_factor_setup(password)`, `enable_two_factor(code)`, `disable_two_factor(password)`, `new_recovery_codes(password)`, `forget_device(DeviceId)`, `forget_all_devices()`, `signed_in_devices()` (`GET /api/sessions`), `sign_out_other_devices()` (`DELETE /api/sessions`), `sign_out()`, `settings()`, `save_settings`, `versions()` (`GET /api/version`), `change_password`, `snapshot()`, list reads `categories()`/`accounts()`/`transactions()`, `create_repeat`/`update_repeat`/`delete_repeat`, `reconcile(account_id, &ReconcileRequest)`, `set_budget(category_id, &BudgetChange)` (`PUT /api/categories/{id}/budget`), `delete_all_data(password)` (`POST /api/data/reset`), `backup()`, `restore(password, &Backup)` (borrows the backup, no copy), `undo_points()` (`GET /api/undo`), `undo(UndoId)` (`POST /api/undo/{id}`), `automatic_backups()` (`GET /api/backups/automatic`), `automatic_backup(AutoBackupId)` (`GET /api/backups/automatic/{id}`), …), `Method`, `ApiError` (`from_response`, `is_unauthorized`). Used by the web app and `txn-client`; tests in `api/request/tests.rs` |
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
   Before asking, a still-blank side is filled from history: `ImportSession::set_history(&[Transaction])`
   indexes the user's transactions by `bulk::description_key` (UIs call it after creating or restoring a
   session and after every sync or reload; it is `#[serde(skip)]` and ignored by `PartialEq`). Strength
   File > Typed > Default > `Filled::History` > Memo; the newest match whose account doesn't clash with
   the other side wins (older ones are tried), and descriptions the session's `AmountRule` names need the same amount
   (`ImportSession::set_amount_rule(rule)`, `#[serde(skip)]`, ignored by `PartialEq`, default PayPal; `amount_rule()`; UIs set it
   from `UserSettings::amount_rule()` after creating or restoring a session and whenever settings change; it also decides which rows
   an answer fills, at the time of answering). A blank
   category is filled the same way (`ImportSession::category(i) -> FilledCategory`, `from_history()`;
   Start never counts, Other is blank). `history_filled_count()` + `messages::filled_from_history`
   give the status; `messages::FROM_HISTORY` is the preview label.
5. `ImportSession::plan` gives an `ImportBatch`, dropping rows that duplicate an existing
   transaction (cleared marks aren't compared). It refuses while bad rows or missing
   accounts remain. `ImportBatch::cleared_account` is the default account (if any); the
   store saves every side on it cleared. `ImportBatch::file_name` (optional, serde default;
   set with `with_file_name`) labels the import's restore point.

6. Transfers (`import/transfers.rs`, a child module re-exported from `import`): `ImportSession::transfer_offers()
   -> Vec<TransferOffer { key: TransferKey { from, to: TransferLeg::{Row(line), Saved(TransactionId)} }, amount,
   from_account, to_account, from_half/to_half: TransferHalf { line, date, memo }, keep_one }>` (`text()` →
   `messages::transfer_offer`/`transfer_half`). A pair: same amount, ≤ `TRANSFER_MATCH_DAYS` (5) apart, money leaving
   tracked account A in one half and arriving in tracked B ≠ A in the other, each half's other side untracked (or
   missing) or already B/A; not two saved ones; greedy by closest date, each half once. Tracked = the default account
   or tracked in the transactions given to `set_history` (which also feeds the saved halves, `#[serde(skip)]`).
   `keep_one_transfer(key)`, `keep_both(key)` (drops the offer), `keep_all_transfers() -> usize`,
   `open_transfer_count()`; answers are `transfer_choices` in the session (serde default, so drafts keep them).
   Kept rows leave `missing()`; `plan` saves one draft at the pair's first row (From half's date, memo, category; a
   saved half's cleared mark), adds a saved half's id to `ImportBatch::replaces` (serde default) and counts
   `ImportPlan::transfers`. `import_transactions` deletes `replaces` first in the same database transaction
   (`NotFound` if one is gone or another user's) and takes the restore point. Texts: `messages/transfers.rs`.

`ImportDraft` is the JSON form of an unfinished import. Each UI stores it (desktop and tui
on disk, web in browser storage). `ImportSession::to_csv` writes a "Save copy".

## Store (`src/store/`)

Only `txn-server`, `txn-admin` and tests use the store; the apps go through the server.

- `mod.rs`: `Store` is a cheap-to-clone `PgPool` wrapper.
  - `Store::connect(url)` connects **without** migrating. `migrate()` applies migrations
    (admin and tests only). `check_migrations()` is `Ok` only when every embedded migration
    is applied unchanged (reads `_sqlx_migrations`; a missing table means never migrated),
    otherwise `StoreError::SchemaOutOfDate`. The server runs it at startup.
  - Users: `create_user(name, password) -> User` (blank name → `Validation`, short
    password → `Password`, taken ignoring case → `Duplicate`), `users()`, `user(id)`,
    `set_password(name, pw)` (admin; also ends all their sessions), `delete_user(name)`
    (cascades to everything), `authenticate(name, pw)` (`BadLogin`; an unknown user is still
    checked against a dummy hash for even timing), `change_password(id, current, new)`
    (`BadLogin` when `current` is wrong). Unknown names give `UserNotFound`.
  - Sessions: `create_session(user) -> SessionToken` (32 random bytes as 64 hex digits; only
    the SHA-256 is stored), `create_session_on(user, Option<DeviceId>)` (records the remembered
    device the session signed in on; `session_device(token)` reads it back), `create_session_with(user, Option<DeviceId>, Option<&str> label)` (the server labels every session with `two_factor::device_label(User-Agent)`), `session_user(token) -> Option<User>` (valid while used within
    `SESSION_IDLE_DAYS` = 30; bumps `last_used_at` at most once a minute),
    `delete_session`, `delete_other_sessions(user, keep)` (also "Sign out other devices"), `delete_expired_sessions` (also
    purges expired/used-up challenges and expired remembered devices). `change_password` and
    `set_password` also forget the user's remembered devices.
  - Two-factor (`two_factor.rs`): `SecretKey` (`from_base64` (padding optional) /
    `generate` / `to_base64`, Debug hidden; `SecretKeyError`) encrypts TOTP keys with
    AES-256-GCM (`nonce(12) || ciphertext`, the user id as associated data so a key can't be
    moved to another user). TOTP is RFC 6238 (HMAC-SHA1, 30 s, 6 digits, ±1 step, compared in
    constant time with `subtle`; `users.totp_last_step` stops a step being accepted twice).
    Every check takes `now: DateTime<Utc>`; expiry of challenges and devices uses the DB clock.
    Store: `two_factor_enabled(user)`, `device_sign_in(user, token) -> Option<DeviceId>`
    (another user's or expired token ignored; bumps `last_used_at`), `create_challenge(user,
    key) -> TwoFactorChallenge`, `challenge_user(challenge)`, `verify_challenge(challenge, code,
    key, now) -> Verified { user, recovery_codes_left }` (wrong → `WrongCode` and one try used;
    unknown/expired/5 tries → `SignInAgain`; no key → `MissingSecretKey`, no try used),
    `remember_device(user, label) -> (DeviceId, DeviceToken)` (30 days fixed),
    `disable_two_factor_for(username) -> bool` (admin). `UserStore`: `two_factor_status(current)`,
    `start_two_factor_setup(key) -> TwoFactorSetup` (pending key), `enable_two_factor(key, code,
    now) -> RecoveryCodes` (`NoPendingSetup`, `WrongSetupCode`), `disable_two_factor()` (key,
    codes, devices, challenges), `new_recovery_codes()` (`NotEnabled`), `forget_device(id)`
    (`NotFound` kind "device"), `forget_all_devices() -> u64`. Recovery codes are stored as
    SHA-256 of `"{user_id}:{code}"`; device and challenge tokens like session tokens. Password
    checks are the server's job. Reset, restore, undo and backups don't touch any of it.
  - Signed-in devices (`sessions.rs`): `UserStore::signed_in_devices(current_token) -> Vec<SignedInDevice>`: live
    sessions (used within `SESSION_IDLE_DAYS`) of that user only, the current one first, then most recently used;
    a NULL label reads as `device_label(None)` ("Unknown device").
  - Automatic backups (`auto_backups.rs`): `Store::take_automatic_backups(now) -> AutoBackupRun { taken, failed }`
    (every user with none since `day_start(now)`, one at a time; a failing user is recorded and the rest still run),
    `UserStore::take_automatic_backup(now) -> Option<AutoBackup>` (under `begin_write`'s user lock: `None` when not
    `is_due`; `read_backup` with `created_at` = now (whole seconds), insert with its `counts`, keep the newest
    `AUTO_BACKUPS_KEPT`; no version bump), `automatic_backups()` (newest first, counts only), `automatic_backup(id) -> Backup`
    (`NotFound` kind "automatic backup", also for another user's). Restore, `reset_all` and undo leave them; deleting the
    user cascades. `begin_write` and `read_backup` are `pub(super)` for this.
  - `for_user(user_id) -> UserStore`.
- `data.rs`: `UserStore` holds one user's data, with one async method per operation
  (categories, accounts, transactions, `snapshot`, `import_transactions`,
  `bulk_edit`, `update_transaction_with_matching`, `merge_accounts`,
  `rename_accounts`, `reset_all`, plus `settings()`, `settings_with_version() -> SettingsResponse`
  (settings and `users.settings_version` in one query) and `save_settings` (upsert; the same
  statement adds one to `settings_version`)).
- Versions: `versions() -> Versions` reads `data_version` and `settings_version` from the user's
  `users` row in one query (what `GET /api/version` answers). `snapshot()` reads the data version
  first, then loads, and puts it in `Snapshot::data_version`. `restore` bumps both (it replaces the
  settings through the same `write_settings`); `reset_all` and `undo` keep the settings version.
- Budgets: `budgets()` (by category name ignoring case, then month) and `set_budget(category,
  &BudgetChange) -> Option<Budget>`: `from_month` is normalised to its 1st; `Some(amount)` upserts
  the entry for that month (0 allowed), `None` deletes exactly that month's entry (`NotFound` kind
  "budget" if none). Another user's category → `NotFound`; "Start" → `Validation(Budget(StartCategory))`;
  negative → `Validation(Budget(Negative))`. Bumps the version, no restore point. Deleting a
  category cascades to its budgets; `delete_all` deletes them explicitly (budgets of the built-ins
  would survive otherwise).
- Category groups (`groups.rs`): `category_groups()` (by name ignoring case, members by name), `group_budgets()`,
  `set_category_group(category, &CategoryGroupChange) -> Option<CategoryGroup>` (name matched ignoring case or a new
  group inserted; `None` leaves the group; built-ins allowed since membership is its own table), `rename_category_group`
  (`Duplicate` kind "group", blank `Validation`), `delete_category_group` (members and budgets cascade),
  `set_group_budget` (like `set_budget`). Another user's id → `NotFound`. Each bumps the data version, no restore point.
  Groups are part of the data `read_backup`/`restore_data`/`delete_all` handle, so undo and restore bring them back.
- Low-balance limits: `low_balance_limits()` (by account name ignoring case) and
  `set_low_balance_limit(account, &LowBalanceChange) -> Option<LowBalanceLimit>` (`Some` upserts,
  `None` deletes, fine when there is none; another user's or missing account → `NotFound` kind
  "account"; untracked accounts allowed). Bumps the version, no restore point. Deleting the account
  cascades; `merge_into` copies `from`'s limit to `into` when `into` has none. In backups as
  `BackupAccount::low_balance_limit` (read with a LEFT JOIN, restored right after the accounts).
- Backup: `backup() -> Backup` reads everything in one read-only `REPEATABLE READ` transaction
  (categories/accounts alphabetical, repeats numbered 1, 2… in id order, transactions oldest
  first, reconciliations oldest first, budgets by category name then month; `created_at` = now, whole seconds).
  `restore(&Backup) -> RestoreSummary` validates (`Validation(ValidationError::Backup)`), then in
  **one** transaction: `delete_all` (the same helper `reset_all` uses), replaces settings,
  inserts categories (names matching the built-ins are skipped), accounts, repeats (file id →
  new id), transactions (UNNEST, 5,000 rows per statement), reconciliations (keeping
  `created_at`) and budgets. It doesn't call `extend_repeats`. The password check is the server's job.
  The work is in free functions on a `PgConnection` (`read_backup`, `restore_data` = delete + insert,
  no settings) so undo reuses them inside other transactions.
- Writes and undo: every write method takes `begin_write()` (a transaction that first locks the
  user's `users` row, so one user's writes run one at a time) and adds one to `users.data_version`
  (`bump_version`) before committing; settings (which bump `settings_version` instead) and
  `extend_repeats` don't. `data_version()` reads it.
  Undoable bulk changes (`merge_accounts`, `rename_accounts`, `bulk_edit` and
  `update_transaction_with_matching` with ids, `delete_category`, `update_repeat`, `delete_repeat`, a
  non-empty `import_transactions`) read the `Backup` right after locking, make the change, then
  `record_undo` (bump, insert into `undo_points` with the new version and a `messages::undo_label_*`
  label, keep the newest `UNDO_POINTS_KEPT`); a failure rolls the point back with the change. Single
  edits take no point. `undo_points()` (newest first, `changes_since` = current version − point's)
  and `undo(id) -> UndoSummary` (one transaction: `restore_data` without settings, delete that point
  and newer ones, bump; another user's id → `NotFound`). `restore` and `reset_all` delete all points.
  `update_transaction_with_matching(id, draft, bulk, scope)`: `All` drops `bulk.amount`;
  `ThisAndLater` only changes listed ids dated ≥ `draft.date`. `write_bulk_edit` copies `amount`
  when set (must be > 0).
- Import profiles: `import_profiles()` (by name ignoring case), `save_import_profile(&ImportProfileDraft) -> ProfileSaved`
  (validates → `Validation(ImportProfile(..))`; upserts on `(user_id, lower(name))`, keeping the id and taking the new
  name's case, `replaced` from `xmax`), `delete_import_profile(id) -> ImportProfile` (`NotFound` kind "import profile").
  Both bump the data version (so other apps' polls reload) and take no restore point. Like settings they live outside
  the data `restore_data` replaces: `read_backup` includes them, `restore` replaces them (`restore_import_profiles`),
  `reset_all` and `undo` leave them. Options and columns are JSONB read leniently (unreadable → defaults).
- Reconcile: `reconciliations()` (newest statement first) and `reconcile(account, &ReconcileRequest)
  -> (Reconciliation, usize)` in one DB transaction: marks the account's side of each listed
  transaction cleared (another user's account → `NotFound`; an id that isn't the user's or
  isn't on the account → `Validation(NotOnAccount)`), recomputes the cleared balance as of the
  statement date and refuses with `Validation(Unbalanced)` unless it equals the balance (nothing
  changes then), then inserts the reconciliation. Cleared marks: `create`/`update_transaction`
  save the draft's marks, but a side whose account changes is uncleared (in SQL, so a
  case-only rename keeps it); bulk edits apply the same rule and description renames don't
  touch marks; repeat occurrences start uncleared; merges keep moved sides' marks and the
  removed account's reconciliations go with it (FK cascade); `reset_all` deletes them.
- Repeats (all take `today`, so tests fix the date; each runs in one DB transaction):
  `repeats()`, `create_repeat(draft, today) -> (Repeat, usize)` (occurrences from the start
  through `min(until, horizon(today))`), `extend_repeats(today) -> usize` (tops up after
  `generated_through`, in chunks of `MAX_OCCURRENCES`; idempotent; the server runs it before
  every snapshot), `update_repeat(id, draft, today) -> (Repeat, usize)` (replaces occurrences
  after today that aren't `repeat_edited`, skipping dates of edited ones; past rows stay),
  `delete_repeat(id, today) -> usize` (deletes those same upcoming rows; the rest are
  unlinked by the foreign key). Suggestions: `accept_suggestion(&AcceptSuggestion, today) ->
  (Repeat, attached, created)` (saves the repeat, attaches the listed transactions, which must
  be the user's and in no repeat or it's `NotFound` and nothing is saved; none → `Blank`;
  attached ones after today are marked `repeat_edited`; occurrences after the latest attached
  date through the horizon; bumps the data version, no restore point),
  `dismiss_suggestion(&SuggestionKey) -> SuggestionKey` (stored trimmed, lower case; blank →
  `Blank`; repeating is fine; bumps the data version), `dismissed_suggestions()` (in the
  snapshot). `reset_all` deletes dismissals; restore and undo leave them. `update_transaction` marks an occurrence `repeat_edited`;
  bulk edits, description renames and the import don't. Merges, renames, deleting a
  category and `reset_all` handle repeats too. Every
  query filters on `user_id`, so another user's id behaves like a missing one (`NotFound`,
  or ignored by the bulk and tracking operations). Operations that change several rows run
  in a single DB transaction. `reset_all` clears only that user's data and keeps their
  built-ins.
- Drafts carry account and category **names**. The store resolves them ignoring case within
  the user and creates any that don't exist yet. A blank category becomes "Other".
  New accounts come only from `account_id` (transactions, edits, repeats, suggestions, import), which sets
  `tracked` in the same INSERT from `user_settings.settings -> 'track_new_accounts'` (tracked unless that is
  JSON `false`, matching `UserSettings`' lenient read). The import's `untracked_accounts` and restore insert
  accounts themselves and keep their own flag.
- `secrets.rs`: Argon2id password hashing (PHC strings, run on tokio's blocking pool) and
  `SessionToken` (Debug hides it).
- `rows.rs`: flat `sqlx::FromRow` rows and their conversion into model types.
- `error.rs`: `StoreError` (`Validation`, `Password`, `NotFound`, `UserNotFound`,
  `Duplicate`, `ProtectedCategory`, `BadLogin`, `TwoFactor(TwoFactorError)`, `SchemaOutOfDate`,
  `Crypto`, `Migration`, `Database`). The server maps these to HTTP statuses.
- Queries use runtime `sqlx::query_as` (no compile-time `query!` macros, so no
  database is needed at build time). Migrations are embedded with `sqlx::migrate!`,
  so changing a migration needs a rebuild.

## Schema (`migrations/`)

The baseline `20261211000000_baseline.sql`, then `20261214000000_repeats.sql`,
`20261215000000_reconcile.sql`, `20261216000000_remove_bills.sql` (drops the baseline's
`bills` table; bills are gone), `20261217000000_undo.sql` (`users.data_version`,
`undo_points(id, user_id, kind, label, created_at, data_version, backup JSONB)`) and
`20261218000000_budgets.sql` (`budgets(id, user_id, category_id, start_month (a 1st),
amount_cents ≥ 0)`, unique `(user_id, category_id, start_month)`, FK `(user_id, category_id)` →
`categories` `ON DELETE CASCADE`), `20261219000000_settings_version.sql`
(`users.settings_version BIGINT NOT NULL DEFAULT 0`) and `20261220000000_two_factor.sql`
(`users.totp_secret`/`totp_pending BYTEA` (encrypted), `users.totp_last_step BIGINT`;
`recovery_codes(id, user_id, code_hash, used_at)`, unique `(user_id, code_hash)`;
`remembered_devices(id, user_id, token_hash UNIQUE, label, created_at, last_used_at,
expires_at)`; `two_factor_challenges(token_hash PK, user_id, expires_at, attempts)`; all
`ON DELETE CASCADE`; `sessions.device_id` → `remembered_devices ON DELETE SET NULL`) and
`20261221000000_signed_in_devices.sql` (`sessions.label TEXT`, nullable: what the session signed in from),
`20261222000000_import_profiles.sql` (`import_profiles(id, user_id, name, options JSONB, columns JSONB,
default_account)`, unique `(user_id, lower(name))`, `ON DELETE CASCADE`) and
`20261223000000_low_balance_limits.sql` (`low_balance_limits(user_id, account_id, limit_cents)`, PK
`(user_id, account_id)`, FK `(user_id, account_id)` → `accounts` `ON DELETE CASCADE`; any amount) and
`20261226000000_repeat_suggestions.sql` (`repeat_suggestion_dismissals(user_id, memo_key, amount_cents)`,
PK all three; `memo_key` is the trimmed lower-case description) and `20261228000000_category_groups.sql`
(`category_groups(id, user_id, name)` unique `(user_id, lower(name))`; `category_group_members(user_id, category_id PK
with user, group_id)` with FKs to categories and groups `ON DELETE CASCADE`; `group_budgets(id, user_id, group_id,
start_month, amount_cents ≥ 0)` unique per group and month). They mention
no roles or grants (the Docker init script grants the app role access through default
privileges).

- `users(id, username, password_hash, created_at)`: unique `lower(username)`. A trigger
  gives every new user their own protected "Other" and "Start" categories.
- `sessions(token_hash, user_id, created_at, last_used_at)` and
  `user_settings(user_id, settings JSONB)`.
- Every data table carries `user_id` (`ON DELETE CASCADE`), and names are unique per user.
- `categories(id, user_id, name, is_protected)`: unique `(user_id, lower(name))`. A trigger
  blocks updating or deleting protected rows, except the cascade from deleting their user.
- `accounts(id, user_id, name, tracked)`: unique `(user_id, lower(name))`. Untracked
  accounts (payees, opening balances) are left out of balance totals.
- `transactions(id, user_id, date, memo, amount_cents > 0, category_id, from_account_id,
  to_account_id)`, with a check that from ≠ to.
- `repeats(id, user_id, memo, amount_cents, category_id, from/to_account_id, start_date,
  every > 0, unit ('day'|'week'|'month'|'year'), until?, generated_through)`. Transactions
  gain `repeat_id` (FK `(user_id, repeat_id)` → `repeats`, `ON DELETE SET NULL (repeat_id)`,
  needs Postgres 15+) and `repeat_edited`.
- Reconcile: transactions gain `from_cleared` and `to_cleared` (default false);
  `reconciliations(id, user_id, account_id, statement_date, balance_cents, created_at)`, FK
  `(user_id, account_id)` → `accounts` `ON DELETE CASCADE`.
- Composite foreign keys (`(user_id, category_id)` → `categories (user_id, id)` and the
  same for accounts) stop a row from pointing at another user's rows.

Amounts are always positive. Direction comes from From → To. A tracked account's balance
is money in minus money out.

**Never modify an applied migration.** Add a new timestamped file instead (see the root
CLAUDE.md).

## Tests

- Unit tests sit next to the code in `#[cfg(test)] mod tests`, often with a nested module
  per function under test.
- Integration tests run against a real Postgres through `TestDb::new().await`, one fresh
  migrated database per test on the test server (`testing::TEST_DATABASE_URL`,
  `postgres://postgres:postgres@localhost:5432/transactionsTest`). `TestDb::user(name)`
  creates a user (password `testing::TEST_PASSWORD`) and returns `(User, UserStore)`;
  `TestDb::unmigrated()` skips migrations.
  - `tests/store.rs`: every `UserStore` data operation (as user "alice").
  - `tests/isolation.rs`: users never see or change each other's rows; per-user names,
    built-ins and `reset_all`; settings round trip.
  - `tests/backup.rs`: `backup`/`restore` round trip into another user (repeats with edited and
    deleted occurrences, cleared sides, reconciliations, untracked account, empty category,
    custom settings), replacing data, built-ins, a refused or failing restore changes nothing,
    isolation, 12,000 transactions.
  - `tests/undo.rs`: the data version per method family (and not for settings, `extend_repeats` or a
    failed change), which changes take restore points and their labels, a failed change records
    nothing, keeping 10, `changes_since`, undo (exact data back, settings kept, later changes,
    newer points removed, undo again, another user's → `NotFound`), Restore/Delete all data clear
    points, `ThisAndLater` in the store.
  - `tests/budgets.rs`: `set_budget` (save, normalised month, replace, history order, remove,
    missing → `NotFound`, Start/negative refused, Other allowed, another user's → `NotFound`,
    version bumped, no restore point), snapshot, category delete/rename, merges, Delete all data,
    isolation, undo brings budgets back. `tests/backup.rs`'s `fill` adds budgets (incl. "Other"
    and a 0 entry), so the round trips cover them.
  - `tests/groups.rs`: `set_category_group` (new name, join ignoring case, move, none, built-ins stay protected, another
    user's → `NotFound`, version bumped, category delete drops membership), rename/delete (members kept, duplicate,
    blank, budget dropped, another user's), group budgets (normalised, replace, missing, negative, snapshot), Delete all
    data, undo and a backup round trip. `tests/backup.rs`'s `fill` adds groups (with "Other") and a group budget.
  - `tests/repeat_suggestions.rs`: suggestion from the snapshot, accepting attaches the past
    without duplicates and hides the suggestion, accepting twice / another user's ids is
    `NotFound`, no ids is `Blank`, dismissing (ignoring case, repeat-safe, data version, per user,
    blank refused), `reset_all` forgets dismissals.
  - `tests/low_balance.rs`: `set_low_balance_limit` (save, replace, remove, remove missing, order,
    missing/another user's → `NotFound`, isolation, version bumped, no restore point), snapshot,
    Delete all data, merges (hand over / keep own) and undo. `tests/backup.rs`'s `fill` sets one.
  - `tests/track_new_accounts.rs`: new accounts follow the setting from a saved and an edited transaction, a
    repeat and an import; default and unreadable values track; existing accounts, the import's untracked names
    and restored accounts keep their flag; another user's setting doesn't count.
  - `tests/sync.rs`: `versions()` (start at 0, data moves per data write, settings per save,
    restore moves both, reset/undo keep the settings version, reads and `extend_repeats` move
    neither, per user), `Snapshot::data_version`, `settings_with_version`.
  - `tests/isolation.rs` also checks stored settings JSON with the old `sync_minutes` key loads, and
    that JSON without `amount_words` loads `["PayPal"]` (an empty list round-trips; saved words are cleaned), and that JSON without `folded`/`checklist_hidden` loads the defaults (stored unknown/repeated sections dropped; saved `folded` deduplicated). The settings round trips (`isolation.rs`, `backup.rs`) include `folded`, `checklist_hidden` and `upcoming_days`.
  - `tests/import_profiles.rs`: save (trimmed, ordered, replace ignoring case keeps the id, blank name and missing
    columns refused, version bumped without a restore point, in the snapshot), delete (and missing → `NotFound`),
    isolation, backup/restore carries and replaces them, Delete all data and undo keep them. `tests/backup.rs`'s
    `fill` adds two profiles, so the round trips cover them.
  - `tests/two_factor.rs`: setup (key needed, pending until confirmed, stored encrypted,
    wrong code, ten distinct recovery codes), challenges (right/wrong/reused step/garbage, five
    tries, expiry, no key uses no try, turned off meanwhile), recovery codes (count down, any
    case, once, per user, replaced), devices (another user's/expired ignored, 30 days, newest
    first + current, forget one/all keeps the session, password changes forget them, purge),
    disable (and by the admin), reset keeps it, user delete cascades. Pure TOTP (RFC 6238
    vectors), AES-GCM and key parsing tests are in `store/two_factor.rs`.
  - `testing` helpers: `TEST_SECRET_KEY` / `test_secret_key()`, `totp_code(secret, now)`,
    `two_factor_setup_time()` (2026-01-01, so codes at the real time are never a reused step),
    `TestDb::enable_two_factor(user) -> TwoFactorFixture { secret, recovery_codes }`.
  - `tests/automatic_backups.rs`: one taken with the user's data at `now`, one per UTC day, newest 14 kept and listed newest first, no version bump, `Store::take_automatic_backups` per due user and not twice a day, isolation (another user's → `NotFound`), missing → `NotFound`, restoring one keeps the list, deleting the user deletes them.
  - `tests/users.rs`: users, `authenticate`, passwords, sessions (expiry by moving
    `last_used_at` back with SQL), signed-in devices (labels, order, unknown, expired, other users, sign out the others), deleting a user with data, `check_migrations`.
- Argon2 and blake2 build with `opt-level = 3` in the dev profile (root `Cargo.toml`) so
  tests that create users stay fast.
- Test helpers are allowed to use `unwrap`/`expect`/`panic` (`clippy.toml`).
