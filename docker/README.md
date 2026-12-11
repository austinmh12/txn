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

## First deploy

Run everything from the repo root.

1. **Secrets.** Copy `.env.example` to `.env` and set `POSTGRES_PASSWORD` and
   `TXN_APP_PASSWORD`. Compose reads `.env` next to `docker-compose.yml`. Never commit it.
   `TXN_APP_PASSWORD` is only read when the database is first created. To change it later,
   use `ALTER ROLE txn_app PASSWORD '…'` in `psql` as well.

2. **Start the database.**

   ```sh
   docker compose up -d --build db
   ```

3. **Migrate**, as the owner role. Either from the host (with a Rust toolchain; the `db`
   port is published on `127.0.0.1:5432`):

   ```sh
   cargo run --release -p txn-admin -- --database-url postgres://postgres:PASSWORD@localhost:5432/transactions migrate
   ```

   or inside the server image, which reaches the database as `db`:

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

   Other commands: `set-password <name>` (also signs them out everywhere),
   `remove-user <name>` (deletes all their data; asks first unless `--yes`) and
   `list-users`.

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

## Upgrading

1. Pull the new code: `git pull`.
2. Rebuild the images: `docker compose build`.
3. Migrate (step 3 above). `migrate` lists what it applied, or says the database is
   already up to date.
4. Restart the server: `docker compose up -d server`.

Until step 3 runs, a new server refuses to start and says to run `txn-admin migrate`.

## Notes

- The `db` port is published on `127.0.0.1` only, so that `txn-admin` can run from the
  host. Change it in `docker-compose.yml`, or remove it if you always use
  `docker compose run`.
- The server's settings come from its environment: `DATABASE_URL` (set by compose to the
  `txn_app` role), `TXN_SERVER_ADDR` (`0.0.0.0:3000` in the image), `TXN_WEB_DIST`,
  `TXN_SECURE_COOKIES`, `TXN_CORS_ORIGINS` and `RUST_LOG`.
- The init script only runs when the `db-data` volume is empty. `docker compose down -v`
  deletes the volume and **all data**.
