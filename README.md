# Transaction App

A multi-user budgeting app with one shared core, an API server in front of Postgres, and three
interfaces: terminal, desktop and web. Each person signs in to their own account and only
ever sees their own transactions, bills, accounts, categories and settings.

| Crate | What it is |
|---|---|
| `crates/txn-core` | Domain model, shared form/sort/balance logic, settings, Postgres store (sqlx, feature `db`) |
| `crates/txn-server` | JSON API (axum), the only thing that talks to the database; also serves the web app |
| `crates/txn-client` | HTTP client for the API, used by the terminal and desktop apps |
| `crates/txn-admin` | Admin command line: run migrations, add and manage users |
| `crates/txn-tui` | Terminal UI (ratatui) |
| `crates/txn-desktop` | Desktop UI (gpui + gpui-kit) |
| `crates/txn-web` | Web UI (yew, built with trunk) |

## Deploy

`docker-compose.yml` runs Postgres (with a limited `txn_app` role for the server) and the
server, which also serves the web app. See [docker/README.md](docker/README.md):

```sh
cp .env.example .env                 # set POSTGRES_PASSWORD and TXN_APP_PASSWORD
docker compose up -d db
txn-admin --database-url postgres://postgres:<password>@localhost:5433/transactions migrate
txn-admin --database-url … add-user alice     # prompts for the password
docker compose up -d server          # http://<host>:3000; put it behind HTTPS
```

There is no sign-up: the admin creates accounts with `txn-admin add-user`, and
`set-password`, `remove-user` and `list-users` manage them. The server refuses to start
until `txn-admin migrate` has brought the schema up to date.

## Run locally

```sh
# a scratch database on the local test server, never a real one
cargo run -p txn-admin -- --database-url postgres://postgres:postgres@localhost:5432/txn_dev migrate   # creates txn_dev
cargo run -p txn-admin -- --database-url postgres://postgres:postgres@localhost:5432/txn_dev add-user alice
cd crates/txn-web && trunk build && cd ../..
DATABASE_URL=postgres://postgres:postgres@localhost:5432/txn_dev cargo run -p txn-server
cargo run -p txn-tui                 # sign in to localhost:3000
cargo run -p txn-desktop
# web: http://127.0.0.1:3000, or `trunk serve` in crates/txn-web → http://127.0.0.1:8080
```

## Desktop installer (Windows)

```sh
cargo install cargo-packager --locked     # once
cargo packager -p txn-desktop --release   # → target/release/txn-desktop_<version>_x64-setup.exe
```

The setup wizard installs "Transactions" for the current user (no admin prompt) under
`%LOCALAPPDATA%`, with a Start menu shortcut and an uninstaller. It doesn't bundle a server:
the app signs in to whichever `txn-server` you enter. Uninstalling leaves the remembered
sign-in and import drafts in `%APPDATA%\txn-desktop`. Bump `version` in the root
`Cargo.toml` before building a new release, so the installer upgrades the old one.

## Test and lint

DB tests create a throwaway `txn_test_*` database per test on the local test server
(`postgres://postgres:postgres@localhost:5432/transactionsTest`, see `txn_core::testing::TestDb`)
and drop it afterwards. They never touch the `transactions` database.

```sh
cargo test                            # core, server, client, admin, tui (default members)
cargo test -p txn-desktop
cargo test -p txn-web
cargo clippy --all-targets -- -D warnings
cargo clippy -p txn-web --target wasm32-unknown-unknown -- -D warnings
```

## Behaviour notes

