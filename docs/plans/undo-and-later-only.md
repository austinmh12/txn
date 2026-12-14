# Plan: undo for bulk changes (roadmap 7) and "this and later" bulk edits (roadmap 9)

Decisions (from the user, 2026-12-14):

- **Undo uses restore points.** Before each bulk change the server saves the user's data in the
  backup format (`txn_core::backup::Backup`, item 6). Undo puts it back exactly, in one
  transaction. Changes made after the bulk change are undone too; the confirmation says how many.
  The last 10 restore points per user are kept.
- **Undoable:** account merges (rename into an existing name), Rename accounts by pattern, Rename
  descriptions, the edit dialog's "Also apply to N other transactions" bulk edit, category deletes,
  repeat edits and deletes, and imports. Not Restore or Delete all data (backups cover those).
- **Item 9:** the bulk edit gains **"Only this and later ones"**: it applies to matching transactions
  dated on or after the one being edited. When it is on, a changed **amount** is copied too; applying
  to all matches still never copies the amount.

## Undo

### Schema (new migration `crates/txn-core/migrations/20261217000000_undo.sql`, LF)

```sql
CREATE TABLE undo_points (
    id          BIGSERIAL   PRIMARY KEY,
    user_id     BIGINT      NOT NULL REFERENCES users ON DELETE CASCADE,
    kind        TEXT        NOT NULL,      -- UndoKind key, e.g. 'merge_accounts'
    label       TEXT        NOT NULL,      -- what was done, from messages, e.g. 'Merged "Ally 2" into "Ally"'
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    data_version BIGINT     NOT NULL,      -- the user's data version right after the change
    backup      JSONB       NOT NULL       -- the data before the change (Backup)
);
CREATE INDEX undo_points_user_idx ON undo_points (user_id, id);

ALTER TABLE users ADD COLUMN data_version BIGINT NOT NULL DEFAULT 0;
```

(Adjust if a cleaner home for `data_version` exists; it is also what roadmap "Sync" will want.)

### Data version

Every user-initiated write method on `UserStore` (create/update/delete of transactions, repeats,
accounts, categories, tracked flags, reconcile, imports, the bulk changes, settings are excluded)
increments `users.data_version` by 1 in the same transaction. `extend_repeats` (automatic) does
not. Write one helper and call it everywhere; a test per method family that the version moves.

### Recording a restore point

For each undoable operation, inside the operation's own transaction and **before** changing
anything: build the user's `Backup` (reuse the code behind `UserStore::backup`, on the same
transaction), then do the change, bump the version, and insert the `undo_points` row with
`data_version` = the new version and a label from `txn_core::messages` (e.g. `Merged "Ally 2" into
"Ally"`, `Renamed 3 accounts to "Amazon"`, `Renamed 14 descriptions to "Spotify"`, `Changed 12
transactions like "RENT"`, `Deleted category "Gas"`, `Edited repeat "Rent"`, `Deleted repeat "Rent"`,
`Imported 120 transactions from "bank.csv"`). Then delete the user's points beyond the newest 10.
A failed operation leaves no point. Restore and Delete all data delete all of the user's undo
points (the old data no longer applies).

The import request needs the file name for the label if it doesn't carry one; add it (optional,
falls back to "Imported 120 transactions").

### Listing and undoing

- `UndoKind` enum + `UndoPoint { id, kind, label, created_at, changes_since }` in `txn_core`
  (pure types in `api` or a small `undo` module; wasm-safe). `changes_since` = current
  `data_version` − point's `data_version` (writes made after it, not counting the change itself).
- `UserStore::undo_points() -> Vec<UndoPoint>` newest first.
- `UserStore::undo(id) -> UndoSummary` in one transaction: load the point (another user's →
  NotFound), restore its backup **keeping the user's current settings** (reuse the restore code
  without the settings step and without the password), then delete that point and every newer
  one, bump the version. Older points stay, so the user can undo again.
- Messages: `confirm_undo(&UndoPoint)` — `Undo "Merged "Ally 2" into "Ally"" from 3:42 PM? Your data
  goes back to how it was before it.` plus, when `changes_since > 0`, ` 3 changes made since will
  also be undone.` (singular/plural); `undone(&UndoPoint)` — `Undid "…"`; `no_undo` — `Nothing to undo`.
  After each undoable bulk change, its existing status message gains ` (Settings → Undo to reverse)`
  — or add a separate `UNDO_HINT` that UIs append; choose one, use it everywhere.
- API: `GET /api/undo` → `Vec<UndoPoint>`; `POST /api/undo/{id}` → `UndoSummary` (counts restored).
  No password (it restores the user's own recent data after a confirmation). Builders, handlers,
  client methods, tests, route table, CLAUDE.md.

## "This and later" bulk edit (item 9)

- `txn-core/src/bulk.rs`: the bulk-edit plan takes a scope: `All` (today's behaviour) or
  `ThisAndLater` (matches dated on or after the edited transaction's **original** date — say which
  in a doc comment; if the date is changed in the dialog, use the edited transaction's new date and
  test it). With `ThisAndLater`, a changed amount is copied to the matches as well. The count in
  "Also apply to N other transactions" follows the scope. Tests first.
- The request type for the bulk edit gains the scope (serde default `All`, so older clients still
  work). Server and store apply it; the restore point is recorded as above.
- Messages: the checkbox label `ONLY_THIS_AND_LATER` ("Only this and later ones"), and the
  "Also apply…" text may mention the amount when it will be copied ("…, amount included").

## UIs (tui, desktop, web — parity)

- Transactions edit dialog: under "Also apply to N other transactions", an "Only this and later
  ones" checkbox, enabled only when Also apply is ticked; N updates as it changes. Terminal: pick a
  key next to Ctrl+B (e.g. Ctrl+L) and report it.
- Settings → Your data: an **Undo…** item listing recent changes (label, time, "N changes since"),
  newest first, each with Undo; choosing one shows `confirm_undo` and Undo / Cancel; success reloads
  the snapshot and shows `undone`. Empty list says `no_undo`. Terminal: a key on Settings (report
  it), ↑↓ to choose, Enter to undo (y/N), Esc closes.
- Status after each undoable bulk change shows the undo hint.
- Tests first for state/flow logic; update each crate's CLAUDE.md.

## README

Behaviour notes: an Undo bullet (what's undoable, restore-point semantics, "changes since", kept
10, cleared by Restore/Delete all data, keys); update the bulk edit bullet for "Only this and later
ones" and the amount rule. Roadmap: tick 7 and 9.

## Done when

`cargo fmt --all -- --check`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, core wasm
clippy, `cargo test -p txn-desktop`, desktop clippy, `cargo test -p txn-web`, web wasm clippy pass.
