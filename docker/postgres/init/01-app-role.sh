#!/usr/bin/env bash
# Runs once, when the postgres image initialises an empty data directory
# (docker-entrypoint-initdb.d). Creates the limited `txn_app` role the server
# uses; see /opt/txn/app-role.sql for the grants.
set -euo pipefail

if [ -z "${TXN_APP_PASSWORD:-}" ]; then
    echo "01-app-role.sh: TXN_APP_PASSWORD must be set" >&2
    exit 1
fi

psql -v ON_ERROR_STOP=1 \
    --username "$POSTGRES_USER" \
    --dbname "$POSTGRES_DB" \
    -v app_role=txn_app \
    -v app_password="$TXN_APP_PASSWORD" \
    -v owner="$POSTGRES_USER" \
    -v dbname="$POSTGRES_DB" \
    -f /opt/txn/app-role.sql
