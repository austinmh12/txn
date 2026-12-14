# Plan: remember import answers from history (roadmap item 3)

## Problem

During an import, an account typed for a description fills only the other rows of the same
file. Next month the same payees ("NETFLIX.COM", "SHELL OIL 1234") are asked about again.

## Decision (agreed with the user)

**Learn from history.** There is no new table and no management page. A side the file and the
default account leave blank is filled from the user's existing transactions: the newest one
with the same description. A blank category is filled the same way. Because history includes
everything saved, it also learns from manual entries, earlier imports and later edits. Filled
values are marked as coming from history and can still be edited or answered over.

## Core only (`txn-core/src/import.rs`, `bulk.rs`)

- `bulk.rs`: expose the normalisation that `same_description` uses (lowercase, spaces removed)
  as a `description_key(memo) -> String`, so history can be indexed instead of scanned. Rows
  with a blank description never match. "PayPal"-style descriptions (`MATCH_AMOUNT_TOO`) only
  match a transaction with the same amount (compare the absolute value: import amounts are
  signed, transaction amounts positive).
- `ImportSession` gains a `history` index, **not serialised** (`#[serde(skip)]`, and not in
  `SessionData`): `description_key → Vec<(date, id, amount, category, from, to)>`, newest
  first. `ImportSession::set_history(&[Transaction])` rebuilds it. UIs call it after creating
  or restoring a session and after every sync or reload, so it always reflects the current
  snapshot.
- New `Filled::History(String)` variant. Resolve order for each side:
  1. named in the file,
  2. the user's answer,
  3. the default account (its side),
  4. **history**: the newest matching transaction whose account on that side doesn't clash
     with the row's other side (try older matches before giving up),
  5. Skip all → the description.

  Strength for clashes: File 5 > Typed 4 > Default 3 > History 2 > Memo 1. History-filled sides
  aren't missing, so they're never asked about; `missing_count` drops.
- Category: when the file gives no category, use the category of the newest matching
  transaction (Start never counts; Other is no different from blank). Expose it so the preview
  can show that it came from history (e.g. `ImportSession::category(index) -> FilledCategory`
  or a `from_history` flag; choose the simplest that the three UIs can show). `plan()` and
  `to_csv()` use the filled category, and `row_form()` shows it.
- `plan()`: a history-filled account is used like any other. Accounts that come from history
  already exist, so they never go into `untracked_accounts`.
- `edit_row`: clearing a side brings history back as the fill; it is not asked about unless
  history has nothing.
- `messages`: a short label for the preview, e.g. `from history`, plus any status (e.g.
  "Filled 12 accounts from earlier transactions" after loading, via a count helper on the
  session).
- Update the module docs (step 4 of the pipeline) and `crates/txn-core/CLAUDE.md`.

## UIs

Each UI already shows where an account came from (file, default, typed, description). Add the
History case with the same look as "default" plus the `from history` label, and call
`set_history` at the points listed above. No new keys or controls.

## README

Update the Import bullet: blank accounts and categories are filled from your newest
transaction with the same description (same matching as the bulk edit, PayPal needing the same
amount), shown as "from history", and can be edited. The main agent does this.

## Tests first (unit tests in `import.rs`)

- Fills the missing side from the newest matching transaction; older ones are ignored.
- Ignores case and spaces; blank descriptions never match; PayPal needs the same amount.
- File and typed answers and the default account beat history; history beats Skip all.
- Skips a history account that would clash with the other side, using an older match.
- Category from history when the file has none; the file's category wins; Start is ignored.
- `missing_count` and `next_question` skip history-filled sides; `plan()` output.
- History isn't serialised, so a draft round-trip needs `set_history` again.
- `edit_row` clearing a side falls back to history.
