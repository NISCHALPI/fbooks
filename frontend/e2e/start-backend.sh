#!/usr/bin/env bash
# Starts the API against a throwaway database for the Playwright run.
set -euo pipefail
here="$(dirname "$0")"
rm -rf "$here/.fixtures" # sample books are regenerated once per test run
cd "$here/../../backend"
uv run python -W ignore scripts/reset_e2e_db.py
export FBOOKS_ENV=dev FBOOKS_DEV_LOGIN=true
export FBOOKS_BASE_URL=http://localhost:5173 # the browser's origin (Vite proxies /api)
export FBOOKS_ADMIN_EMAILS='["admin@example.com"]'
export FBOOKS_DATABASE_URL=postgresql+asyncpg://fbooks:fbooks@localhost:5432/fbooks_e2e
export FBOOKS_DATA_DIR="$PWD/.e2e-data"
# The whole suite signs in and uploads from one address within a couple of minutes.
export FBOOKS_RATE_LIMIT_PUBLIC=100000 FBOOKS_RATE_LIMIT_UPLOADS=100000
export FBOOKS_RATE_LIMIT_REPORTS=100000 FBOOKS_RATE_LIMIT_NEW_TAGS=100000
exec uv run uvicorn app.main:app --port 8000
