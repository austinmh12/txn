# Browser tests (Playwright)

A few end-to-end tests of the web app in Chromium, meant to catch layout breaks such as a
table header that slides over its rows (the year-grid sticky header bug):

| File | What it checks |
|---|---|
| `tests/sign-in.spec.ts` | a wrong password stays on the sign-in page; signing in opens Summary; Sign out returns to sign-in |
| `tests/entry.spec.ts` | a transaction added on Entry shows up on Transactions |
| `tests/summary.spec.ts` | Summary on a desktop and at phone width: no sideways page scroll, every panel inside the screen, every table header on its table, the Jan–Dec grid header pinned while the page scrolls |
| `tests/tooltip.spec.ts` | hovering (desktop) or tapping (phone) a month comparison shows its explanation inside the window |
| `tests/pages.spec.ts` | every page at desktop and phone width: no sideways page scroll, headers on their tables |

## What a run does

`global-setup.ts` does everything before the tests and cleans up after them:

1. Builds `txn-server`, `txn-admin` (`cargo build`) and the web app (`trunk build`).
   Set `TXN_E2E_SKIP_BUILD=1` to skip this when they are already built.
2. Makes sure the template database `txn_e2e_template` exists on the test Postgres server,
   with the user `e2e` (password `e2e-password-123`). On Linux and macOS it creates it
   with `txn-admin migrate` and `add-user` (run under `script`, because `add-user` reads
   the password from a terminal). On Windows you create it once by hand (below).
3. Copies the template into a throwaway `txn_e2e_<time>` database and runs
   `txn-admin migrate` on it, so new migrations apply without remaking the template.
4. Starts `txn-server` on `http://127.0.0.1:3100` against that database, serving
   `crates/txn-web/dist`, and adds a few transactions through the API (`seed.ts`).
5. After the tests it stops the server and drops the throwaway database. The server's
   output is in `e2e/server.log`.

It never touches a database called `transactions`.

## Requirements

- Postgres at `postgres://postgres:postgres@localhost:5432` (the test server from the root
  `CLAUDE.md`; another one with `TXN_E2E_POSTGRES`).
- Rust with the `wasm32-unknown-unknown` target, and `trunk`.
- Node.js 18 or later.

## Run on Windows (PowerShell)

Once, from the repository root, build and create the template database (type the password
`e2e-password-123` twice when asked):

```powershell
cargo build -p txn-server -p txn-admin
.\target\debug\txn-admin.exe --database-url postgres://postgres:postgres@localhost:5432/txn_e2e_template migrate
.\target\debug\txn-admin.exe --database-url postgres://postgres:postgres@localhost:5432/txn_e2e_template add-user e2e
```

Then, also once, install the packages and Chromium:

```powershell
cd crates\txn-web\e2e
npm install
npx playwright install chromium
```

Each run:

```powershell
cd crates\txn-web\e2e
npx playwright test                      # builds first; add --headed to watch
$env:TXN_E2E_SKIP_BUILD = "1"; npx playwright test; Remove-Item Env:TXN_E2E_SKIP_BUILD
npx playwright test tests/summary.spec.ts
```

## Run on Linux or macOS

```sh
cd crates/txn-web/e2e
npm install
npx playwright install chromium   # skip if Chromium for this Playwright version is installed
npx playwright test
```

## Settings

| Variable | Default | Meaning |
|---|---|---|
| `TXN_E2E_POSTGRES` | `postgres://postgres:postgres@localhost:5432` | Postgres server for the template and throwaway databases |
| `TXN_E2E_PORT` | `3100` | port for `txn-server` (not 3000, so a dev server can keep running) |
| `TXN_E2E_USERNAME` / `TXN_E2E_PASSWORD` | `e2e` / `e2e-password-123` | the template's user |
| `TXN_E2E_SKIP_BUILD` | unset | `1` skips `cargo build` and `trunk build` |

If you change the template user's password, delete `txn_e2e_template` (it is remade on
Linux/macOS) or set the variables to match.

## Adding a test

Use `signIn(page)` from `tests/helpers.ts`, then wait for the seeded data you rely on
(e.g. `#summary-balances` containing "Checking") before checking layout, because the
snapshot loads after the page appears. For a new layout, add
`expectNoSidewaysScroll(page)` and `expectHeadersOnTheirTables(page)` at phone width
(`PHONE`). Prefer labels, roles and the app's own classes (`table.sheet`, `.panel`,
`[data-tip]`) over positions.
