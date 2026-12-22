#!/usr/bin/env bash
# Put a backup made by backup.sh back.
#
#   deploy/restore.sh deploy/backups/db/fbooks-<time>.dump
#
# The dump is loaded into a new database first and swapped in only if that worked. The database
# it replaces is kept under another name. Book files are added back; none are removed.
# The app is offline while this runs. Pass --yes to skip the confirmation.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

yes=""
if [ "${1:-}" = "--yes" ]; then
	yes=1
	shift
fi
[ $# -eq 1 ] && [ -f "$1" ] || {
	echo "usage: $0 [--yes] path/to/fbooks-<time>.dump" >&2
	exit 2
}
dump="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
files="$(cd "$(dirname "$dump")/../files" && pwd)"
# From here on: deploy/, so that COMPOSE_FILE in .env picks the same files as your own commands.
cd "$here"

if [ -z "$yes" ]; then
	read -r -p "Replace the live database with $(basename "$dump")? Type 'restore' to continue: " answer
	[ "$answer" = "restore" ] || exit 1
fi

sql() { docker compose exec -T db psql -U fbooks -d postgres -v ON_ERROR_STOP=1 -q "$@" </dev/null; }

docker compose up -d --wait db
sql -c 'DROP DATABASE IF EXISTS fbooks_incoming'
sql -c 'CREATE DATABASE fbooks_incoming'
docker compose exec -T db pg_restore -U fbooks -d fbooks_incoming --exit-on-error <"$dump"

# If anything goes wrong from here until the swap, the app goes back up with the data it had.
trap 'echo "The restore failed. Starting fbooks again with the data it had." >&2; docker compose up -d' EXIT
docker compose stop caddy api
docker compose run --rm --no-deps -T --user 0:0 -v "$files:/backup:ro" api sh -euc '
	for kind in books covers; do
		[ -d "/backup/$kind" ] || continue
		rsync -rtog --ignore-existing --chown=fbooks:fbooks "/backup/$kind" /data/
	done
' </dev/null

old="fbooks_before_$(date -u +%Y%m%d_%H%M%S)"
sql --single-transaction \
	-c "ALTER DATABASE fbooks RENAME TO $old" \
	-c 'ALTER DATABASE fbooks_incoming RENAME TO fbooks'
trap - EXIT

docker compose up -d
echo "Restored. The previous database is still there as $old."
echo "Once you are happy, remove it with:"
echo "  cd $here && docker compose exec db dropdb -U fbooks $old"
