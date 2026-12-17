#!/usr/bin/env bash
# Local install of transaction-app with LOCAL-ONLY default credentials.
# Wraps docker-compose.local.yml; see docker/README.md, "Local install".
#
#   docker/local/local.sh [up]    build and start (migrates, adds the default user)
#   docker/local/local.sh down    stop; keeps the data
#   docker/local/local.sh reset   stop and DELETE the local data volume
#   docker/local/local.sh logs    follow the server log
#   docker/local/local.sh status  show the containers
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
compose=(docker compose -f "$root/docker-compose.local.yml")

case "${1:-up}" in
    up)
        "${compose[@]}" up -d --build
        echo
        echo "transaction-app (local) is running: http://127.0.0.1:${TXN_LOCAL_PORT:-3000}"
        echo "Sign in as '${TXN_LOCAL_USER:-local}' with password '${TXN_LOCAL_PASSWORD:-local-password}'."
        echo "These are LOCAL-ONLY defaults. Do not use them for a real deployment."
        ;;
    down) "${compose[@]}" down ;;
    reset) "${compose[@]}" down -v ;;
    logs) "${compose[@]}" logs -f server ;;
    status) "${compose[@]}" ps -a ;;
    *)
        echo "usage: $0 [up|down|reset|logs|status]" >&2
        exit 2
        ;;
esac
