# Plan: empty states, terminal help, phone cards (roadmap "Readability" items 8–10)

Decisions (2026-12-16, by the user; details filled in by Claude):

## Item 8 — empty states that say what to do next

Today each UI writes its own empty-table text ("No transactions yet", "No tracked accounts",
"No matching categories", …), and they differ between apps. Move them all to core with a next step.

- Core: `empty` module (pure, wasm-safe): `EmptyState { text: &'static str or String, pages:
  &'static [StartPage] }` per place, e.g. `empty::transactions(&Snapshot, filtered: bool)`. Two
  kinds everywhere:
  - **Nothing at all** → what to do and where: e.g. Transactions "No transactions yet. Type them on
    the Entry page or import a CSV file." → [Entry, Import]; Accounts "No accounts yet. An account is
    made the first time a transaction names it." → [Entry]; Repeats "No repeats yet. On the Entry
    page, set Repeat when saving a transaction." → [Entry]; Lookahead/Entry balances "No tracked
    accounts…" → [Accounts]; Summary balances/Details with no transactions → [Entry, Import];
    Categories with only the built-ins.
  - **A filter hides everything** → "No transactions match the filter" (+ the UI's clear-filter key
    or button), no page link.
  - The agent inventories every empty table/list in the three UIs (grep each UI for hard-coded
    "No …" texts and empty checks) and gives each a core function or constant; the UIs replace
    their literals.
- **Budgets panel:** if the user has **no budgets at all**, the Summary Budgets panel shows
  `"No budgets yet. Set a monthly limit on the Categories page with Budget…"` → [Categories]
  (foldable like the rest). If budgets exist but none applies to the month, it stays hidden as today.
  Core: `BudgetsPanel` / `Snapshot::budgets_panel` gains this state (e.g. an enum `Panel |
  NoBudgetsYet | Hidden`), or a separate `empty::budgets(&Snapshot)`.
- UIs: desktop and web show a button per page ("Go to Entry", reusing `messages::checklist_go`
  or a renamed general `go_to_page`); the terminal shows the page keys (`checklist_go_key`).

## Item 9 — terminal `?` help

- `?` opens an overlay listing every key of the current page (and, on Summary, of the focused
  part), plus the global keys (F1–F9/Alt+1–9 pages, F12 sync, Ctrl+C/q quit…). Esc or `?` closes it;
  it scrolls (↑↓/PgUp/PgDn) when taller than the terminal. `?` must not fire while a text field is
  being typed into (the existing `text::is_plain` rule) or a dialog is open (dialogs can list their
  own keys later; at least don't break them).
- The footer then shows the few most useful keys plus `? help`; this fixes the Summary footer being
  cut off.
- The key lists live in txn-tui (they describe terminal keys), one table per page, tested so each
  listed key exists (best effort: at least that every page has a list and the footer mentions `?`).

## Item 10 — Transactions as cards on phones (web only)

- At the phone width (`max-width: 700px`), the Transactions page shows one card per transaction
  instead of the table: date and amount (coloured like the table) on the first line, description,
  `From → To` (with the ✓ cleared marks from `account_cell`), category. Tap a card to open the same
  Edit dialog as the table's Edit. Today's card is scrolled to at launch like the row today.
- A "Sort by" select (the table's columns, `TransactionView` sort, and a direction toggle) replaces
  the clickable headers on phones; the filter box stays.
- Both layouts are rendered from the same state; CSS media queries pick one (or the component
  checks the width; agent's choice, but no duplicate state).

## Docs

README Behaviour notes (empty states, terminal `?`, phone cards), each crate's CLAUDE.md, tick
roadmap items 8–10.
