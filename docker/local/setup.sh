#!/usr/bin/env bash
# One-shot setup for the LOCAL stack (docker-compose.local.yml, service `setup`).
# Runs inside the server image after the database is healthy:
#   1. `txn-admin migrate` (creates the schema, or says it is up to date);
#   2. `txn-admin add-user` for the default local user, unless a user with that
#      name (ignoring case) already exists.
# Safe to run any number of times. Never point this at a real deployment: the
# default credentials it uses are for local use only.
set -euo pipefail

: "${TXN_ADMIN_DATABASE_URL:?TXN_ADMIN_DATABASE_URL must be set}"
: "${TXN_LOCAL_USER:?TXN_LOCAL_USER must be set}"
: "${TXN_LOCAL_PASSWORD:?TXN_LOCAL_PASSWORD must be set}"

txn-admin migrate

existing="$(txn-admin list-users)"
if grep -qixF -- "$TXN_LOCAL_USER" <<<"$existing"; then
    echo "User ${TXN_LOCAL_USER} already exists; leaving it alone."
    exit 0
fi

# `add-user` reads the password from a terminal (twice, no echo), not from
# stdin, so run it under `script`, which gives it a pseudo-terminal and
# forwards our stdin to it. Echo is turned off first and the input is sent a
# moment later, so the password never shows up in the logs.
{
    sleep 1
    printf '%s\n%s\n' "$TXN_LOCAL_PASSWORD" "$TXN_LOCAL_PASSWORD"
} | script -qec "stty -echo; txn-admin add-user $(printf '%q' "$TXN_LOCAL_USER")" /dev/null
