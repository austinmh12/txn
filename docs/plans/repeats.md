# Plan: repeating entries that keep going (roadmap item 2)

## Problem

Entry → Repeat saves every occurrence as its own transaction (at most 1,000), and a blank
Until stops on December 31 of the entry's year. Nothing remembers the series, so it can't be
edited or ended as a whole, and a repeat entered late in the year disappears from Lookahead
and from future Summary months in January.

## Decisions (agreed with the user)

- **Rolling horizon.** The rule is stored as a *repeat*, and real transaction rows are
  generated from it up to **12 months after today** (`HORIZON_MONTHS = 12`). They are topped up
  whenever a snapshot loads. Balances, Lookahead, Summary and the Transactions table don't
  change: occurrences are ordinary transactions.
- **Managed on the Bills page,** in a "Repeats" table beside or below the bills. No new tab,
  and the terminal F-keys stay the same.
- A blank Until now means **no end**. A typed Until is the last day an occurrence may fall on.

## Data model

New migration `crates/txn-core/migrations/<timestamp>_repeats.sql` (never edit the baseline):

```sql
CREATE TABLE repeats (
    id                BIGSERIAL PRIMARY KEY,
    user_id           BIGINT  NOT NULL REFERENCES users ON DELETE CASCADE,
    memo              TEXT    NOT NULL DEFAULT '',
    amount_cents      BIGINT  NOT NULL CHECK (amount_cents > 0),
    category_id       BIGINT  NOT NULL,
    from_account_id   BIGINT  NOT NULL,
    to_account_id     BIGINT  NOT NULL,
    start_date        DATE    NOT NULL,           -- anchor: first occurrence
    every             INTEGER NOT NULL CHECK (every > 0),
    unit              TEXT    NOT NULL CHECK (unit IN ('day','week','month','year')),
    until             DATE,                       -- NULL = no end
    generated_through DATE    NOT NULL,           -- occurrences up to here already exist(ed)
    FOREIGN KEY (user_id, category_id)     REFERENCES categories (user_id, id),
    FOREIGN KEY (user_id, from_account_id) REFERENCES accounts (user_id, id),
    FOREIGN KEY (user_id, to_account_id)   REFERENCES accounts (user_id, id),
    CHECK (from_account_id <> to_account_id),
    CHECK (until IS NULL OR until >= start_date),
    UNIQUE (user_id, id)
);
ALTER TABLE transactions
    ADD COLUMN repeat_id     BIGINT,
    ADD COLUMN repeat_edited BOOLEAN NOT NULL DEFAULT FALSE,
    ADD FOREIGN KEY (user_id, repeat_id) REFERENCES repeats (user_id, id)
        ON DELETE SET NULL (repeat_id);
CREATE INDEX transactions_repeat_idx ON transactions (repeat_id);
```

No grants. `txn_app` gets access through default privileges (check that
`docker/postgres/app-role.sql` covers new tables and sequences). Existing repeated
transactions stay unlinked.

## Core (`txn-core`)

- `schedule.rs`: `Schedule.until: None` now means **no end**. Replace "end of year" with:
  - `Schedule::dates_in(start, after: Option<NaiveDate>, through: NaiveDate)`: occurrences
    anchored at `start`, strictly after `after` (when given) and on or before
    `min(until, through)`, still capped by `MAX_OCCURRENCES`. Monthly keeps day-of-month
    behaviour, counting from the anchor.
  - `horizon(today)` = today + 12 months (`HORIZON_MONTHS`).
  - Remove `end_of_year` if nothing else uses it.
- `model.rs`: `RepeatId`, `Repeat { id, memo, amount, category, from, to, start, rule: Schedule,
  generated_through }` with a `next_date(today)` helper, and `RepeatDraft { transaction:
  TransactionDraft (date = start), rule: Schedule }` with `validate`. `Transaction` gains
  `repeat: Option<RepeatId>` (`#[serde(default)]`). Update the test helpers in `model.rs`.
- `snapshot.rs`: `Snapshot.repeats: Vec<Repeat>` (alphabetical by memo, `#[serde(default)]`).
  `CategoryUsage` also counts repeats (delete-category confirmation text).
- `forms.rs`: `EntrySave::Repeating(Vec<TransactionDraft>)` becomes
  `EntrySave::Repeat(RepeatDraft)`. `repeat_note(today)` gives the new wording from `messages`,
  e.g. `Repeats every month from 12/10/2026, no end: saves 13 transactions through 12/10/2027
  now and adds more as time passes` / `… until 3/10/2027: saves 4 transactions`. A
  `RepeatForm` (memo, amount, category, from, to, every, unit, until) for editing a series,
  built from a `Repeat`, with `to_draft()`. Unit labels from `Interval::label`.
