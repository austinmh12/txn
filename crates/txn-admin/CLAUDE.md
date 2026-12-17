# txn-admin

The administrator's command line. It is the only thing that runs migrations or creates
users (there is no sign-up). It connects with the database **owner** role; the server uses
the limited `txn_app` role, which can't change the schema.

```sh
txn-admin [--database-url URL] <command>      # or set TXN_ADMIN_DATABASE_URL (no .env file);
                                              # every command but gen-key needs it
  migrate                     # create the database if missing, then apply pending migrations;
                              # prints each one applied, or "already up to date"
  add-user <name>             # prompts for the password twice (no echo)
  set-password <name>         # same prompts; also signs the user out everywhere
  remove-user <name> [--yes]  # deletes the user and all their data; asks first unless --yes
  list-users                  # one username per line
  disable-2fa <name>          # turn off two-factor sign-in and forget their remembered devices
  gen-key                     # print a new TXN_SECRET_KEY (32 random bytes, base64); no database
```

User-facing docs (install, usage, troubleshooting) are in [README.md](README.md); keep them
in step with any command change.

## Layout

- `src/lib.rs`: everything testable.
  - `Cli` / `Command` (clap derive).
  - `Console` trait: `read_password` and `confirm`.
  - `run(&Store, &Command, &mut impl Console, &mut impl Write)`.
  - `AdminError` (`Store`, `Password`, `Io`).
  - `Cli::database_url` is an `Option`; `Command::needs_database()` is false only for
    `gen-key`, which `main.rs` runs before connecting (`gen_key(out)`).
  - Every command except `migrate` and `gen-key` first calls `Store::check_migrations`, so an
    unmigrated database gives `SchemaOutOfDate` ("run `txn-admin migrate`").
  - `set-password` and `remove-user` look the user up (ignoring case) **before** prompting,
    and `add-user` refuses a taken name before prompting.
  - Passwords are checked with `txn_core::validate_new_password`.
  - `migrate` diffs `_sqlx_migrations` before and after `Store::migrate` to report what it
    applied (`Store::migrate` returns nothing).
- `src/main.rs`: the `Terminal` console (`rpassword` for passwords; prompts on stderr,
  `y`/`yes` confirms), connects with `Store::connect` (which doesn't migrate) and maps errors
  to exit code 1.
- The wording here is admin-only CLI output. It stays in this crate, not in `txn_core::messages`.

## Tests

- `tests/admin.rs` (incl. `disable_2fa`, `gen_key`): every command on `TestDb` / `TestDb::unmigrated()` with a scripted
  `Console`.
- `tests/grants.rs` proves the Docker role setup. It runs `docker/postgres/app-role.sql`
  (the SQL that `docker/postgres/init/01-app-role.sh` feeds to psql), filling in the psql
  variables by hand. It runs on a throwaway database, with a scratch `txn_test_app_*` role
  in place of `txn_app`, then migrates as the owner. It checks that the role can do every
  `Store`/`UserStore` operation the server needs, including `check_migrations` and every
  two-factor table, and can't
  CREATE, ALTER, DROP or TRUNCATE. The role is dropped afterwards, after the database.
  **If you change that SQL file, keep this test passing.**

```sh
cargo test -p txn-admin
cargo clippy -p txn-admin --all-targets -- -D warnings
```

## Docker (`docker/`, `docker-compose.yml`, `.env.example`)

Deployment steps are in `docker/README.md`. The server image also contains `txn-admin`,
so `docker compose run --rm server txn-admin …` works without a Rust toolchain on the
host. Shell scripts must keep LF line endings (`.gitattributes`: `*.sh text eol=lf`).

The local install (`docker-compose.local.yml`, `docker/local/`: `setup.sh` plus the
`local.ps1`/`local.sh` wrappers) is a separate compose project, `txn-local`, with
local-only default credentials. Its `setup` service runs `setup.sh` in the server image:
`migrate`, then `add-user` under `script` (which gives it a pseudo-terminal, because
passwords are read from the terminal, never stdin) unless `list-users` already has the
name. If `add-user`'s prompts change, check that script still works.
