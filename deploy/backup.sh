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
chmod 755 "$dest/files"

stamp="$(date -u +%Y%m%dT%H%M%SZ)"
dump="$dest/db/fbooks-$stamp.dump"
trap 'rm -f "$dump.partial"' EXIT

# The database first, then the files: every file the dump mentions already exists by then.
(umask 077 && docker compose exec -T db pg_dump -U fbooks -Fc fbooks >"$dump.partial")
docker compose exec -T db pg_restore --list <"$dump.partial" >/dev/null # is it readable?
mv "$dump.partial" "$dump"

# No --delete, on purpose: a book deleted right after the dump was taken is still in that dump.
# Files are named by their content hash and never change, so existing ones can be skipped.
docker compose run --rm --no-deps -T --user "$(id -u):$(id -g)" \
	-v "$dest/files:/backup" --entrypoint sh api -c '
		[ -d /data/files ] || exit 0
		rsync -rt --ignore-existing --exclude="*.tmp" /data/files/ /backup/
	' </dev/null

find "$dest/db" -name 'fbooks-*.dump' -type f -mtime "+$keep_days" -delete

echo "Backed up to $dump and $dest/files/"
