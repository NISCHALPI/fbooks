#!/usr/bin/env bash
# Every server check. Needs the development database (see dev.sh).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
"$here/dev.sh" sh -euc '
    cargo fmt --check
    cargo sqlx database setup
    cargo sqlx prepare --check -- --all-targets
    cargo clippy --all-targets --locked -- -D warnings
    cargo test --locked
'
# The frontend's types come from the server's API description. Fails if they are out of date.
SQLX_OFFLINE=true "$here/dev.sh" cargo run -q --locked -- dump-openapi |
    diff -u "$here/../frontend/openapi.server.json" - ||
    { echo "API changed: run 'npm run gen:api' in frontend/" >&2; exit 1; }
