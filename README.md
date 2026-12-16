# fbooks

A private, invite-only library for a small community. Members upload PDFs and EPUBs, read them in
the browser on any device, keep bookmarks and notes, and can share books into a catalog that an
admin curates.

- **Backend:** FastAPI, SQLAlchemy, PostgreSQL 17, Python 3.13 (`backend/`)
- **Frontend:** SvelteKit single-page app with PDF.js and epub.js (`frontend/`)
- **Deployment:** Docker Compose with Caddy for HTTPS (`deploy/`)

## Deploying

### 1. What you need

- A Linux server with Docker and the Compose plugin (2.24 or newer). Node and Python are not needed
  on the server; both are inside the images.
- A domain name whose DNS points at the server.
- Ports 80 and 443 reachable from the internet. Caddy uses them to get its HTTPS certificate. On a
  home server this usually means forwarding both on the router.

### 2. Register a sign-in provider

You need Google, GitHub or both. Below, replace `books.example.com` with your domain.

**GitHub:** [github.com/settings/developers](https://github.com/settings/developers) → New OAuth App

- Homepage URL: `https://books.example.com`
- Authorization callback URL: `https://books.example.com/api/auth/github/callback`

**Google:** [console.cloud.google.com/apis/credentials](https://console.cloud.google.com/apis/credentials)
→ Create credentials → OAuth client ID → Web application

- Authorized redirect URI: `https://books.example.com/api/auth/google/callback`

Each gives you a client ID and a client secret for the next step.

### 3. Configure

```sh
git clone <this repository> fbooks
cd fbooks/deploy
cp .env.example .env
chmod 600 .env
```

Fill in `.env`. The comments in it explain each value. Put your own address in
`FBOOKS_ADMIN_EMAILS` (for example `["you@example.com"]`): it must be an address that Google or
GitHub has verified for you.

### 4. Start

From the `deploy/` directory:

```sh
docker compose up -d --build
docker compose ps
```

`db` and `api` should show as healthy after a minute or so. Database migrations run by themselves.
If `api` keeps restarting, `docker compose logs api` says why; a missing setting is named there.

### 5. First sign-in

1. Open `https://books.example.com` and sign in with the account whose email you put in
   `FBOOKS_ADMIN_EMAILS`. It becomes an admin and needs no invite.
2. Create the catalog tags, either in **Admin → Tags** or by loading the example set:
   ```sh
   docker compose exec api python -m app.seed
   ```
   Books can't be submitted to the catalog until at least one tag exists.
3. Invite people from **Admin → Invites**.

## Running it

All commands are from the `deploy/` directory.

### Updating

```sh
./backup.sh
git pull
docker compose up -d --build
```

### Backups

```sh
./backup.sh                      # into deploy/backups/
./backup.sh /mnt/disk/fbooks     # or wherever you like
```

The script runs `docker`, so it needs root or a user in the `docker` group, from cron too. It's safe
while the app is running. Each run writes a new database dump (kept 14 days; set
`KEEP_DAYS` to change that) and copies over any new book files. For a nightly backup, add this to
`crontab -e`, with your own path:

```cron
15 3 * * * /home/you/fbooks/deploy/backup.sh >> /home/you/fbooks-backup.log 2>&1
```

A backup on the same disk won't survive the disk. Copy the folder to another machine too:

```sh
rsync -a /home/you/fbooks/deploy/backups/ you@other-machine:fbooks-backups/
```

Two notes. `.env` is not in the backup, so keep a copy of it somewhere safe. And book files are
never removed from the backup, including books that were later deleted or taken down; if you must
erase one, delete it from `backups/files/` yourself.

### Restoring

```sh
./restore.sh backups/db/fbooks-20260101T031500Z.dump
```

This works on the existing server and on a brand new one (do steps 3 and 4 first, and copy the
`backups/` folder over). The app is offline for the duration. The database being replaced is kept
under another name, and the script prints how to remove it once you're happy.

### Limits

| What | Default | Where to change it |
|---|---|---|
| Size of one book | 100 MB | `FBOOKS_MAX_UPLOAD_BYTES`, and `max_size` in `deploy/Caddyfile` |
| Storage per member | 2 GB | `FBOOKS_USER_QUOTA_BYTES` |
| Uploads per member | 120 an hour | `FBOOKS_RATE_LIMIT_UPLOADS` |
| Reports per member | 20 an hour | `FBOOKS_RATE_LIMIT_REPORTS` |
| New tags per member | 300 an hour | `FBOOKS_RATE_LIMIT_NEW_TAGS` |
| Sign-in attempts and invite checks, per IP | 120 per 10 minutes | `FBOOKS_RATE_LIMIT_PUBLIC` |

Add any of the `FBOOKS_*` variables to `deploy/.env` and run `docker compose up -d` to apply it.

Rate limits are counted in memory, which assumes the API runs as a single process (as the image
does). They reset when it restarts.

## Developing

You need Docker, [uv](https://docs.astral.sh/uv/), Node 22.17+ and poppler (`poppler-utils`).

```sh
# Postgres on localhost:5432
docker compose -f deploy/docker-compose.dev.yml up -d

# API on :8000
cd backend
cp .env.example .env
uv sync
uv run alembic upgrade head
uv run uvicorn app.main:app --reload

# Frontend on :5173, in a second terminal
cd frontend
npm install
npm run dev
```

Open http://localhost:5173. With the example `.env`, the login page has a development sign-in that
needs no provider; use `you@example.com` as the email to be an admin. It cannot be enabled in
production.

### Tests

```sh
cd backend && uv run ruff check . && uv run pytest
cd frontend && npm run check && npx playwright test   # stop the dev servers first
```

After changing API routes or response models, run `npm run gen:api` in `frontend/` to regenerate
the typed client.
