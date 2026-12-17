# txn-admin

The administrator's command line for the transaction app. It runs database migrations and
manages user accounts (there is no sign-up). It connects as the database **owner** role
(`POSTGRES_USER` in the Docker setup), never as the server's limited `txn_app` role, which
can't change the schema.

## Install

From the repo root:

```sh
cargo install --path crates/txn-admin --locked
```

This puts `txn-admin` in `~/.cargo/bin` (on your PATH if Rust was installed with rustup).
Run it again after pulling changes. Without installing, use
`cargo run -p txn-admin -- …`, or `docker compose run --rm server txn-admin …` (the server
image contains it). On a Docker host without Rust, copy the binary out of the server image;
see [Running txn-admin on the server host](../../docker/README.md#running-txn-admin-on-the-server-host).

## Usage

```sh
txn-admin [--database-url URL] <command>
```

The URL can also come from the `TXN_ADMIN_DATABASE_URL` environment variable. No `.env`
file is read. With the Docker setup the database is published on host port **5433**
(`TXN_DB_PORT` in the compose `.env`), not 5432.

```powershell
$env:TXN_ADMIN_DATABASE_URL = "postgres://postgres:PASSWORD@localhost:5433/transactions"
```

| Command | What it does |
|---|---|
| `migrate` | Creates the database if it's missing, then applies pending migrations. Lists each one applied, or says it's already up to date |
| `add-user <name>` | Creates a user. Asks for the password twice, without echo (at least 8 characters) |
| `set-password <name>` | Sets a new password the same way, signs that user out everywhere and forgets their remembered devices |
| `remove-user <name> [--yes]` | Deletes the user and **all their data**. Asks first unless `--yes` |
| `list-users` | One username per line |
| `disable-2fa <name>` | Turns off the user's two-factor sign-in (lost phone and recovery codes) and forgets their remembered devices. They can set it up again |
| `gen-key` | Prints a new `TXN_SECRET_KEY` (32 random bytes, base64) for the server. Needs no database URL |

Every command except `migrate` and `gen-key` refuses to run until the schema is up to date.

Deployment steps (Docker, first deploy, backups, upgrading) are in
[docker/README.md](../../docker/README.md).

## Troubleshooting

**`password authentication failed` and the password is right.** You're probably reaching a
different Postgres. If Postgres is installed on the host, `localhost:5432` goes to it, not
to the Docker container, which is on `localhost:5433` (`TXN_DB_PORT`). Use port 5433 in the
URL. [docker/README.md](../../docker/README.md#troubleshooting) shows how to check what's
listening on a port.

**`password authentication failed` after changing `POSTGRES_PASSWORD` in `.env`.** The
Postgres image only applies that password when the database is first created (empty
`db-data` volume). Editing `.env` later doesn't change the password stored in the
database, so it still expects the old one. Either put the old password back in your
`--database-url`, or set the new one inside the database:

```sh
docker compose exec db psql -U postgres -d transactions
```

then `\password postgres` (and `\password txn_app` if you also changed `TXN_APP_PASSWORD`),
then `\q`. See
[Changing the database passwords](../../docker/README.md#changing-the-database-passwords)
for details.

**Special characters in the password.** Characters such as `@ : / # ? %` must be
percent-encoded in the URL, e.g. `p@ss` becomes `p%40ss`. Also put the whole URL in
**single quotes** on the command line (`'postgres://…'`), otherwise the shell rewrites `$`,
`!` and backticks in the password and the server sees a different one (bash; in PowerShell
use single quotes too).

**`The database schema is out of date`.** Run `txn-admin migrate` first.