- `table.rs` (or a new `repeats.rs`): a sortable `RepeatView` for the Repeats table, columns
  Memo, Amount, Category, From, To, Every (`every month`, `every 2 weeks`), Next, Until
  (`No end`). Default sort: memo A–Z, like bills.
- `messages.rs`: every new string (note, saved/updated/deleted statuses, delete confirmation
  with counts, edit-dialog note "Part of the repeat "Rent"; saving changes only this one").
- `accounts.rs` merge/rename previews: count repeats that move too.
- `api`: types `RepeatDraft` request body, `RepeatDeleted { removed: usize }`; builders
  `ApiRequest::create_repeat(&RepeatDraft)`, `update_repeat(id, &RepeatDraft)`,
  `delete_repeat(id)`. Document the routes in the `api` module docs.

## Store (`UserStore`, `store/data.rs`)

All run in one DB transaction and take `today: NaiveDate` as a parameter, so tests are fixed in
time:

- `create_repeat(draft, today) -> (Repeat, usize)`: insert the repeat and its occurrences from
  `start` through `min(until, horizon(today))`, linked by `repeat_id`; set `generated_through`
  to that horizon. Names resolve or are created as for transactions.
- `extend_repeats(today) -> usize`: for every repeat whose `generated_through < min(until,
  horizon(today))`, insert the occurrences strictly after `generated_through`, then advance
  it. Idempotent.
- `update_repeat(id, draft, today) -> usize`: update the rule (`start` may change too), delete
  the series' rows with `date > today AND NOT repeat_edited`, regenerate occurrences in
  `(today, horizon]`, skipping dates where an edited occurrence of this series exists, and reset
  `generated_through`. Past rows stay as they are.
- `delete_repeat(id, today) -> usize`: delete the series' rows with `date > today AND NOT
  repeat_edited`, then the repeat (past and edited rows keep their data; `repeat_id` goes
  NULL). Return how many were removed.
- `update_transaction` on a row with a `repeat_id` sets `repeat_edited = TRUE`. A single delete
  just deletes it: `generated_through` stops it coming back. Bulk edit, description renames and
  the import don't mark rows as edited (documented).
- Merging accounts, rename by pattern, deleting a category (repeats move to "Other") and
  `reset_all` must also handle `repeats`, or the foreign keys block them.
- `snapshot()` loads `repeats` and each transaction's `repeat_id`.

## Server and client

- `snapshot` route: call `extend_repeats(today)` before loading (server local date,
  `chrono::Local::now().date_naive()`). A failure there is logged and the snapshot still
  loads.
- Routes: `POST /api/repeats`, `PUT /api/repeats/{id}`, `DELETE /api/repeats/{id}`; another
  user's id is `404`. Tests in `txn-server` like the existing route tests.
- `POST /transactions/batch` exists only for repeats today (Entry page in all three UIs).
  Remove the route, builder, client method and store method once nothing uses them.
- `txn-client`: `create_repeat`, `update_repeat`, `delete_repeat`.

## UIs (tui, desktop, web): each its own agent after the backend lands

- Entry page: the Repeat options stay as they are; Save calls `create_repeat`; the note shows
  the new wording; the Until hint says blank = no end.
- Bills page: a Repeats table (sortable like Bills) with Edit (dialog/editor from
  `RepeatForm`) and Delete (confirmation from `messages`, giving how many future transactions
  go). The terminal needs a way to move focus between the Bills and Repeats tables. Pick what
  fits that crate's conventions and document the keys.
- Transaction edit dialog: show the "Part of the repeat …" note when `repeat` is set.

## README

Rewrite the repeat bullet in "Behaviour notes" (no end by default, 12 months generated ahead,
topped up on load, editing or deleting a series, edited occurrences kept), and mention the
Repeats table on the Bills page and its terminal keys. The main agent does this.

## Tests first

- `schedule`: `dates_in` boundaries (after/through/until, month-end anchor, cap).
- `forms`: `to_save` gives `EntrySave::Repeat`; note wording.
- Store (`tests/store.rs` and `tests/isolation.rs`): create, extend (idempotent, moves with
  `today`), update keeps past and edited rows and skips their dates, delete, editing an
  occurrence marks it, merge/rename/delete-category/reset with repeats, and another user's
  repeat is `NotFound`.
- Server route tests; `api/request/tests.rs` builders.
