# Plan: monthly budgets per category (roadmap item 1)

Decisions (from the user, 2026-12-16):

- **A budget is an amount from a month on.** Each category can have a monthly amount starting in a
  given month; setting a new amount from a later month keeps earlier months at the old amount.
- **Spending only.** A budget is a spending limit compared with the category's **Debit** total for a
  month (the Details page's Debit section: not Income, not Transfers). Start can't have a budget.
- **Shown on:** the Details tables (Budget and Left columns), the Details Jan–Dec grid (cells
  coloured over/under), and a new Budgets panel on Summary (bars for the chosen month).
- **No rollover.** Each month starts fresh.

## Model and schema (txn-core)

Migration `crates/txn-core/migrations/20261218000000_budgets.sql` (LF):

```sql
CREATE TABLE budgets (
    id           BIGSERIAL PRIMARY KEY,
    user_id      BIGINT NOT NULL REFERENCES users ON DELETE CASCADE,
    category_id  BIGINT NOT NULL,
    start_month  DATE   NOT NULL CHECK (EXTRACT(DAY FROM start_month) = 1),
    amount_cents BIGINT NOT NULL CHECK (amount_cents >= 0),   -- 0 = no budget from this month on
    FOREIGN KEY (user_id, category_id) REFERENCES categories (user_id, id) ON DELETE CASCADE,
    UNIQUE (user_id, category_id, start_month)
);
```

- `Budget { id, category: Category (or CategoryId, match how Repeat refers to categories), start_month: NaiveDate (1st), amount: Money }` in `model`.
- Pure logic in a new `txn_core::budgets` module (wasm-safe):
  - `budget_for(budgets, category, month) -> Option<Money>`: the entry with the latest
    `start_month <= month`; `None` when there is none or its amount is 0.
  - `budget_ytd(budgets, category, month)`: sum of `budget_for` over Jan..=month of that year.
  - Per-month progress for a category: `BudgetProgress { budget, spent, left (budget − spent, negative when over), over: bool, fraction }`.
  - "Spent" is the category's Debit total for the month exactly as Details computes it (same
    classification, same "up to today, leaving out future-dated transactions" rule). Reuse
    `details.rs` rather than recomputing.
  - The category's history for the dialog: its entries sorted by month.
- `Snapshot.budgets: Vec<Budget>` (serde default, so older JSON reads).
- Store: `UserStore::set_budget(category_id, from_month, amount: Option<Money>)`:
  `Some(a)` upserts the entry for `from_month` (a = 0 allowed, meaning "stop budgeting from
  here"); `None` deletes the entry for exactly `from_month` (NotFound if none). Start → Validation
  error with a message. Another user's category → NotFound. Bumps the data version (see the
  undo work: every user write does). Not an undoable bulk change.
- Deleting a category deletes its budgets (cascade); account merges don't touch budgets. Delete all
  data deletes budgets.
- **Backup:** add `budgets: [{ "category": "Groceries", "start_month": "2026-06-01", "amount": 60000 }]`
  to `Backup` (serde default empty; keep `version` 1 — older files simply have none). Validate:
  category resolves, not Start, start_month is a 1st, amount ≥ 0, no duplicate (category, month).
  `read_backup`/`restore_data` include it, so Restore and Undo bring budgets back. Counts may list
  budgets ("… and 6 budgets") — follow existing count wording.
- Messages (`txn_core::messages`): column headers ("Budget", "Left"), status after saving
  (`Budget for "Groceries" set to $600.00 from June 2026`, `… removed from June 2026`), the dialog
  texts, the Summary panel title ("Budgets") and its total line
  (`Spent $1,234.56 of $2,000.00 · $765.44 left` / `… · $120.00 over`), validation errors.

## API, server, client

- `PUT /api/categories/{id}/budget` body `BudgetChange { from_month: NaiveDate, amount: Option<Money> }`
  → `Budget` or 204 on removal (pick one shape and document it). Builder, handler, client method,
  tests, route table, CLAUDE.md.

## UIs (tui, desktop, web — parity)

- **Categories page:** a **Budget** column showing this month's budget (blank when none). A
  **Budget…** action on the selected category opens a dialog: Amount, From month (defaults to this
  month; month/year picker as elsewhere), Save; below it the category's budget history ("$500.00 from
  Jan 2026", "$600.00 from Jun 2026") with Remove per entry. Blank amount + Save = 0 from that month
  ("no budget from June 2026"). Start has no Budget action. Terminal: a key (report it).
- **Details, Debit section, month table:** Budget and Left columns for budgeted categories (Left
  red when negative/over); the year-to-date table compares with `budget_ytd`; the all-time column
  has no budget. Unbudgeted categories show blanks. Section total row sums budgets of budgeted
  categories only.
- **Details Jan–Dec grid (Debit):** for a budgeted category, a month cell is coloured
  green-ish when within that month's budget and red-ish when over, instead of the shading; months
  without a budget keep today's shading. Terminal: colour the cell text.
- **Summary:** a **Budgets** panel for the chosen month: one bar per budgeted category (name,
  spent / budget, bar filled by the fraction, red past 100%), sorted by name, plus the total line.
  Hidden when no category has a budget that month. Terminal: block-character bars.
- Tests first for state/flow logic; update each crate's CLAUDE.md.

## README

Behaviour notes: a Budgets bullet (setting from a month on, spending only, no rollover, where it
shows), and short additions to the Categories, Details and Summary bullets. Backup bullet: budgets
are included. Roadmap: tick item 1.

## Done when

`cargo fmt --all -- --check`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, core wasm
clippy, `cargo test -p txn-desktop`, desktop clippy, `cargo test -p txn-web`, web wasm clippy pass.
