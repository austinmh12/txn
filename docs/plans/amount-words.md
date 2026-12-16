# Plan: per-user "match the amount too" words (roadmap "Improve → PayPal rule")

Today `txn_core::bulk::MATCH_AMOUNT_TOO = ["paypal"]` is hard-coded: a description containing
one of these words (ignoring case) only matches another with the same amount. It is used by the
edit dialog's "Also apply to N other transactions" (`bulk::matching`, `matching_in`,
`apply_label`, `apply_label_for`, `BulkEdit::plan`/`plan_in`) and by the import
(`ImportSession` history fill and "an answer fills every row with the same description").

Decisions (2026-12-16; defaults chosen by Claude, the user asked to do the item):

- The list becomes a per-user setting, `UserSettings::amount_words: Vec<String>`, shared by every
  app like the other settings. **Default `["PayPal"]`**, so behaviour doesn't change until the user
  edits it. A stored settings JSON without the key gets the default (lenient serde, as the other
  fields); an explicitly empty list is allowed (no description needs the amount).
- Matching stays "the description contains the word, ignoring case"; words are trimmed, blank
  ones dropped, duplicates (ignoring case) dropped, at most 20 words of at most 40 characters each
  (`clamped()` enforces it on load).
- Settings page: **"Match the amount too for descriptions containing"** with a text box showing the
  words comma-separated (`PayPal, Venmo, Square`). Applied like the pie count: desktop/terminal on
  Enter (desktop also on leaving the box), web when the box changes/blurs; saved to the account;
  status message from core (e.g. `Descriptions containing PayPal, Venmo or Square match only the
  same amount`, and `No descriptions need the same amount` for an empty list). Parsing
  (`parse_amount_words(text) -> Result<Vec<String>, AmountWordsError>`) and formatting
  (`format_amount_words(&[String]) -> String`) live in core. The sync rule from the last change
  applies: a change from another device doesn't overwrite the box while it is being edited.

## Core

- Replace the const with an `AmountRule` (or similar) built from the words:
  `AmountRule::new(&[String])`, `needs_same_amount(&self, memo)`, `same_description(&self, …)`;
  keep `AmountRule::default()` = PayPal for tests and callers that have no settings.
- Thread it through every matching function (`matching`, `matching_in`, `apply_label`,
  `apply_label_for`, `BulkEdit::plan`, `plan_in`, and whatever else uses `same_description`), and
  into `ImportSession`: like `set_history`, a `set_amount_rule(rule)` that is `#[serde(skip)]` and
  defaults to PayPal; recompute what depends on it when it changes. Tests first: a user word
  (e.g. "Venmo") makes two Venmo rows with different amounts not match, and removing "PayPal" lets
  PayPal rows with different amounts match.
- The server doesn't match descriptions itself (clients send ids); confirm, and if any server or
  store path uses `same_description`, give it the user's settings.
- Messages and the settings label in `messages`. Update docs (`bulk.rs` module docs, README text,
  CLAUDE.md) that mention "PayPal" as a fixed rule.

## UIs (tui, desktop, web — parity)

- Build the `AmountRule` from the current settings and pass it to every matching call (edit dialog
  label and plan, import session via `set_amount_rule` after creating/restoring a session and
  whenever settings change).
- Settings page field as above; terminal: a new item in the list (keep existing letter keys).
- Tests first; update each crate's CLAUDE.md.

## README

Replace the fixed "PayPal" wording in the bulk edit and import bullets with the setting, and add it
to the settings bullet. Roadmap: tick the item.

## Done when

`cargo fmt --all -- --check`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, core wasm
clippy, `cargo test -p txn-desktop`, desktop clippy, `cargo test -p txn-web`, web wasm clippy pass.
