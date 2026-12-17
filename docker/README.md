# Deploying with Docker

Two services, defined in `docker-compose.yml` at the repo root:

| Service | Image | What it does |
|---|---|---|
| `db` | `docker/postgres/Dockerfile` (`postgres:17`) | Creates the `transactions` database and, on first start, the limited `txn_app` role (`docker/postgres/init/01-app-role.sh`, grants in `docker/postgres/app-role.sql`) |
| `server` | `docker/server/Dockerfile` | `txn-server` on port 3000, also serving the built web app. The image contains `txn-admin` too |

`txn_app` can read and write rows but has no DDL rights. Tables are created by
`txn-admin migrate`, run as the owner role (`POSTGRES_USER`); default privileges give
`txn_app` access to them. The server never migrates: it refuses to start until the schema
is up to date. Terminal and desktop apps sign in to the server; only the server holds
database credentials.

For a quick install on your own machine with default credentials, see
[Local install](#local-install) instead.

## Local install

`docker-compose.local.yml` runs the whole app on one machine with built-in defaults: no
`.env`, no Rust toolchain, one command. **The defaults are for local use only**: the
passwords are written in this repo, so never expose this stack or use it as a real
deployment (follow [First deploy](#first-deploy) for that).

```powershell
.\docker\local\local.ps1            # Windows PowerShell (up is the default)
```

```sh
docker/local/local.sh               # Linux/macOS, or Git Bash
```

If PowerShell refuses to run scripts ("running scripts is disabled on this system"), run it
as `powershell -ExecutionPolicy Bypass -File .\docker\local\local.ps1`, which changes the
policy for that run only.

Both are thin wrappers around
`docker compose -f docker-compose.local.yml up -d --build`, which:

1. builds and starts `db` (the same image as the deploy) and waits until it is healthy;
2. runs `setup` once (`docker/local/setup.sh` in the server image): `txn-admin migrate`,
   then `txn-admin add-user` for the default user, skipped when a user with that name
   already exists;
3. starts `server` once `setup` has succeeded.

Then open `http://127.0.0.1:3000` and sign in as `local` / `local-password`. The terminal
and desktop apps use `http://127.0.0.1:3000` as their Server.

| Command (`local.ps1` / `local.sh`) | What it does |
|---|---|
| `up` (default) | Build and start; migrate; add the default user if missing. Safe to run again, e.g. after `git pull` to upgrade |
| `down` | Stop and remove the containers; the data stays |
| `reset` | `down` and **delete the local data volume** (all local data) |
| `logs` | Follow the server log |
| `status` | Show the containers (`setup` shows as exited, which is expected) |

Local-only defaults, each overridable by setting the variable in your shell before `up`
(`$env:TXN_LOCAL_PORT = '3001'` in PowerShell, `export TXN_LOCAL_PORT=3001` in sh) or in
`.env` (the deploy variables there are ignored by this file):

| Variable | Default | Notes |
|---|---|---|
| `TXN_LOCAL_USER` | `local` | Sign-in name of the user `setup` adds |
| `TXN_LOCAL_PASSWORD` | `local-password` | Its password, at least 8 characters. Only used when the user is added; change it later with `txn-admin set-password` |
| `TXN_LOCAL_PORT` | `3000` | Web app and API on `127.0.0.1` |
| `TXN_LOCAL_DB_PORT` | `5434` | Postgres on `127.0.0.1` (not 5432 or the deploy's 5433) |
| `TXN_LOCAL_POSTGRES_PASSWORD` | `local-postgres-password` | Owner role `postgres`. Like the deploy, both database passwords only apply when the volume is first created; `reset` to change them |
| `TXN_LOCAL_APP_PASSWORD` | `local-app-password` | The server's `txn_app` role |
| `TXN_LOCAL_SECRET_KEY` | empty | A `txn-admin gen-key` key, to try two-factor sign-in |

It is a separate compose project (`txn-local`) with its own volume (`txn-local_db-data`), so
it never touches the deploy stack's data, and every port is bound to `127.0.0.1` only. It
does use host port 3000 like the deploy stack, so run one at a time or set `TXN_LOCAL_PORT`.

Other admin commands run in the same image:

```sh
docker compose -f docker-compose.local.yml run --rm --entrypoint txn-admin setup list-users
docker compose -f docker-compose.local.yml run --rm --entrypoint txn-admin setup add-user bob
```

Why `setup.sh` uses `script`: `txn-admin add-user` reads the password from a terminal (twice,
without echo), never from stdin, so the script runs it under `script`, which gives it a
pseudo-terminal, and types the password in with echo off so it never reaches the logs.

## First deploy

Run everything from the repo root.

1. **Secrets.** Copy `.env.example` to `.env` and set `POSTGRES_PASSWORD` and
   `TXN_APP_PASSWORD`. Compose reads `.env` next to `docker-compose.yml`. Never commit it.
   For two-factor sign-in also set `TXN_SECRET_KEY` (see
   [Two-factor sign-in key](#two-factor-sign-in-key)).
   Both passwords are only read when the database is first created (empty `db-data`
   volume). Editing `.env` afterwards does not change them; see
   [Changing the database passwords](#changing-the-database-passwords).

2. **Start the database.**

   ```sh
   docker compose up -d --build db
   ```

3. **Migrate**, as the owner role. Either from the host (with a Rust toolchain; the `db`
   port is published on `127.0.0.1:5433`, or `TXN_DB_PORT` from `.env`):

   ```sh
   cargo run --release -p txn-admin -- --database-url postgres://postgres:PASSWORD@localhost:5433/transactions migrate
   ```

   Not `localhost:5432`: if Postgres is also installed on the host, that's where 5432 goes
   (see [Troubleshooting](#troubleshooting)).

   Or run it inside the server image, which reaches the database as `db` on its own port 5432:

   ```sh
   docker compose build server
   docker compose run --rm server txn-admin --database-url postgres://postgres:PASSWORD@db:5432/transactions migrate
   ```

   Instead of `--database-url` you can set `TXN_ADMIN_DATABASE_URL`
   (`docker compose run -e TXN_ADMIN_DATABASE_URL=… --rm server txn-admin migrate`).

4. **Add users.** There is no sign-up. The password is asked for twice and not echoed
   (at least 8 characters).

   ```sh
   txn-admin --database-url … add-user alice
   ```

   Other commands: `set-password <name>` (also signs them out everywhere and forgets their
   remembered devices), `remove-user <name>` (deletes all their data; asks first unless
   `--yes`), `list-users`, `disable-2fa <name>` (turns off two-factor sign-in for someone who
   lost their phone and recovery codes, and forgets their remembered devices) and `gen-key`
   (prints a new `TXN_SECRET_KEY`; needs no database).

5. **Start the server.**

   ```sh
   docker compose up -d --build server
   ```

   The web app is at `http://HOST:3000`. The terminal and desktop apps use the same address
   as their Server.

6. **HTTPS.** Put the server behind a reverse proxy that terminates TLS (Caddy, nginx,
   Traefik, …) and forwards to port 3000. Then set `TXN_SECURE_COOKIES=true` in `.env` and
   run `docker compose up -d server` again, so the session cookie is only sent over HTTPS.
   Once the proxy is in place, you can bind the server port to loopback only
   (`"127.0.0.1:3000:3000"`) so nothing reaches it unencrypted.

   Also set `TXN_TRUST_PROXY=true` in `.env`. The sign-in limits count wrong passwords per
   username and per client address, and behind a proxy every connection comes from the proxy,
   so without this all users share one address. With it, the server takes the address from the
   **last** `X-Forwarded-For` entry, which your proxy must append (Caddy, nginx
   `proxy_add_x_forwarded_for` and Traefik do). Leave it `false` when clients reach the server
   directly, or anyone could choose their own address by sending that header.

## Two-factor sign-in key

Users can turn on two-factor sign-in (authenticator app codes). The server stores each user's
authenticator key encrypted with AES-256-GCM under `TXN_SECRET_KEY`, 32 random bytes in base64.
Make one and put it in `.env`:

```sh
docker compose run --rm server txn-admin gen-key     # or: txn-admin gen-key
```

```
TXN_SECRET_KEY=Zm9v…=
```

Then `docker compose up -d server`. The server logs a warning at startup when the key is not
set, and refuses to start when it is set but not a valid key.

- Keep the key secret, and back it up **separately** from the database dumps: a dump without
  the key can't reveal anyone's authenticator key.
- Don't change it once users have set up two-factor sign-in: the stored keys can't be read with
  another key, and those users can only sign in on a remembered device until you run
  `txn-admin disable-2fa <name>` (they can then set it up again).
- Without a key, nobody can set up two-factor sign-in, and users who have it can only sign in on
  a remembered device ("The server is missing TXN_SECRET_KEY; ask the admin").

Recovery codes and remembered-device tokens are stored only as SHA-256 hashes and need no key.

## Backups

Data lives in the `db-data` named volume. Dump it with `pg_dump` inside the container:

```sh
docker compose exec -T db pg_dump -U postgres -Fc transactions > transactions-$(date +%F).dump
```

To restore into a freshly created `db` (after step 2, before migrating):

```sh
docker compose exec -T db pg_restore -U postgres -d transactions --no-owner < transactions-2026-12-11.dump
```

`txn_app`'s rights on restored tables come from the default privileges, because the tables
are recreated by the owner. Keep dumps somewhere other than the Docker host.

## Running txn-admin on the server host

To run `txn-admin` directly on the Docker host instead of through `docker compose run`:

1. **Get the binary.** Copy it out of the server image (no Rust needed). It is built on
   Debian bookworm (glibc 2.36), so it runs on Ubuntu 24.04 or Debian 12 and newer:

   ```sh
   docker compose cp server:/usr/local/bin/txn-admin ./txn-admin
   sudo install -m 755 txn-admin /usr/local/bin/ && rm txn-admin
   ```

   (`docker compose cp` needs the `server` container to exist; run
   `docker compose up -d server` first if it doesn't.) On older systems such as Ubuntu 22.04,
   build it instead with a Rust toolchain: `cargo install --path crates/txn-admin --locked`.

2. **Find the published port.**

   ```sh
   docker compose port db 5432        # e.g. 127.0.0.1:5433
   ```

   If this prints nothing, the `db` service has no `ports:` entry. Add it back from this
   repo's `docker-compose.yml` and run `docker compose up -d db`.

3. **Connect to that address.** Use `127.0.0.1` rather than `localhost` (the port is
   published on IPv4 only), and put the URL in **single quotes** so the shell leaves `$`,
   `!` and backticks in the password alone:

   ```sh
   export TXN_ADMIN_DATABASE_URL='postgres://postgres:PASSWORD@127.0.0.1:5433/transactions'
   txn-admin list-users
   ```

   To keep it across logins without leaving the password in your shell history, put that
   `export` line in a file only you can read and `source` it when needed:

   ```sh
   install -m 600 /dev/null ~/.txn-admin.env && nano ~/.txn-admin.env
   . ~/.txn-admin.env && txn-admin list-users
   ```

After an upgrade, copy the binary again so it matches the server's migrations.

## Troubleshooting

**`password authentication failed for user "postgres"` even though the password is
right.** Check that `txn-admin` is reaching the container and not another Postgres on
the host. A Postgres installed on the host (e.g. the Windows service `postgresql-x64-17`)
usually listens on 5432, so `localhost:5432` goes to it. The container is published on
`127.0.0.1:5433` (`TXN_DB_PORT`). Use that port in `--database-url`. To see what's
listening on a port:

```powershell
Get-NetTCPConnection -LocalPort 5432 -State Listen | Select-Object LocalAddress, OwningProcess, @{n='Process';e={(Get-Process -Id $_.OwningProcess).ProcessName}}
```

Also check the quoting: put the URL in single quotes (`'postgres://…'`). Unquoted, the shell
rewrites `$`, `!` and backticks in the password, so the server sees a different one.

If the password really did change after the first start, see the next section.

## Changing the database passwords

The Postgres image applies `POSTGRES_PASSWORD` and `TXN_APP_PASSWORD` only on its first
start, when the `db-data` volume is empty, and stores them in the database. Changing them
in `.env` later has no effect on their own. The database keeps the old passwords, so
`txn-admin` fails to sign in (`password authentication failed for user "postgres"`). If
`TXN_APP_PASSWORD` changed, the server can't connect either.

To switch to the new values, set them inside the database too. Inside the container, psql
connects over the local socket without a password:

```sh
docker compose exec db psql -U postgres -d transactions
```

Then at the `transactions=#` prompt (each asks for the new password twice, without echo,
and keeps it out of your shell history):

```
\password postgres
\password txn_app
\q
```

Use the values now in `.env`. Skip the `txn_app` line if only `POSTGRES_PASSWORD` changed.
If `POSTGRES_USER` isn't `postgres`, use that name after `-U` and `\password`. Then
run `docker compose up -d server` so the server reconnects with the new app password.

If the database holds nothing worth keeping yet, you can start over instead:
`docker compose down -v` deletes the volume (**all data**), then `docker compose up -d db`
creates it again with the current `.env`.

A password containing characters such as `@ : / # ? %` must be percent-encoded in a
database URL, e.g. `p@ss` becomes `p%40ss` in `--database-url`.

## Upgrading

1. Pull the new code: `git pull`.
2. Rebuild the images: `docker compose build`.
3. Migrate (step 3 above). `migrate` lists what it applied, or says the database is
   already up to date.
4. Restart the server: `docker compose up -d server`.

Until step 3 runs, a new server refuses to start and says to run `txn-admin migrate`.

## Notes

- The `db` port is published on `127.0.0.1:5433` only (`TXN_DB_PORT` in `.env`), so that
  `txn-admin` can run from the host without clashing with a Postgres installed there. Remove
  it from `docker-compose.yml` if you always use `docker compose run`.
- The server's settings come from its environment: `DATABASE_URL` (set by compose to the
  `txn_app` role), `TXN_SERVER_ADDR` (`0.0.0.0:3000` in the image), `TXN_WEB_DIST`,
  `TXN_SECURE_COOKIES`, `TXN_TRUST_PROXY`, `TXN_CORS_ORIGINS` and `RUST_LOG`.
- The init script only runs when the `db-data` volume is empty. `docker compose down -v`
  deletes the volume and **all data**.
