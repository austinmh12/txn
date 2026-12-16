# Plan: change-detecting sync (roadmap "Improve → Sync" and "Remove → Sync every N minutes")

Decisions (from the user, 2026-12-16):

- **Poll a version.** Every 30 seconds each app asks the server for the user's change counters and
  reloads only what changed. No server push.
- **Remove "Sync every N minutes".** The manual Sync (button / F12) stays.
- **Settings changes propagate too**, through their own counter.

## Server side (txn-core, txn-server)

- `users.data_version` already exists (undo work): every user data write bumps it; settings and
  `extend_repeats` don't.
- New migration `crates/txn-core/migrations/20261219000000_settings_version.sql` (LF): add
  `settings_version BIGINT NOT NULL DEFAULT 0` (on `users`, next to `data_version`, unless
  `user_settings` is the better home). `UserStore::save_settings` bumps it in the same statement or
  transaction. Restore replaces settings → bump it too.
- `Versions { data: u64, settings: u64 }` (api type, wasm-safe). `UserStore::versions()` reads both
  in one cheap query.
- `GET /api/version` → `Versions`. Must be cheap: one indexed row read, no snapshot, no
  `extend_repeats`. It uses the normal `Session` extractor (polling keeps an open app's session alive,
  which is intended).
- The snapshot response carries the version it reflects: `Snapshot.data_version: u64` (serde default
  0), read at the **start** of the snapshot load (so a write racing with the load makes the next poll
  reload again, never miss one). The settings response carries `settings_version` the same way (add
  a field to the settings response type, serde default). Keep old clients working.
- Builders, handlers, client method `Client::versions()`, tests (version moves on data writes, on
  settings saves, on restore; not on reads or `extend_repeats`; `/api/version` needs a session and is
  per user), route table, CLAUDE.md.

## Shared client logic (`txn_core::sync`, wasm-safe)

Replace the minutes logic with:

- `POLL_INTERVAL: Duration = 30 s`.
- `SyncTracker` (pure, tested): remembers the data and settings versions the app holds
  (`loaded_snapshot(version)`, `loaded_settings(version)`), and the local date of the last snapshot
  load. `check(&Versions, today) -> SyncNeeds { snapshot: bool, settings: bool }`: snapshot when
  `versions.data` differs from the held one **or** the local date changed since the last load (so
  "today", Lookahead and repeat top-up follow midnight); settings when `versions.settings` differs.
  Unknown held version (0 / before first load) → reload.
- Error policy: a failed poll shows its error in the status line once per failure streak (not every
  30 s) and is cleared silently on the next success; `NotSignedIn`/401 → the usual return to the
  sign-in page. Put the "should I show this error" decision in the tracker too.
- Remove `DEFAULT_MINUTES`, `MIN_MINUTES`, `MAX_MINUTES`, `MinutesError`, `parse_minutes`,
  `minutes_or_default`, `clamp_minutes`, and `sync_minutes` from `UserSettings` (stored JSON with
  the old key must still load: the lenient settings serde ignores unknown keys — test it) and every
  message about the interval. Keep `SYNCED` for the manual Sync.

## UIs (tui, desktop, web — parity)

- Replace the N-minute auto-sync timer with a 30-second poll of `GET /api/version` feeding
  `SyncTracker`; reload the snapshot and/or settings when it says so, through the same code path as a
  manual Sync, silently (no "Synced" status). Record the version from every snapshot/settings load,
  including the reloads after this app's own saves, so its own changes don't cause a second reload.
- Applying settings from another device must not clobber a settings field the user is typing in on
  this device (e.g. the pie-count box): skip that field's update while it is focused/being edited.
- Web: pause polling while the tab is hidden (`document.visibilityState`) and poll at once when it
  becomes visible again.
- Remove the "Sync every [N] minutes" field from Settings (and its terminal key/handling, tests,
  messages). Manual Sync (button / F12) stays and still shows `SYNCED`.
- Tests first for the state/flow logic; update each crate's CLAUDE.md.

## README

Rewrite the Sync bullet: changes from other devices (data and settings) appear within about 30
seconds; the manual Sync stays; the web pauses while the tab is hidden; and the date rolling over
reloads. Remove the "Sync every N minutes" mention from the settings bullet. Roadmap: tick the Sync
improve item and the "Sync every N minutes" removal.

## Done when

`cargo fmt --all -- --check`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, core wasm
clippy, `cargo test -p txn-desktop`, desktop clippy, `cargo test -p txn-web`, web wasm clippy pass.
