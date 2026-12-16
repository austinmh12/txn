# Plan: Summary sections, section lines, first-run checklist (roadmap "Readability" items 5–7)

Decisions (2026-12-16, by the user; details filled in by Claude):

- **Item 5 — collapsible Summary sections**, remembered **per user in the settings** (shared by all
  apps, like the theme). Sections: Balances, Chart, Budgets, Month table, Year grid.
  - Desktop and web: each section has a heading with a ▾/▸ toggle (click the heading); a jump bar
    under the month picker (Balances · Chart · Budgets · Month · Year) scrolls to a section and
    unfolds it if folded. Folding saves the settings at once (status line: nothing, or the usual
    error). A folded section keeps its heading so it can be unfolded.
  - Terminal: the page's parts are Balances (balances table + chart + budgets), Month and Year.
    Folded parts are **left out of the Tab cycle and the tall layout**; `f` folds the focused part;
    `u` unfolds every section. Inside the Balances part, a folded Chart or Budgets is not drawn. If
    every part is folded, the page shows one line saying so and which keys unfold them. Settings has
    an item listing the five sections to fold/unfold (Space toggles).
- **Item 6 — a summary line per section** (Income, Debit, Transfers), above each section's month
  table: total, change vs the previous month, and (Debit with budgets, Category view) the budget:
  `Debit $748.46 · ▼ $5,250.95 vs Nov · $2,324.83 left of $2,351.82` (over: `· $45.00 over
  $2,351.82`). Income/Transfers: `Income $3,100.00 · ▲ $200.00 vs Nov`. Account view uses the
  section headings ("Transfers out"). The change part is coloured like the change cells
  (`Compare::role`), the budget part like Left.
- **Item 7 — first-run checklist** on Summary (above everything), shown **while any step is
  unfinished, until the user hides it** (`Hide this`, saved in settings for good). Steps tick
  themselves from the data:
  1. "Add an account you track" — done when any tracked account exists (→ Accounts page).
  2. "Set its starting balance" — done when any transaction in the Start category exists; text
     explains: from an untracked account such as "Opening Balance" to the account, category Start
     (→ Entry page).
  3. "Enter or import transactions" — done when any non-Start transaction exists (→ Entry, Import).
  Existing users with data have every step done, so they never see it. Each step has a button/link
  to its page (terminal: names the page key).

## Core

- `settings`: `UserSettings::folded: Vec<SummarySection>` (lenient serde, default empty; unknown
  keys dropped; duplicates removed) and `UserSettings::checklist_hidden: bool` (default false);
  helpers `is_folded(section)`, `set_folded(section, bool)`, `unfold_all()`.
  `SummarySection::{Balances, Chart, Budgets, Month, Year}` with `ALL`, `key()` (`"balances"`,
  `"chart"`, `"budgets"`, `"month"`, `"year"`), `from_key`, `label()` ("Balances", "Chart",
  "Budgets", "Month", "Year"). Settings JSON without the new keys loads with the defaults; backups
  carry them (settings are in the backup).
- `details`: `Details::section_line(section, budgets) -> SectionLine` with `text` pieces so UIs can
  colour them: e.g. `SectionLine { total: String, change: Option<(String, ColorRole)>, budget:
  Option<(String, ColorRole)> }` and `full_text()` joined with " · ". Wording in `messages`.
- New module `checklist` (pure, wasm-safe): `Checklist::build(&Snapshot) -> Checklist` with
  `steps() -> [Step; 3]` (`Step { kind, done, title, help }`), `all_done()`, and
  `Checklist::visible(&Snapshot, &UserSettings) -> bool` (not all done and not hidden). Texts in
  `messages` (`CHECKLIST_TITLE` e.g. "Getting started", `HIDE_CHECKLIST` "Hide this", step titles
  and help).
- Messages for the fold UI: `FOLD_HINT`/jump bar labels as needed, terminal "all parts folded" line.
- Tests first: settings round trip and lenient loading (old JSON, unknown section key, duplicates),
  section lines (with/without budgets, over budget, Account view, no change), checklist steps on
  empty/partial/full snapshots and visibility with `checklist_hidden`.

No server, client or migration changes (settings are stored as JSON; `clamped()` should dedupe
`folded`).

## UIs (each)

- Fold toggles, jump bar (desktop, web), terminal `f`/`u` + Settings item; saving through the
  existing settings save path (and the existing "don't overwrite what's being edited" sync rules
  don't apply: toggles save at once).
- Section line above each month table.
- Checklist panel at the top of Summary with links to pages and "Hide this" (saves
  `checklist_hidden = true`).

## Docs

README Behaviour notes, each crate's CLAUDE.md, tick roadmap items 5–7.
