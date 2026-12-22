#!/usr/bin/env bash
# Back up the database and the uploaded books.
#
#   deploy/backup.sh [destination]        default destination: deploy/backups
#
# Safe to run while the app is running, and from cron. Writes
#   <destination>/db/fbooks-<time>.dump   one per run, deleted after KEEP_DAYS days (default 14)
#   <destination>/files/                  the books and covers; only new files are copied
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
dest="${1:-$here/backups}"
keep_days="${KEEP_DAYS:-14}"

mkdir -p "$dest/db" "$dest/files"
dest="$(cd "$dest" && pwd)"
# From here on: deploy/, so that COMPOSE_FILE in .env picks the same files as your own commands.
cd "$here"
chmod 700 "$dest" # the dump holds members' emails and notes

stamp="$(date -u +%Y%m%dT%H%M%SZ)"
dump="$dest/db/fbooks-$stamp.dump"
trap 'rm -f "$dump.partial"' EXIT

# Files are named by their content hash and never change, so existing ones can be skipped. There is
# no --delete, on purpose: older dumps still mention books that have since been deleted. The copy
# runs as root because only the server's own user can read the originals, and hands the copies to
# you. rsync's status 24 means a file was deleted while it was copying, which is fine.
copy_files() {
	docker compose run --rm --no-deps -T --user 0:0 -e COPY_OWNER="$(id -u):$(id -g)" \
		-v "$dest/files:/backup" api sh -euc '
			for kind in books covers; do
				[ -d "/data/$kind" ] || continue
				rsync -rtog --ignore-existing --chown="$COPY_OWNER" "/data/$kind" /backup/ || [ $? -eq 24 ]
			done
		' </dev/null
}

# The files are copied before the dump, for a book deleted just after it, and again afterwards, for
# one added just before it. Either way the files the dump mentions are in the backup.
copy_files
(umask 077 && docker compose exec -T db pg_dump -U fbooks -Fc fbooks >"$dump.partial")
docker compose exec -T db pg_restore --list <"$dump.partial" >/dev/null # is it readable?
mv "$dump.partial" "$dump"

copy_files

find "$dest/db" -name 'fbooks-*.dump' -type f -mtime "+$keep_days" -delete

echo "Backed up to $dump and $dest/files/"
