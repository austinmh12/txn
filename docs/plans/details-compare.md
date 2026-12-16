# Plan: Details comparisons, and one Summary page (roadmap "Improve → Details")

Decisions (2026-12-16, by the user):

- **Summary and Details become one page, still called Summary.** One month picker at the top,
  then what Summary shows today (balances table, chart, Budgets panel), then what Details shows
  today (Category | Account toggle, Show all, the month table with pies, the Jan–Dec grid). The
  Details tab goes away in every app.
- **Comparisons are two change columns** in the month table, right after Month: the change
  against the previous month and against the same month last year, e.g. `+$120.00` / `-$45.00`.
  Coloured: more spending is bad (red), less spending good (green); more income good, less income
  bad; Transfers neutral.
- **Terminal: one page, Tab between parts**: Balances → Month table → Year table (Shift+Tab back).
  Small terminals show only the focused part; large ones show more at once (balances above the
  focused table, or side by side).

## Core

### Comparisons (`details.rs`)

- `Totals` gains `previous_month: Money` (every transaction in the month before the selected one,
  including future-dated ones, like `month`) and `same_month_last_year: Money` (the selected month
  one year earlier, same rule). Careful: `Totals::add` returns early for other years today; the
  previous month of January and last year's month are in the previous year.
- `Compare::{PreviousMonth, LastYear}` (`ALL`):
  - `heading(month) -> String`: `"vs Nov"` for the previous month (`"vs Dec 2025"` when the
    selected month is January), `"vs Dec 2025"` for last year (always with the year).
  - `change(&Totals) -> Money`: `month - previous` (signed).
  - `text(&Totals) -> String`: `"+$120.00"`, `"-$45.00"` (Money's own minus), `"$0.00"` when equal
    and non-zero, `"—"` when both months are 0 (matches the Show all dashes).
  - `role(flow, &Totals) -> ColorRole`: Debit: up `Bad`, down `Good`; Income: up `Good`, down
    `Bad`; Transfers and no change: `Neutral`.
- Rows listed stay as today (`Details::rows` / `RowScope`): Active lists rows with money in the
  chosen month. Section totals' change columns count everything.
- The year (Jan–Dec) table and the pies don't change.
- Column order of the month table (changed after the user's review): Name · Month · vs prev ·
  vs last year · YTD · All Time · [Budget · Left · YTD Budget · YTD Left].

### One page (`settings.rs`)

- `StartPage::Details` is removed; `StartPage::ALL` has 9 pages. `from_key("details")` reads as
  `Summary` (like `"bills"` → `Repeats`), so stored settings with the Details start page still load.
  Saving writes `"summary"`.
- Module docs, `details`/`summary` docs mention the combined page.

No server, client or migration changes.

## UIs (each)

- Remove the Details tab/page from navigation, start-page lists and page cycling; the Summary page
  renders both parts with **one** month (the Summary month and the Details month become one). The
  Details controls (Category | Account, Show all) sit above the Details tables. Keep the existing
  state that survives syncs (toggle, scope, chart selection).
- Month table: two new columns with headings from `Compare::heading`, cells from `Compare::text`,
  coloured from `Compare::role` (same colour mapping as budget Left cells). Total row too.
- Terminal: Tab / Shift+Tab cycle the parts; month keys (←→ `[` `]` `t` `g`) work in every part.
  Balances part: ↑↓ pick, Space toggle, `a` back to the largest (as today). Table parts: ↑↓ scroll,
  `a` Category/Account, `s` Show all (as on Details today). The focused part has a highlighted
  border and the footer lists the focused part's keys. Narrow terminals drop the comparison
  columns before the Budget/Left columns.
- Web: one scrolling page; the sticky tab bar stays.

## Docs

README "Behaviour notes": the Summary bullet absorbs Details; the comparison columns; the start
page list; terminal keys. Each crate's CLAUDE.md. Tick the roadmap item.
