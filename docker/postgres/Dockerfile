# Postgres for transaction-app: creates the `transactions` database (from
# POSTGRES_DB) and the limited `txn_app` role on first start.
# Build context: docker/postgres (see docker-compose.yml).
FROM postgres:17

ENV POSTGRES_DB=transactions

COPY app-role.sql /opt/txn/app-role.sql
COPY --chmod=755 init/01-app-role.sh /docker-entrypoint-initdb.d/01-app-role.sh