- Every interface opens on a sign-in page for your own account (accounts are created by the admin with `txn-admin add-user`; there is no sign-up). Terminal and desktop ask for Server (the `txn-server` address, e.g. `https://budget.example.com` or `localhost:3000`; e.g. `http://192.168.1.78:3000` on a home network; with no scheme, localhost and private-network IP addresses such as `192.168.x.x` or `10.x.x.x` use http, and host names and public addresses use https), Username, Password and Remember me; the web app signs in to the server that served it, so it asks only for Username, Password and Remember me. While connecting it shows "Signing in…"; a failure says why ("Wrong username or password", the server couldn't be reached, or a missing field) and moves the cursor to the field to fix. The cursor starts in the first empty field, or in Password when the server and username are remembered. Remember me keeps the server and username on this device, never the password (terminal and desktop: `remember_server` / `remember_username` in `<config dir>/txn-tui|txn-desktop/settings.toml`; web: the username in browser storage `txn-web.sign-in`); signing in with it unticked forgets them. After signing in, the status says "Signed in as alice" and the app opens your startup tab. Terminal: Tab/↓ and Shift+Tab/↑ move, Space ticks Remember me, Enter signs in from any field, Esc or Ctrl+C quits. Desktop: the password has a show/hide toggle, and the sign-in page uses the last signed-in user's theme and colours (kept on this computer).
- You see only your own data: transactions, bills, accounts and categories belong to your account, names only need to be unique within it, and every account starts with its own "Other" and "Start" categories. A session lasts until you sign out or 30 days without use. If the server no longer knows your session (signed out elsewhere, expired, or your password was changed on another device), the next action returns to the sign-in page with "Not signed in. Sign in again." Settings → Sign out (terminal: `s`, or Enter on "Sign out") ends the session and returns to the sign-in page ("Signed out"); an unfinished import is kept.
- Your settings — startup tab, Sync every N minutes, how many categories or accounts the Details pies show, theme and colours — are saved to your account on the server and shared by all three apps (the terminal has no theme or colours, but keeps yours). Changes apply at once and are saved straight away (web colours are saved when the picker closes); if saving fails the status line says so and, in the terminal, the old value stays.
- Settings → Change password (terminal: `p`, or Enter on "Change password") asks for the current password and the new one twice; the new one needs at least 8 characters and must match its confirmation. Success shows "Password changed" and you stay signed in, while your other sessions are signed out. A wrong current password is reported without signing you out. The admin can also reset a password with `txn-admin set-password`, which signs that user out everywhere.
- Save needs a positive amount and both From and To. Unknown account and category names are created on save, matched ignoring case. A blank category saves as "Other".
- Typing in an account or category field lists matching names (up to 20, leaving out a name typed exactly); a blank field lists nothing. Web: the list opens under the field; tap or click a name, or pick with ↑/↓ and Enter, and Esc closes it. It works on phones, where the page also wraps its tabs onto several rows and fits the screen: a wide table scrolls sideways inside its panel.
- Web: every edit opens in a dialog over the page: Edit on Transactions and Bills (the Bills side panel is always New Bill), Rename on Categories and Accounts, Rename descriptions… and the Accounts Rename… pattern, and Edit and Fix on Import rows. Cancel or Esc closes it without saving; clicking outside does nothing, so a stray tap doesn't lose an edit.
- Typing a memo that matches a bill fills in the bill's amount, category and accounts.
- A new entry can repeat every N days, weeks, months or years (Repeat, Every, Until). A blank Until means December 31 of the entry's year; the form says how many transactions Save creates and over which dates, and they are saved together in one database transaction (at most 1,000). Monthly repeats keep the day of the month, using the last day of shorter months. Terminal: ←/→ on Repeat.
- The Entry page's Check Balance box compares an amount you type (e.g. from a statement) with the chosen account's balance at the end of the form's date and shows the difference (typed − balance).
- The Bills table sorts by any column (click a header; terminal: ←/→ and `s`); it starts sorted by memo, A to Z.
- The Categories and Accounts lists have a name filter (terminal: `/`). On the Accounts page the filter also limits the balance grid, and Track all / Untrack all (terminal: `T`) changes just the listed accounts: it tracks the untracked ones, or untracks them all when every one is already tracked.
- On the Accounts and Lookahead balance grids the Date column stays in place while the account columns scroll left and right (terminal: ←→ scroll only the account columns).
- Renaming an account to another account's name (ignoring case) asks to merge them: its transactions and bills move to the other account, transactions between the two are deleted (they would go from the account to itself), and the renamed account is deleted.
- Rename accounts by pattern (Accounts page: Rename…; terminal: `R`) gives every account whose whole name matches a regular expression (ignoring case, e.g. `Amazon.*`) the new name. Names are unique, so the matches become one account: they merge into the account already called the new name, or else into the first match, which takes the name. Merging works as above, and the whole rename is saved in one database transaction after you confirm what moves and what is deleted.
- The Transactions search accepts regular expressions, matched anywhere and ignoring case (`^amazon`, `gas|fuel`); text that isn't a valid expression is searched for as typed. Rename descriptions (terminal: `R`) gives every transaction whose whole description matches a pattern (ignoring case, e.g. `Amazon.*`) a new description, after showing what matches and asking to confirm.
- "Other" is built in and can't be renamed or deleted. Deleting a category moves its transactions and bills to "Other".
- "Start" is also built in and locked. Use it for an account's starting balance, e.g. 1,000.00 from "Opening Balance" (mark it untracked) to "Checking", category Start. Start transactions count toward balances and the Summary page but are left off the Details page.
- Accounts marked untracked (e.g. payees) are left out of the balance totals.
- Every interface opens on the Summary page: each tracked account's balance at the start of the chosen month (end of the previous day) and at the end of its last day. End balances are green when up, red when down and yellow when unchanged. Future months include scheduled transactions. Pick the month with ◀/▶, the month/year picker or "This month" (terminal: ←→ month, `[`/`]` year, `t` this month, `g` type a month).
- The Details page totals money moved per category for the chosen month, its year to date (Jan 1 through the end of that month) and all time — both up to today, leaving out future-dated transactions —, plus a Jan–Dec grid for that year with larger months shaded deeper. **Income** is money moving from an untracked account into a tracked one, **Transfers** move between two tracked accounts (car loan, credit card payments), and everything else is **Debit**. Categories are alphabetical. By default the tables (month and Jan–Dec) list only the categories with money moved in the chosen month; "Show all categories" ("Show all accounts" in the Account view; terminal: `s`) lists every category except Start, or every tracked account, in every section, with dashes where nothing moved. It keeps its choice like the toggle below. Section totals always count everything. Each section with money also has a three-ring pie: the outer ring is the chosen month, the middle ring the year to date and the inner disc all time, each slice a category's (or account's) share of that period, with the same colour in every ring; the legend lists each one's three shares (M · YTD · All). A pie shows only the section's top 5 categories or accounts (ranked by the month, then the year to date, then all time; the same ones in every ring), and combines the rest into a grey "Everything else" slice so each ring still adds up to 100%. Settings → "Pie charts show the top N categories or accounts" changes the 5: a whole number from 1 to 8, applied on Enter (desktop and web also when the box loses focus; web also with its arrows; terminal: select it with ↑↓ and type, Esc puts back the saved value). Any other value shows an error and keeps the old one; the status line then reads "Pie charts show the top N categories or accounts". The pies always include every category, whatever the filter. Desktop and web: hovering a slice (web on phones: tapping it) shows its name, period, share and amount, e.g. "Rent · Month · 75% · $1,500.00". Web: the pie sits beside its table (under it on phones). Terminal: the pies are drawn in Braille beside the month table on terminals at least 110 columns wide, below it on tall ones, and left out on small ones such as 80×24. A Category | Account toggle switches the rows between categories and tracked accounts: in the Account view each tracked account's Income is money that arrived in it, its Debit is its spending (money it paid to untracked accounts) and its Transfers out are payments from it to other tracked accounts (credit card, loan, savings); the sections, periods, pies, filter and Jan–Dec grid work as in the Category view. The toggle starts on Category and keeps its choice through syncs and month changes (web: like the month, it resets when you leave the Details page). Terminal: `a` switches between Category and Account. Terminal: Tab or `v` switches between the month and year tables, ↑↓ scroll.
- The Import page reads a CSV file (desktop/web: file dialog; terminal: type the path and press Enter). Date, Description (or Memo) and Amount columns are required; Category, From and To are optional; other columns are ignored. Dates are `M/D/YYYY` or `YYYY-MM-DD`; amounts may use `$`, commas, a minus sign or `(parentheses)`. Any unreadable row blocks the import and every problem row is listed. The default account fills the From side of negative amounts and the To side of positive ones; for any other blank account you type one, Skip (use the row's description) or Skip all. An answer also fills the same side of every other row with the same description (ignoring case and spaces) that has no answer yet; blank descriptions are never matched, and descriptions containing "PayPal" (debits and transfers to PayPal) only match rows with the same amount too. Accounts created from descriptions start untracked; other new accounts and categories are created as usual. Rows identical to an existing transaction (date, description, amount, From and To) are skipped, and the whole import is saved in one database transaction. Any row can be edited before importing (Edit; terminal: Tab to the preview, ↑↓, Enter): a changed account is used as if the file named it, a cleared one is asked about again. Rename descriptions (terminal: Ctrl+R) works like the Transactions page's but on the file's rows, before anything is saved, so it changes them straight away without asking; accounts taken from a description follow the new one. Terminal keys: Tab move · Enter load/use/import · Ctrl+K skip · Ctrl+A skip all · Ctrl+S import · Esc close file.
- The first time the Transactions table is shown after the app starts (or after signing in again), it scrolls to today's transactions, or if there are none to the latest date before today (terminal: selects that row; web: centres it). After that it keeps your position, through syncs, edits and switching pages.
- When editing a transaction on the Transactions page, "Also apply to N other transactions with this description" (terminal: Ctrl+B) copies the fields you changed — description, category, From, To; never date or amount — to every other transaction with the same description (ignoring case and spaces). Descriptions containing "PayPal" only match the same amount too. Matches that would end up with the same From and To are left out, and everything is saved in one database transaction. The matching rule lives in `txn-core/src/bulk.rs` (`MATCH_AMOUNT_TOO`) and is shared with the import.
- The Summary chart plots daily balances of up to 8 accounts on one dollar axis. It starts with the 8 largest; toggle accounts with the swatch/checkbox beside each row (terminal: ↑↓ pick, Space toggle, `a` back to the largest). An account keeps its colour while it stays charted.
- The Settings page (terminal: F10 / Alt+0) chooses the theme — Light, Dark or System, starting on System (desktop and web only; saved to your account) — and has Delete all data, which permanently removes every one of your transactions, bills, accounts and categories except the built-in "Other" and "Start", after a confirmation (terminal: type `DELETE` and press Enter).
- The Lookahead page (between Entry and Bills) shows each tracked account's end-of-day balance for today and the next N days, one row per date, including scheduled transactions. Days starts at 14 and takes a whole number from 1 to 365; an invalid value keeps the current table. Desktop applies it on Enter or leaving the box, web as you type. Terminal: type digits and press Enter (Esc undoes typing), ↑↓/PgUp/PgDn/Home/End move through the days, ←→ scroll the account columns.
- Sync reloads all your data from the server, so changes saved in another app (or another copy of this one) show up: a Sync button at the right of the tab bar on desktop and web (shows "Syncing…" while loading), F12 in the terminal (works on every page, even while typing or with a dialog open). It shows "Synced with the database", or the error. Every app also syncs on its own every N minutes, silently unless it fails; any reload restarts the countdown. N is set on the Settings page under "Sync every [N] minutes": a whole number from 1 to 60, default 60, taking effect immediately (saved to your account; desktop and terminal apply it on Enter, or on desktop also when the box loses focus; web when the box changes). A sync never loses work in progress: half-filled forms, open dialogs and edits, the Import page, filters, sorting, the chosen month and the Lookahead days are kept.
- Terminal page keys: F1–F10 or Alt+1–9 and Alt+0, in tab order (Summary, Details, Entry, Lookahead, Bills, Categories, Accounts, Transactions, Import, Settings).
- The Entry page's Clear button (terminal: Ctrl+L) resets the new-transaction form to how it opens: every field blank, repeat off, date today. Nothing is saved or deleted. Unlike the reset after Save, it does not keep the date.
- Settings also picks the startup tab (every interface) and, on desktop and web, Accent, Good, Neutral and Bad colours (each with Reset; text on them switches between dark and light automatically).
- The Import page also has Export transactions, which writes transactions to a CSV file in the same columns the import reads (`Date,Description,Amount,Category,From,To`, positive amounts, both accounts named), oldest first, so the file can be imported again (its rows are then skipped as duplicates). Optional From and Until dates limit it to that range, both days included; leave either blank for no limit, so both blank exports everything, future-dated transactions included. The suggested file name follows the range (`transactions.csv`, `transactions-2026-01-01-to-2026-12-31.csv`). Afterwards it says "Exported N transactions to "file.csv""; a bad date, From after Until, or a range with no transactions is reported and nothing is written. Terminal: Ctrl+E on the Import page (with or without a file loaded) opens it; type the optional From and Until dates and the file path (suggested from the dates; a relative path goes in the current folder), move with Tab or ↑↓, and press Enter on File or Ctrl+S to write it, or Esc to cancel. Web: the browser downloads the file.
- Import options: "First row is a header" (on by default; columns are then matched by name), "Skip rows" (counted after the header) and a column mapping with a preview, so files without a header or with other column names can be imported. Rows that can't be read no longer block loading: they are listed with the failing fields highlighted to fix or remove, and Import waits until none remain. An unfinished import is saved automatically on this device, separately for each server and username (desktop/terminal: `<config dir>/txn-desktop|txn-tui/import-draft-<server>-<user>-<hash>.json`; web: browser storage per username), and restored the next time that user signs in; a damaged draft is kept with a `.bad` suffix. Close import offers Save copy (a CSV of the current rows that can be imported later), Discard, or Cancel.
- An imported row can never have the same From and To account (ignoring case). A file row that names the same account twice is listed as a row to fix with both fields highlighted; an answer, row edit or fix that would do it is refused; the default account and Skip / Skip all leave that side to be asked instead (the question says when the default account was already the other side).
