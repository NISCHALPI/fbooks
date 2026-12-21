#!/usr/bin/env bash
# Runs a command in the Rust toolchain container, with this folder mounted:
#   ./dev.sh cargo test
# It needs the development database: docker compose -f ../deploy/docker-compose.dev.yml up -d
# sqlx checks the queries against a scratch database named after the current migrations, so editing
# a migration moves to a new, empty one. Make it with: ./dev.sh cargo sqlx database setup
# FBOOKS_* variables set in your shell are passed on. DEV_CONTAINER_NAME names the container.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
image=fbooks-server-dev
schema=$(cat "$here"/migrations/*.sql | sha256sum | cut -c1-12)
database_url=${DATABASE_URL:-postgres://fbooks:fbooks@localhost:5432/fbooks_schema_$schema}

# Quick when nothing changed. Everything goes to stderr so the command's own output stays clean.
docker build -q -t "$image" -f "$here/Dockerfile.dev" \
    --build-arg "UID=$(id -u)" --build-arg "GID=$(id -g)" "$here" >&2

args=(--rm --init --network host
    -v "$here:/work"
    -v fbooks-cargo-registry:/usr/local/cargo/registry
    -v fbooks-cargo-target:/target
    -e "DATABASE_URL=$database_url")
for name in "${!FBOOKS_@}"; do args+=(-e "$name"); done
# Set it to build from the query data in .sqlx/ without looking at a database.
[ -z "${SQLX_OFFLINE:-}" ] || args+=(-e SQLX_OFFLINE)
[ -z "${DEV_CONTAINER_NAME:-}" ] || args+=(--name "$DEV_CONTAINER_NAME")

exec docker run "${args[@]}" "$image" "$@"
