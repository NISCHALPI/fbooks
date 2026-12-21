# fbooks

A private, invite-only library for a small community. Members upload PDFs and EPUBs, read them in
the browser on any device, keep bookmarks and notes, and can share books into a catalog that an
admin curates.

- **Backend:** FastAPI, SQLAlchemy, PostgreSQL 17, Python 3.13 (`backend/`)
- **Frontend:** SvelteKit single-page app with PDF.js and epub.js (`frontend/`)
- **Deployment:** Docker Compose, on your [Tailscale](https://tailscale.com) network as its own device (`deploy/`)

Contents:

- [Setting it up](#setting-it-up) with `./setup.sh`
- [Letting other people in](#letting-other-people-in)
- [Running without Tailscale](#running-without-tailscale)
- [Running it](#running-it): starting and stopping, updates, backups, restoring, health checks, limits
- [Troubleshooting](#troubleshooting)
- [Developing](#developing)

## How it fits together

```
a device on your tailnet ──► https://fbooks.<tailnet>.ts.net
                                  │
                  ┌───── on your server, inside Docker ─────┐
                  │  tailscale ─► caddy ─► api ─► db        │
                  └─────────────────────────────────────────┘
```

| Container | What it does | Reachable from |
|---|---|---|
| `tailscale` | Joins your tailnet as the device `fbooks`, holds the HTTPS certificate, forwards to `caddy` | your tailnet, port 443 |
| `caddy` | Serves the app, forwards `/api` to `api`. Shares the `tailscale` container's network | `tailscale` only |
| `api` | The FastAPI server. Runs database migrations by itself when it starts | `caddy` only |
| `db` | PostgreSQL 17, on a network with no route outside Docker | `api` only |

No port is opened on the server, and the server itself doesn't need Tailscale. You need no domain
name, port forwarding or certificate of your own. The server does need internet access, to reach
Tailscale and GitHub.

The Compose files in `deploy/` are `docker-compose.yml` (the app, publishing nothing) plus one of
`docker-compose.tailscale.yml` or `docker-compose.local.yml`. `COMPOSE_FILE` in `deploy/.env`
picks them, so a plain `docker compose` command run in `deploy/` uses the right ones.

Your data lives in Docker volumes: `fbooks_pgdata` (the database), `fbooks_books` (uploaded books
and covers) and `fbooks_tailscale` (the device's login).

## Setting it up

### 1. What you need

**A Linux server**, x86-64 or ARM64, with:

- [Docker Engine](https://docs.docker.com/engine/install/) with Compose 2.24 or newer, usable
  without `sudo` (`sudo usermod -aG docker $USER`, then log in again);
- `git` and `python3`;
- `/dev/net/tun`, which most servers have (some container-based virtual servers don't).

**In your tailnet's [DNS settings](https://login.tailscale.com/admin/dns)**, turn on **MagicDNS**
and **HTTPS Certificates**. The certificate puts the device's full name, such as
`fbooks.tail1234.ts.net`, in public certificate logs.

**A GitHub account**, to register the sign-in. People sign in with it; fbooks keeps no passwords.

### 2. Run the setup script

```sh
git clone https://github.com/<you>/fbooks.git
cd fbooks
./setup.sh
```

The script:

1. writes `deploy/.env`, generating the database password and signing key;
2. starts the Tailscale container. It asks for an **auth key**; press Enter instead to get a
   **login link**, and open it to add the device to your tailnet;
3. reads the address the device got, and shows the two URLs to register a GitHub OAuth app with,
   under [github.com/settings/developers](https://github.com/settings/developers);
4. asks for that app's client ID and secret;
5. asks for your email, which becomes the first admin. Use your primary, verified GitHub address;
6. builds and starts everything. The first build takes a few minutes.

If you'd rather use an auth key, create it under
[Settings → Keys](https://login.tailscale.com/admin/settings/keys) and leave **Ephemeral** off.
It is used once and not saved.

**Parameters.** `./setup.sh --help` lists them all. Anything not given is asked for.

| Option | Environment variable | What it is | Default |
|---|---|---|---|
| `--hostname` | `TS_HOSTNAME` | Device name, the first part of the address | `fbooks` |
| | `TS_AUTHKEY` | Tailscale auth key, first login only | login link |
| `--github-client-id` | `FBOOKS_GITHUB_CLIENT_ID` | From your GitHub OAuth app | asked |
| | `FBOOKS_GITHUB_CLIENT_SECRET` | From your GitHub OAuth app | asked |
| `--admin-email` | `FBOOKS_ADMIN_EMAILS` | Your GitHub email; several can be comma-separated | asked |
| `--local`, `--url`, `--port` | `FBOOKS_BASE_URL`, `FBOOKS_PORT` | [Without Tailscale](#running-without-tailscale) | |

Secrets have no option, so they don't end up in your shell history. Without a terminal, pass
everything as variables.

**Keep a copy of `deploy/.env` somewhere safe**, such as a password manager. Backups don't include it.

**Google sign-in** can be used instead of GitHub, or as well. Create an OAuth client ID of type
*Web application* at [console.cloud.google.com](https://console.cloud.google.com/apis/credentials)
with the redirect URI `<address>/api/auth/google/callback`, put its two values in `deploy/.env` and
run `./setup.sh` again. Google restricts which addresses it accepts, and this hasn't been tried
with a `ts.net` one.

### 3. Turn off key expiry

In the [admin console](https://login.tailscale.com/admin/machines), open the `fbooks` device's menu
and choose **Disable key expiry**. Otherwise it has to log in again after a while (180 days by
default) and fbooks is unreachable until it does.

### 4. First sign-in

1. **Sign in as admin.** Open the address the script printed, from a device on your tailnet, with
   the account whose email you gave. It becomes an admin and needs no invite. The first visit can be
   slow while the certificate is fetched.
2. **Create the catalog tags**, either in **Admin → Tags** or by loading the example set, from
   `deploy/`:
   ```sh
   docker compose exec api python -m app.seed
   ```
   Books can't be submitted to the catalog until at least one tag exists.
3. **Set up nightly backups** now, before anyone uploads anything. See [Backups](#backups).

## Letting other people in

Each person needs two things: a way to reach the device over Tailscale, and an fbooks invite.

**Reaching it.** In the [admin console](https://login.tailscale.com/admin/machines), open the
`fbooks` device's menu, choose **Share**, and send them the link. They need their own free Tailscale
account and the Tailscale app on each device they read on.

Sharing gives them that one device, on which only fbooks answers: not the server, its files or your
other machines. Share the device rather than inviting people into your tailnet, where Tailscale's
default access rules would let them reach everything.

**The fbooks invite.** Create one in **Admin → Invites** and send them the link yourself. If you
fill in **Only for this email**, it must be the primary, verified address on their GitHub account.

## Running without Tailscale

To put fbooks behind an HTTPS reverse proxy or tunnel of your own:

```sh
./setup.sh --local --url https://books.example.com
```

fbooks then listens on `127.0.0.1:8080` on the server (`--port` changes it). Your proxy must:

- serve HTTPS at exactly the address you gave, and forward to `http://127.0.0.1:8080`;
- set `X-Forwarded-For`, so sign-in limits count each visitor separately;
- accept request bodies of up to 110 MB, or large uploads fail.

The proxy has to run on the server itself. `./setup.sh --tailscale` switches back.

## Running it

Commands are from the `deploy/` directory.

### Starting and stopping

```sh
docker compose up -d     # start
docker compose down      # stop and remove the containers
```

Setup is not needed again: the settings are in `.env`, and the books, database and Tailscale login
are in volumes. Containers restart by themselves after a crash or reboot, unless you stopped them.
Make sure Docker starts at boot: `sudo systemctl enable docker`.

> **Never** run `docker compose down -v` on the server. It deletes the volumes, **including every
> uploaded book** and the database. So does `docker volume prune --all` while the containers are
> removed.

After editing `.env`, run `docker compose up -d` to apply it.

### Updating

```sh
./backup.sh
git pull
docker compose pull --ignore-buildable   # newer Tailscale and PostgreSQL images
docker compose build --pull              # newer base images for the app
../setup.sh
docker image prune -f
```

Migrations run by themselves when `api` restarts. `docker image prune -f` removes the old image
layers an update leaves behind; it never touches your data.

### Backups

```sh
./backup.sh                        # into deploy/backups/
./backup.sh /mnt/backup/fbooks     # or wherever you like
```

The script runs `docker`, so it needs root or a user in the `docker` group, from cron too. It's safe
while the app is running.

- Each run writes a new database dump. Dumps are kept 14 days; set `KEEP_DAYS` to change that.
- It also copies over any new book files.

**Back up to a second drive.** A backup on the same disk doesn't survive that disk failing.
Plug in a USB drive formatted as ext4 and find its UUID with `lsblk -f`. Then add this line to
`/etc/fstab`; `nofail` lets the machine still boot without the drive:

```
UUID=<the drive's UUID>  /mnt/backup  ext4  defaults,nofail  0  2
```

Then create the mount point and mount it:

```sh
sudo mkdir -p /mnt/backup && sudo mount -a
sudo chown $USER /mnt/backup
```

**Run it nightly.** Add this to `crontab -e`, with your own paths:

```cron
15 3 * * * mountpoint -q /mnt/backup && /home/you/fbooks/deploy/backup.sh /mnt/backup/fbooks >> /home/you/fbooks-backup.log 2>&1
```

`mountpoint -q /mnt/backup` skips the run when the drive isn't mounted. Without it, the backup
would quietly go to the disk it's meant to protect. Check the log now and then to see that
backups are still being made.

**Keep a copy away from home** too, against theft, fire or a power surge that takes both drives:

```sh
rsync -a /mnt/backup/fbooks/ you@other-machine:fbooks-backups/
```

**Two things to know:**

- `.env` is not in the backup, so keep a copy of it somewhere safe.
- Book files are never removed from the backup, including books that were later deleted or taken down. If you must erase one, delete it from `files/` in the backup yourself.

### Restoring

```sh
./restore.sh /mnt/backup/fbooks/db/fbooks-20260101T031500Z.dump
```

It asks you to type `restore` to confirm. It puts back the database and any missing book files
(it looks for them in the `files/` folder next to `db/`). The app is offline while it runs.

The database being replaced is kept under another name, and the script prints how to remove it
once you're happy.

**On a new machine:**

1. Install what [step 1](#1-what-you-need) lists, and clone the repository.
2. Copy your saved `.env` to `deploy/.env`, and the backup folder across.
3. In the Tailscale admin console, remove the old `fbooks` device, so the new one gets the same name
   and your GitHub URLs keep working.
4. Run `./setup.sh`.
5. From `deploy/`, run `./restore.sh` on the newest dump.

### Checking its health

| Check | Command | Good result |
|---|---|---|
| Containers | `docker compose ps` | `db`, `api` and `caddy` healthy, `tailscale` up |
| Tailscale | `docker compose exec tailscale tailscale status` | the `fbooks` device, not logged out |
| Forwarding | `docker compose exec tailscale tailscale serve status` | your address, proxying to `127.0.0.1:80` |
| The app | open `<address>/api/healthz` | `{"status":"ok"}` |
| Recent errors | `docker compose logs --tail 100 api` | no tracebacks |
| Disk space | `df -h /` | well under 90% used |

Container logs are capped at 50 MB per container, so they won't fill the disk.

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
After changing the Caddyfile, run `docker compose up -d --build caddy`.

Rate limits are counted in memory, which assumes the API runs as a single process (as the image
does). They reset when it restarts.

## Troubleshooting

| What you see | Likely cause and fix |
|---|---|
| `api` keeps restarting | `docker compose logs api` names the problem. Usually a setting missing from `.env`, or `POSTGRES_PASSWORD` changed after the first start. |
| The address doesn't load | Your device isn't connected to Tailscale, or the containers are down: run `docker compose up -d`, then see [health checks](#checking-its-health). |
| It stays unreachable after a reboot or a Tailscale restart | `caddy` normally rejoins by itself within a minute. If not, run `docker compose up -d`. |
| The `tailscale` container asks to log in again | Its key expired, or the device was removed. `docker compose logs tailscale` shows a new login link. Then turn off key expiry (step 3). |
| The device is called `fbooks-1` | An older `fbooks` device still exists. Remove it, rename this one in the console, then run `./setup.sh` again. |
| A shared user can't open it | They haven't accepted the share, or your access rules don't let shared users reach port 443. |
| Sign-in fails with "redirect_uri mismatch" or similar | The callback URL registered with GitHub must be `FBOOKS_BASE_URL` from `.env` followed by `/api/auth/github/callback`. Run `./setup.sh` after renaming the device or tailnet. |
| Actions fail with "Cross-origin request blocked" | `FBOOKS_BASE_URL` doesn't match the address in your browser. |
| Sign-in fails for everyone | Check the clock with `timedatectl`. Sign-in tokens and certificates depend on the time. |
| An invited person sees "This invite can't be used" | The invite expired, was used up, was revoked, or is for a different email. Create a new one in **Admin → Invites**. |
| The build stops with "Killed" or runs out of memory | Not enough memory. Add swap, or use a bigger machine. |
| Uploads of large books fail | They're over the size limit; see [Limits](#limits). |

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

**Against a production stack.** One test checks the real build behind Caddy: the
Content-Security-Policy, the security headers and the `/api` proxy. It only reads, so it is safe to
run against a deployed site, from a device on your tailnet:

```sh
cd frontend
PROD_URL=https://fbooks.tail1234.ts.net npx playwright test -c playwright.prod.config.ts
```

On a server set up with `--local`, leave `PROD_URL` out: the test then uses `http://localhost:8080`.
