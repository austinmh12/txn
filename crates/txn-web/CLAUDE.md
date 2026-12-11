# txn-web

Browser interface: yew 0.23 (client-side rendering), compiled to `wasm32-unknown-unknown`
with **trunk**. It talks to `txn-server` over `/api` and depends on `txn-core` **without**
the `db` feature, so it reuses all the core logic but not `Store`.

It isn't a default workspace member. Commands:

```sh
cargo test -p txn-web                                        # host tests of src/state
cargo clippy -p txn-web --target wasm32-unknown-unknown -- -D warnings
cd crates/txn-web && trunk build                             # → dist/, served by txn-server
cd crates/txn-web && trunk serve                             # dev on :8080, proxies /api → :3000
```

## Architecture: `state` (pure) vs `ui` (yew) vs `http`

- **`src/state/`**: all page logic and request building, with **no browser APIs**, so it
  runs in ordinary host tests. Each page has a state module (`entry`, `bills`,
  `categories`, `accounts`, `transactions`, `import`, `export` (Import page's Export
  transactions: `ExportState` over core's `ExportForm`, keeps the last `ExportError` to
  highlight its date box), `summary`, `details`, `lookahead`, `settings`,
  `signin` (`SignInState` over core's `SignInForm`, `Screen` = sign-in page or app with the
  transitions `signed_in`/`session_lost`/`after_sign_out`, remembered JSON),
  `sync` (`SyncTracker` tickets so stale loads never overwrite newer data; `SyncKind`
  Manual/Auto/AfterSave decides the status message; `SyncSetting`),
  plus `month`, `rename`, `chart`, `colors`, `theme`, `pages`, `status`, `format`,
  `error`).
- **`src/state/api.rs`**: `ApiRequest { method, path, body }` builders, one per route, as
  plain data that host tests can inspect (`sign_in`, `sign_out` for the session). It also
  defines `ApiError` (`is_unauthorized()` = status 401).
- **`src/http.rs`**: the only code that sends requests (gloo-net `fetch`). Keep it minimal.
- **`src/ui/`**: thin yew function components that render state and forward events.
  - `ui/app.rs`: `App` holds the `Screen`: the sign-in page (`ui/signin.rs`) until the
    server accepts the credentials, then `SignedInApp`, the app shell (navigation, status
    line, loads `Snapshot`, applies the theme and palette, holds Import and Export state so
    they survive switching pages). `SignedInApp` is only mounted when signed in, so no load
    or sync timer runs before that. Sign out (Settings) sends `DELETE /api/session`.
  - `ui/mod.rs`: `Ctx { data: Rc<Snapshot>, today, notify, reload, session_lost }` passed
    to every page through `PageProps`. `Ctx::submit(request, on_success)` sends a request,
    then reports and reloads. `Ctx::failed` sends any 401 to `session_lost` (back to
    sign-in with `NOT_SIGNED_IN`); the snapshot load does the same.
  - The session is an `HttpOnly` cookie set by the server; fetches are same-origin (also
    through trunk's proxy), so the browser sends it automatically.
  - `ui/widgets.rs`: pieces shared by several pages. Each other file is one page.
  - `ui/import.rs` has the only file-saving helper, `download` (a Blob URL on a temporary
    `<a download>`), used by Save copy and Export transactions. Export needs no server
    route: it runs `ExportForm::export` on `ctx.data.transactions`.
- **`index.html`** (trunk entry, with a pre-paint script that applies the saved theme and
  colours) and **`style.css`** (all styling; light and dark palettes as CSS custom
  properties).

## Browser storage

Stored in localStorage under these keys: `txn-web.theme`, `txn-web.colors`,
`txn-web.start-page`, `txn-web.import-draft`, `txn-web.sync-minutes`, `txn-web.sign-in`
(JSON `Remembered { host, username }` when "Remember me" is ticked, removed when it
isn't; **never the password**). Storage helpers (`stored`, `store`, `forget`) are in
`ui/settings.rs`.

All loading in `ui/app.rs` goes through one `sync: Callback<SyncKind>` (`ctx.reload` is
`AfterSave`). A `gloo_timers` `Timeout` restarts after every finished load. Page state
lives in each component's `use_state` and must survive a new `ctx.data`: never reset it
in an effect keyed on the snapshot. Storage may be missing or refused, so every
access must fall back quietly to the default.

- The theme is applied as `<html data-theme="light|dark|system">`.
- Colours are applied as CSS custom properties on `<html>` (`state::colors::palette_properties`).
  **`index.html` repeats that mapping in its pre-paint script. Keep the two in step.**

## Adding a feature

1. Put the logic in `txn-core` if another UI needs it, otherwise in `state/<page>.rs`.
2. Build the request in `state/api.rs` (the route must exist in `txn-server`; route list
   in `txn_core::api`).
3. Render it in `ui/<page>.rs`. Keep logic out of components.
4. Add tests in `src/state/tests/<page>.rs` (shared builders in `state/tests/fixtures.rs`).

## Gotchas

- chrono needs the `wasmbind` feature so `Local::now()` reads the browser clock. Use
  `Ctx::today` in components rather than calling the clock directly.
- Add any new `web-sys` API to the feature list in `Cargo.toml`.
- Anything that pulls in tokio or sqlx breaks the wasm build. Run the wasm clippy after
  changing core.
