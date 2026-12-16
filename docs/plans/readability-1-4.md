# Plan: Summary tables easier to read (roadmap "Readability" items 1–4)

Decisions (2026-12-16, by the user; details filled in by Claude):

- **Item 1 — red means bad only.** The Jan–Dec grid shades bigger months in the **section's own
  colour**, never red: Income teal, Debit a muted blue-grey, Transfers blue. These shade colours are
  core constants (light and dark variants if needed), separate from `Flow::color` (pie colours stay).
- **Item 2 — calmer comparisons.** Change cells are coloured as **text**, not a filled cell, and only
  when the change is significant: **|change| ≥ $25 and (|change| ≥ 10% of the compared month, or the
  compared month was 0)**. Otherwise plain (neutral) text. Thresholds are core constants.
- **Budgets** (Left, YTD Left, budgeted months in the grid) also use **coloured text, no fill**.
  Budgeted grid months drop the size shading (as today) and show green/red text.
- **Item 3 — arrows as well as colour.**
  - Change cells: `▲ $120.00` (up) / `▼ $45.00` (down); `$0.00` when equal and non-zero; `—` when
    both months are 0. (Replaces `+$120.00` / `-$45.00`.) The arrow shows on every change, coloured
    or not.
  - Left and YTD Left cells: `✓ $304.83` within budget (including exactly 0 left), `✗ -$45.00` over.
- **Item 4 — explanations.** Web and desktop: a tooltip on hover (web: `title` is not enough on
  phones; tap shows it, like the pie tooltip). Terminal: ↑↓ in the Month table part **selects a row**
  (highlighted; the table scrolls to keep it in view) and a line under the table explains the
  selected row's figures; the Total row can be selected too.

## Core

- `details`:
  - `Compare::significant(&Totals) -> bool` with `MIN_CHANGE` (Money, $25) and `MIN_CHANGE_SHARE`
    (10%). `Compare::role` returns `Neutral` when not significant (so every UI just follows `role`).
  - `Compare::text` gives the arrow form above.
  - `Compare::explain(month, &Totals) -> String`: `"Nov 2026 $2,526.99 → Dec 2026 $26.99 (−99%)"`;
    when the compared month is 0: `"Nov 2026 nothing → Dec 2026 $26.99"`; both 0:
    `"Nothing in Nov 2026 or Dec 2026"`. Percent rounded to a whole number (`−99%`, `+12%`), via a
    helper in `messages`.
  - Shade colours: `Flow::shade_color()` (and dark variant), used by every UI for the grid.
- `budgets`:
  - `BudgetProgress::left_text()` → `"✓ $304.83"` / `"✗ -$45.00"`.
  - Explanations in `messages`: month: `"Budget $331.82 for Dec 2026 · spent $26.99 · $304.83 left"`
    (or `"… · $45.00 over"`); year to date: `"Budgets of Jan and Mar–Dec 2026 (the months with one):
    $3,521.82 · spent in those months $27.00 · $3,494.83 left"`. The months list collapses runs
    (`Jan–Mar`, `May`, `Jul–Dec`) and comes from `LineBudget::by_month` up to the selected month.
    `LineBudget::explain_month(month)`, `explain_year_to_date(month)` (or free functions; agent's
    choice), also for the Total row (`total_budget`).
- All texts in `messages` (or produced by core functions that use `messages`). Tests first,
  including January, months without budgets, 0 budgets, the threshold edges ($24.99, 9.9%), and a
  compared month of 0.

## UIs (each)

- Grid: shade with `Flow::shade_color()`; budgeted months: coloured text, no fill.
- Month table: change cells and Left/YTD Left cells as coloured **text** from `role` (neutral =
  normal text colour), with core's texts (arrows, ✓/✗). No cell fills left for these.
- Tooltips (web, desktop) on the change cells, Budget/Left/YTD Budget/YTD Left cells, from core's
  explain texts. Web: hover and tap, like the pie tooltip. Terminal: row selection + explanation
  line (comparisons and, in a budgeted Debit row, the budget lines).
- Keep phone widths working (web), and terminal width thresholds updated if the texts grow (the
  arrow adds 2 characters).

## Docs

README Behaviour notes (comparison and budget bullets, grid shading, terminal keys), each crate's
CLAUDE.md, tick roadmap items 1–4.
