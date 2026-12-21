#!/usr/bin/env bash
# Starts the server against a throwaway database for the Playwright run.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
docker compose -f "$here/../../deploy/docker-compose.dev.yml" up -d --wait >&2

export FBOOKS_MODE=development FBOOKS_ALLOW_TEST_SIGN_IN=true
export FBOOKS_PUBLIC_URL=http://localhost:5173 # the browser's origin (Vite proxies /api)
export FBOOKS_OWNER_EMAILS=admin@example.com
export FBOOKS_DATABASE_URL=postgres://fbooks:fbooks@localhost:5432/fbooks_e2e
export FBOOKS_FILE_STORAGE_DIR=/tmp/fbooks-files # inside the container, so gone with it
# The whole suite signs in and uploads from one address within a couple of minutes.
export FBOOKS_MAX_SIGN_IN_ATTEMPTS_PER_10_MINUTES=100000 FBOOKS_MAX_UPLOADS_PER_HOUR=100000
export FBOOKS_MAX_REPORTS_PER_HOUR=100000 FBOOKS_MAX_NEW_TAGS_PER_HOUR=100000
export FBOOKS_MAX_DETAIL_LOOKUPS_PER_HOUR=100000

export SQLX_OFFLINE=true DEV_CONTAINER_NAME=fbooks-e2e-server
docker rm -f "$DEV_CONTAINER_NAME" >/dev/null 2>&1 || true # left over from an interrupted run
exec "$here/../../server/dev.sh" sh -ec \
    'cargo run --locked -- reset-test-database && exec cargo run --locked'
