# Plan: full backup and restore (roadmap item 6, plus "Delete all data asks for the password")

Decisions (from the user, 2026-12-14):

- **Restore replaces everything.** After a confirmation, all of the user's current data is deleted
  and the backup is loaded, in one database transaction: if anything fails, nothing changes.
- **Back up… and Restore… live on the Settings page**, next to Delete all data.
- **The backup includes the user's settings**, and restore brings them back.
- **Delete all data asks for the password** and offers to back up first. Restore asks for the
  password too (it is just as destructive).

## Backup format (`txn_core::backup`, pure: compiles for wasm)

One JSON file per user, references by **name** (account and category names are unique per user
ignoring case) and by a **file-local id** for repeats, so it never contains database ids:

```json
{
  "format": "txn-backup",
  "version": 1,
  "created_at": "2026-12-14T19:40:00Z",
  "settings": { ...UserSettings... },
  "categories": [ { "name": "Groceries" } ],
  "accounts": [ { "name": "Checking", "tracked": true } ],
  "repeats": [ { "id": 1, "memo": "Rent", "amount": "1500.00" or cents (match how Money serializes elsewhere),
                 "category": "Housing", "from": "Checking", "to": "Landlord",
                 "start_date": "2026-01-01", "every": 1, "unit": "month", "until": null,
                 "generated_through": "2027-12-01" } ],
  "transactions": [ { "date": "...", "memo": "...", "amount": ..., "category": "...", "from": "...", "to": "...",
                      "repeat": 1 | null, "repeat_edited": false, "from_cleared": true, "to_cleared": false } ],
  "reconciliations": [ { "account": "Checking", "statement_date": "...", "balance": ..., "created_at": "..." } ]
}
```

- `categories` lists every category including the built-ins "Other" and "Start" (no protected flag
  in the file; restore matches them to the user's existing built-ins by name).
- `Backup::from_json(&str) -> Result<Backup, BackupError>` parses and calls `validate()`:
  `format` must be `"txn-backup"`; `version` > 1 is "made by a newer version of the app";
  names non-blank and unique ignoring case; every category/account/repeat reference resolves
  (ignoring case); amounts positive; from ≠ to (ignoring case); repeat ids unique;
  `until >= start_date`; `every > 0`. Unknown keys are ignored. `BackupError` displays a
  user-facing message from `messages`.
- `Backup::to_json_pretty()`; `Backup::counts() -> BackupCounts { transactions, repeats, accounts,
  categories, reconciliations }`; `suggested_file_name(date) -> "txn-backup-2026-12-14.json"`.
- Messages (`txn_core::messages`), e.g.:
  - after back up: `Backed up 1,234 transactions, 3 repeats, 12 accounts and 20 categories to "file.json"`
  - restore confirmation: `Replace all your data with the backup from 12/14/2026? It has 1,234
    transactions, 3 repeats, 12 accounts and 20 categories. Everything you have now (N transactions, …)
    will be deleted, and your settings replaced.`
  - after restore: `Restored the backup from 12/14/2026: 1,234 transactions, …`
  - errors: not a backup file, newer version, unreadable JSON (with serde's line/column), the
    specific validation failure (e.g. `Transaction 12 refers to account "Chekcing", which isn't in the backup`).
  - Delete all data prompt text with the password and "Back up first".
  Reuse `plural`/existing count formatting. Write the tests first.

## Store (`txn-core` `db`)

- `UserStore::backup() -> Result<Backup, StoreError>`: reads settings, categories, accounts,
  repeats, transactions (oldest first), reconciliations in one read-only REPEATABLE READ
  transaction so the file is consistent; maps ids to names and repeat ids to file-local ids
  (1, 2, 3… in id order). `created_at` = now (UTC).
- `UserStore::restore(&Backup) -> Result<RestoreSummary, StoreError>`: validates (Validation error
  with the message on failure), then in **one transaction**: delete everything the reset deletes
  (reuse the reset code), replace settings, insert categories (skip names matching the
  built-ins, ignoring case), accounts, repeats (map file id → new id), transactions (in bulk:
  UNNEST or chunked multi-row inserts; backups can hold tens of thousands of rows),
  reconciliations (keeping `created_at`). Does not call `extend_repeats` (`generated_through` is
  restored, the next snapshot load tops up). Another user's data is never touched.
- The reset method now takes nothing new; the **password check is in the server** (below).
- Round-trip test: build data (incl. repeats with edited and deleted occurrences, cleared sides,
  reconciliations, untracked account, empty category, custom settings), `backup()`, restore into a
  different user, `backup()` again: equal apart from `created_at`. Plus: restore replaces existing
  data; a failing restore (e.g. invalid backup) changes nothing; isolation.

## API, server, client

- `GET /api/backup` → `Backup`.
- `POST /api/restore` body `RestoreRequest { password, backup: Backup }` → `RestoreSummary`
  (counts). Raise the body limit for this route (axum's default is 2 MB) to 64 MB with
  `DefaultBodyLimit::max`.
- Delete all data becomes `POST /api/data/reset` body `ResetRequest { password }` → `DataReset`
  (remove `DELETE /api/data`; avoids DELETE bodies, which proxies may drop).
- Restore and reset check the password like `PUT /api/password` does: 429 `TooManySignIns` while
  locked (before checking), a wrong password is 401 `BAD_LOGIN` and counts as a failure for that
  user/IP, success clears counts. Hide the password in `Debug` for both request types.
- Route table in `api/mod.rs` docs, `ApiRequest` builders + tests, handlers + `tests/api.rs`,
  `txn-client` methods (`backup`, `restore`, `reset_data(password)`) + tests, CLAUDE.md files.
- Clients must treat `BAD_LOGIN` from these two routes as "Wrong password" shown in the dialog,
  **not** as signed out (same as Change password today).

## UIs (tui, desktop, web — parity)

Settings page gains **Back up…** and **Restore…** next to Delete all data.

- **Back up…**: fetch `GET /api/backup`, write `to_json_pretty()` to a file named
  `suggested_file_name(today)`. Terminal: a path prompt like Export (relative path → current
  folder; Enter or Ctrl+S writes, Esc cancels). Desktop: `prompt_for_new_path`. Web: download
  (reuse the export download helper). Status: the "Backed up …" message; errors in the status.
- **Restore…**: choose a file (terminal: path prompt; desktop: `prompt_for_paths`; web: file input),
  parse with `Backup::from_json` on the client (errors shown before anything is sent), then a
  confirmation dialog with the restore confirmation text, a Password field and Restore / Cancel.
  Restore is disabled until a password is typed. On success: reload the snapshot, apply the
  restored settings (theme, colours, start page…), status "Restored …". Wrong password: the
  dialog stays open with "Wrong username or password"-style message from core (add a
  `messages::wrong_password()` if none fits); 429 shows the too-many message.
- **Delete all data**: the confirmation now has a Password field (terminal: replaces typing
  `DELETE`; Enter confirms) and a **Back up first** action that runs Back up… and returns to
  the dialog. Delete is disabled until a password is typed. Same wrong-password handling.
- Tests first for the state/flow logic in each crate; update each crate's CLAUDE.md.

## README

Behaviour notes: a Back up / Restore bullet (what's in the file, replace-everything, password,
keys per app), and update the Delete all data sentence (password, Back up first). Roadmap: tick
item 6 and the "Delete all data" improve item.

## Done when

`cargo fmt --all -- --check`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, core
wasm clippy (`--no-default-features --target wasm32-unknown-unknown`), `cargo test -p txn-desktop`,
desktop clippy, `cargo test -p txn-web`, web wasm clippy all pass.
