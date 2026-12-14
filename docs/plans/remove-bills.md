# Plan: remove bills as a separate concept

Roadmap "Remove or clean up" → Bills. Decisions (from the user, 2026-12-14):

- **No memo auto-fill.** Typing a memo on Entry no longer fills anything. Nothing replaces
  the bill lookup.
- **The Bills page becomes the Repeats page**, in the same tab position, holding only the
  repeats table (and its editor). A start page stored as `"bills"` opens Repeats.
- **Existing bills are dropped** by a new migration. No export.

## Core (`txn-core`)

- New migration `crates/txn-core/migrations/20261216000000_remove_bills.sql`:
  `DROP TABLE bills;` (the index goes with it). Do not edit the baseline. LF line endings.
- Remove `Bill`, `BillId`, `BillDraft` (+ validation and tests) from `model.rs`; `Named for Bill`
  from `matching.rs`; `BillForm`, `Field::BillMemo` (or whatever the bill-only fields are),
  `EntryForm::set_memo`'s bill argument and `applied_bill`, and `apply_bill` from `forms.rs`.
  `set_memo` becomes a plain setter (or the field is set directly); keep the name if that keeps
  callers simple.
- `table.rs`: remove the bill view/columns/sorting. Keep the repeat ones.
- `snapshot.rs`: remove `Snapshot::bills` and `CategoryUsage::bills`. Snapshot JSON must still
  deserialize if a `bills` key is present (serde ignores unknown keys unless
  `deny_unknown_fields`; check).
- `accounts.rs`: remove `bills` from the merge preview and rename preview, and from their
  messages ("3 transactions and 1 repeat will move…").
- `messages.rs`: remove `bill_created/updated/deleted`, `confirm_delete_bill`, bills from category
  usage and from the Delete all data summary. Adjust tests.
- `api`: remove the `/bills` routes from the module-doc route table, `ResetSummary::bills` (or
  whatever the reset result's `bills` field is in `api/mod.rs`), and the bill builders in
  `api/request.rs` + tests.
- `settings.rs`: rename `StartPage::Bills` to `StartPage::Repeats` (key `"repeats"`, label
  `"Repeats"`, same position in `ALL`). `from_key("bills")` also returns `Repeats` so a stored
  setting keeps working; test it.
- `store/data.rs`, `store/rows.rs`: remove bill CRUD, bill handling in account merge, category
  delete, delete-all-data and snapshot loading. `tests/store.rs`, `tests/isolation.rs`,
  `tests/users.rs`: remove or adapt bill tests.
- Update doc comments that mention bills (`model.rs` "Transactions and bills whose category…",
  `forms.rs` module doc, `matching.rs` module doc, `lib.rs`), and `crates/txn-core/CLAUDE.md`.

## Server, client, admin

- `txn-server`: remove the bill handlers and routes; update `tests/api.rs` and
  `crates/txn-server/CLAUDE.md`.
- `txn-client`: remove the bill methods and their tests; update its CLAUDE.md.
- `txn-admin`: anything that mentions bills (e.g. remove-user output); check its tests.

## UIs (each in its own crate; parity)

For tui, desktop and web:

- Remove the bills table, the New/Edit Bill form and dialog, bill delete confirmation, and the
  bill auto-fill call on the Entry memo field.
- Rename the Bills page/tab to **Repeats**; it shows only the repeats table, sorting and the
  repeat editor exactly as today. Terminal: the Tab/Shift+Tab switch between the two tables goes
  away; `e`/Enter edits, `d`/Delete deletes. Key bindings for page navigation stay in the same
  positions (F5 / Alt+5 is Repeats).
- The Settings start-page choice shows "Repeats".
- Remove bills from fixtures, test support and tests; keep or adapt the repeats tests.
- Update the crate's CLAUDE.md.

## README

"Behaviour notes": remove the bill auto-fill bullet and the Bills table sort bullet; the
Repeats bullet describes the Repeats page; drop "bills" from data lists (own data, merge,
category delete, Delete all data, web edit dialogs); tab order lists Repeats.

## Done when

`cargo fmt --all -- --check`, `cargo test`, `cargo clippy --all-targets -- -D warnings`,
`cargo clippy -p txn-core --no-default-features --target wasm32-unknown-unknown -- -D warnings`,
`cargo test -p txn-desktop`, `cargo clippy -p txn-desktop --all-targets -- -D warnings`,
`cargo test -p txn-web`, `cargo clippy -p txn-web --target wasm32-unknown-unknown -- -D warnings`
all pass, and `grep -ri bill crates --include=*.rs` finds only unrelated text (e.g. "NGRID36 BILL
PAYMENT" test descriptions).
