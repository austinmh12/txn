# Roadmap: suggested features

Suggestions from a review of the apps on 2026-12-14, roughly in order of value. Each item is
sized to be done as one chunk (core → server → client → tui, desktop, web → README), following
the ground rules in [CLAUDE.md](../CLAUDE.md). Tick an item off when it ships.

## Add

- [ ] **1. Monthly budgets per category.** The Details page shows what was spent but nothing to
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
- [ ] **7. Undo for bulk changes.** Account merges, rename by pattern, bulk edit and deletes have
  no undo. Keep a server-side change log per bulk operation, or at least "Undo last bulk change".
- [ ] **8. Split transactions** (one receipt, several categories). Needs a schema change; most
  useful once budgets exist.
- [ ] **9. Bulk edits for future transactions.** Bulk edits to transactions could include a option
  to only update current and future transactions, leaving all past transactions alone. Useful for
  if a repeating entry value has changed moving forward, such as rent increasing after a lease
  is renewed.

## Improve

- [ ] **Sync.** Every change reloads the whole snapshot, and the default automatic sync is every
  60 minutes, so a second device can be an hour behind. Add a cheap change check (a version or
  ETag that changes on every write, polled every 30–60 seconds) or server-sent events, then
  remove the "Sync every N minutes" setting.
- [ ] **The "PayPal" rule is hard-coded.** Make `MATCH_AMOUNT_TOO` in `txn-core/src/bulk.rs` a
  per-user list in settings (Venmo, Amazon, Square…).
- [x] **Delete all data** should ask for the password, like Change password, and offer a backup
  download first (item 6).
- [ ] **Details** could compare with the previous month and the same month last year.

## Remove or clean up

- [ ] **Stray build folder** `crates/txn-core/src/target/` (about 4.3 GB, untracked and
  ignored): a cargo run with a relative `--target-dir` from inside `src`. Safe to delete.
- [x] **Bills as a separate concept.** A bill is a memo template that fills in the form. Once
  stored repeat rules (item 2) and remembered import answers (item 3) exist, bills could become
  one or the other, removing a page and a table.
- [ ] **"Sync every N minutes"**, once sync detects changes itself.
