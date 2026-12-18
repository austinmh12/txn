# Roadmap: suggested features

Suggestions from a review of the apps on 2026-12-14, roughly in order of value. Each item is
sized to be done as one chunk (core → server → client → tui, desktop, web → README), following
the ground rules in [CLAUDE.md](../CLAUDE.md). Tick an item off when it ships.

## Add

- [x] **1. Monthly budgets per category.** The Details page shows what was spent but nothing to
  compare it with. A monthly target per category, with budget, actual and remaining on Details
  (and maybe a bar on Summary), reusing the per-category totals Details already calculates.
- [x] **2. Repeating entries that keep going.** A repeat is saved today as up to 1,000 separate
  transactions, and a blank Until stops on December 31, so rent entered in November drops out of
  Lookahead and future Summary months in January. Store the rule itself (a `schedules` table)
  and keep generating occurrences from it, so a whole series can be edited or ended at once.
  Bills could then gain a due date and show as "upcoming".
- [x] **3. Remember import answers between imports.** Accounts typed for a description during
  an import only fill other rows of the same file. Remembering description → account/category
  for each user would remove most of the manual work in a monthly CSV import. The matching in
  `bulk.rs` and `matching` already does the hard part.
- [x] **4. Reconciling against statements.** Check Balance is a one-off comparison. Add a
  "cleared" flag on transactions and a reconcile step ("statement ends 12/31 at $X; tick the
  transactions that cleared") to catch missing or duplicate imports.
- [x] **5. Limit sign-in attempts.** `sign_in` in `crates/txn-server/src/routes.rs` only logs a
  refused sign-in. Limit attempts per username and per IP address (e.g. a short lockout after N
  failures) before the server is reachable from outside.
- [x] **6. Full backup and restore.** Export writes transactions only, leaving out bills,
  tracked flags, empty categories and settings. Delete all data can't be undone, so add a full
  per-user JSON backup and restore.
- [x] **7. Undo for bulk changes.** Account merges, rename by pattern, bulk edit and deletes have
  no undo. Keep a server-side change log per bulk operation, or at least "Undo last bulk change".
- [x] **9. Bulk edits for future transactions.** Bulk edits to transactions could include a option
  to only update current and future transactions, leaving all past transactions alone. Useful for
  if a repeating entry value has changed moving forward, such as rent increasing after a lease
  is renewed.

## Improve

- [x] **Sync.** Every change reloads the whole snapshot, and the default automatic sync is every
  60 minutes, so a second device can be an hour behind. Add a cheap change check (a version or
  ETag that changes on every write, polled every 30–60 seconds) or server-sent events, then
  remove the "Sync every N minutes" setting.
- [x] **The "PayPal" rule is hard-coded.** Make `MATCH_AMOUNT_TOO` in `txn-core/src/bulk.rs` a
  per-user list in settings (Venmo, Amazon, Square…).
- [x] **Delete all data** should ask for the password, like Change password, and offer a backup
  download first (item 6).
- [x] **Details** could compare with the previous month and the same month last year. (Done together with merging Details into the Summary page.)

## Remove or clean up

- [x] **Stray build folder** `crates/txn-core/src/target/` (about 4.3 GB, untracked and
  ignored): a cargo run with a relative `--target-dir` from inside `src`. Safe to delete.
- [x] **Bills as a separate concept.** A bill is a memo template that fills in the form. Once
  stored repeat rules (item 2) and remembered import answers (item 3) exist, bills could become
  one or the other, removing a page and a table.
- [x] **"Sync every N minutes"**, once sync detects changes itself.

## Readability and ease of use

Suggestions from a review on 2026-12-16, after Summary and Details were merged. Suggested order:
1–4 first (small, and they make the Summary tables easier to read), then 5–7.

- [x] **1. Red means bad only.** The Jan–Dec grid shades big months pink-red, while red also marks
  an over-budget month, so the two are hard to tell apart. Shade by size in a neutral colour
  (blue or grey) and keep red and green for good and bad.
- [x] **2. Calmer comparison columns.** Every change gets a filled cell, so the table reads as a
  patchwork. Colour the text instead of the cell, and only when the change matters (for example
  over 10% and over $25; thresholds in core).
- [x] **3. Arrows as well as colour.** Add ▲/▼ to the change and Left cells, so the direction
  doesn't depend on colour alone (colour blindness, printouts).
- [x] **4. Explain figures on hover.** A comparison cell shows "Nov $2,526.99 → Dec $26.99 (−99%)";
  a YTD Budget or YTD Left cell says which budgeted months it counts. The text comes from core
  `messages`; the terminal shows it in a line for the selected row.
- [x] **5. Collapsible Summary sections.** Balances, chart, budgets, month table and year grid can
  each be folded away, and the app remembers which ones are folded (per user setting). Desktop and
  web also get a small jump bar under the month picker (Balances · Budgets · Month · Year).
- [x] **6. A summary line per section.** Above each of Income, Debit and Transfers, for example
  "Debit $748.46 · ▼ $5,250.95 vs Nov · $2,324.83 left", so the picture comes before the detail.
- [x] **7. First-run guidance.** A new account with no data shows a short checklist instead of empty
  tables: add an account, set its starting balance (the built-in "Start" category and an untracked
  "Opening Balance" account), then enter or import transactions.
- [x] **8. Empty states that say what to do next.** "No transactions yet" points to Entry or Import,
  and an empty Budgets panel points to Categories → Budget….
- [x] **9. Terminal `?` help.** An overlay listing every key for the current page (and the focused
  part of Summary), since the footer can't fit them all.
- [x] **10. Transactions as cards on phones.** On narrow screens the web Transactions page shows one
  card per transaction instead of a table you scroll sideways.

## Next suggestions

Suggestions from a review on 2026-12-16, after the readability section shipped. Suggested order:
1–2 first (they protect what is already built), then 4–5 (the biggest monthly time savers).

### Make sure what's built works

- [ ] **1. Review on screen, then merge `revamp`.** ([#1](https://github.com/austinmh12/txn/issues/1)) Much of the branch's visual work (tooltips,
  folding, jump bars, phone cards, empty-state buttons) is covered only by "it draws" tests. Walk
  through each app, fix what turns up, then open a PR into `trunk`.
- [ ] **2. Continuous integration.** ([#2](https://github.com/austinmh12/txn/issues/2)) Run fmt, `cargo test`, clippy and the desktop and web checks
  (`cargo test -p txn-desktop`, `-p txn-web`, the wasm clippy, `trunk build`) on every push, with a
  Postgres service for the DB tests. A plain `cargo test` skips desktop and web today.
- [x] **3. Browser tests for the web app.** ([#3](https://github.com/austinmh12/txn/issues/3)) A few Playwright tests (sign in, add a transaction,
  Summary at phone width, a tooltip) to catch layout breaks such as the year-grid sticky header bug.

### Less work every month

- [x] **4. Import profiles per bank.** ([#4](https://github.com/austinmh12/txn/issues/4)) Save the column mapping, rows to skip and default account as
  a named profile ("Chase checking") and pick it when loading a file, so a monthly import is one step.
- [ ] **5. Match transfers across files.** ([#5](https://github.com/austinmh12/txn/issues/5)) A card payment appears in both the checking CSV and the
  card CSV. On import, find the pair (same amount, a few days apart, opposite accounts) and offer to
  keep one transfer instead of two transactions.
- [ ] **6. Suggest repeats from history.** ([#6](https://github.com/austinmh12/txn/issues/6)) When the same description and amount recur monthly (rent,
  subscriptions), offer to turn them into a repeat with one click.
- [ ] **7. Low-balance warnings.** ([#7](https://github.com/austinmh12/txn/issues/7)) Lookahead already projects balances: flag the first day a tracked
  account would drop below a limit you set, and show a warning on Summary when it falls inside the
  Lookahead window.

### The bigger picture

- [ ] **8. Net worth over time.** ([#8](https://github.com/austinmh12/txn/issues/8)) A chart of the tracked accounts' total, month by month for the
  last year or two (the month-end balances already exist).
- [ ] **9. Category groups.** ([#9](https://github.com/austinmh12/txn/issues/9)) Categories can sit under a group (Food → Groceries, Restaurants);
  Summary totals groups (expandable) and budgets can be set per group.

### Safety and housekeeping

- [ ] **10. Automatic server backups.** ([#10](https://github.com/austinmh12/txn/issues/10)) A daily backup per user, keeping the last 14, so an accident
  between manual Back ups can be undone.
- [x] **11. Signed-in devices.** ([#11](https://github.com/austinmh12/txn/issues/11)) Settings lists your sessions (device, last used) and can sign out
  the others (`Store::delete_other_sessions` already exists).
- [x] **12. Two-factor sign-in, with "remember this device".** Optional per user: an authenticator
  app (TOTP, RFC 6238) set up from Settings with a QR code, confirmed with a code, plus one-time
  recovery codes. Sign-in then asks for the 6-digit code after the password in every app (terminal,
  desktop, web). A "Remember this device for 30 days" box skips the code on that device: the server
  issues a separate long-lived device token (only its hash stored, like sessions), the web keeps it
  in an HttpOnly cookie and terminal/desktop in their device settings, never the password or the
  TOTP secret. Settings lists remembered devices and can forget them; changing the password or
  turning 2FA off forgets all. Code attempts count toward the existing sign-in limits; the admin CLI
  can turn 2FA off for a locked-out user.
- [ ] **13. Split `messages.rs`.** ([#12](https://github.com/austinmh12/txn/issues/12)) It is well over 2,000 lines; one file per area (budgets, sync,
  import, …) behind the same `messages::` paths.
