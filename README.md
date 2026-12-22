# fbooks

A private, invite-only library for a small community. Members upload PDFs and EPUBs, read them in
the browser on any device, keep bookmarks and notes, and can submit books to a shared catalog that
an admin reviews.

- **Server:** Rust (axum) and PostgreSQL 17 (`server/`)
- **Frontend:** SvelteKit single-page app with PDF.js and epub.js (`frontend/`)
- **Deployment:** Docker Compose, on your [Tailscale](https://tailscale.com) network as its own
  device (`deploy/`)

Contents:

- [What it does](#what-it-does)
- [Who can do what](#who-can-do-what)
- [How it fits together](#how-it-fits-together)
- [Setting it up](#setting-it-up) with `./setup.sh`
- [Letting other people in](#letting-other-people-in)
- [Running without Tailscale](#running-without-tailscale)
- [Running it](#running-it): starting and stopping, updates, backups, restoring, health checks, limits
- [Troubleshooting](#troubleshooting)
- [Developing](#developing): running it locally, the project layout, tests
- [License](#license)

## What it does

- **Read anywhere.** PDFs and EPUBs open in the browser, on a phone or a computer. Your place is
  saved as you read and picked up on your other devices, and two devices never overwrite each
  other's place.
- **Keep what you find.** Bookmarks, highlights in four colours and notes, with search inside the
  book. Notes stay readable, and can be exported, after a book is gone.
- **Your library.** Upload by dropping files anywhere, sort and tag your books, and see what you
  were reading last. Stats show your reading time and a year of reading days.
- **Document types.** Mark each book as a book, textbook, paper, thesis, research notes, lecture
  notes, slides, report or manual, and filter your library or the catalog by type.
- **A shared catalog.** Submit a book with its details (or fetch them by ISBN or title), an admin
  reviews it, and then every member can add it. Books are browsed by a tree of tags, editions are
  linked, and an admin can make a book read-only. Approvals and removals arrive as notices.
- **Easy to run.** Invites, storage limits per member, reports, a history of what happened to the
  catalog, backup and restore scripts, and light and dark themes that follow your device.

## Who can do what

There are three roles. The **owner** runs the server: their email is in the server's settings, and
several people can be owners. **Admins** are members the owner has chosen to help. **Members** are
everyone else.

| | Member | Admin | Owner |
|---|:-:|:-:|:-:|
| Read, annotate and upload their own books | ✓ | ✓ | ✓ |
| Submit books to the catalog, and add catalog books | ✓ | ✓ | ✓ |
| Review submissions, edit, remove or take down catalog books, manage tags | | ✓ | ✓ |
| Make a catalog book read-only (readable in fbooks, no downloads) | | ✓ | ✓ |
| Create invites | | ✓ | ✓ |
| Suspend or remove members, set their storage, see their book titles | | ✓ | ✓ |
| Do the same to admins, make someone an admin, delete an account at once, set the default storage | | | ✓ |
| Invite back someone who was removed | | | ✓ |

- **Personal books are private.** Only their owner can open them or see their notes. Admins can see
  the titles of members' books, and remove one with a reason the member is shown. The owner
  promises never to open anyone's personal books; the software can't stop whoever runs the server
  from looking, and the terms say so.
- **Nobody acts on an owner, or on themselves.** Owners can't act on each other.
- **The catalog keeps its own copy.** Submitting makes a separate copy, so editing or deleting your
  own book doesn't change the catalog's. A removed catalog book can be put back while anyone still
  has it; a take-down removes it from every library and is final.
- **Read-only catalog books.** An admin can turn downloads off for a catalog book. Everyone can
  still read it in fbooks, but the Download button goes and the server refuses to hand the file
  over except to the reader. This stops casual saving, not a determined person: anything a browser
  can show, its user can in the end keep.
- **Leaving.** Members can delete their own account at any time. Someone removed by an admin has 7
  days to download their books. Everyone agrees to the terms before using fbooks, and again when
  they change; they can be read again from **Your account**.
- **No email.** fbooks sends none. Approvals, refusals and removals show up as notices in the app.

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
| `api` | The fbooks server. Brings the database tables up to date when it starts | `caddy` only |
| `db` | PostgreSQL 17, on a network with no route outside Docker | `api` only |

No port is opened on the server, and the server itself doesn't need Tailscale. You need no domain
name, port forwarding or certificate of your own. The server does need internet access: for
Tailscale, for signing in with GitHub or Google, and for "Fetch details" (Open Library and
Crossref, which are sent an ISBN or a title and nothing else).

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
- `git`;
- `/dev/net/tun`, which most servers have (some container-based virtual servers don't).

**In your tailnet's [DNS settings](https://login.tailscale.com/admin/dns)**, turn on **MagicDNS**
and **HTTPS Certificates**. The certificate puts the device's full name, such as
`fbooks.tail1234.ts.net`, in public certificate logs.

**A GitHub or Google account**, to register the sign-in. People sign in with it; fbooks keeps no
passwords.

### 2. Run the setup script

```sh
git clone https://github.com/<you>/fbooks.git
cd fbooks
./setup.sh
```

The script:

1. writes `deploy/.env`, generating the database password and the cookie secret;
2. starts the Tailscale container. It asks for an **auth key**; press Enter instead to get a
   **login link**, and open it to add the device to your tailnet;
3. reads the address the device got, and shows the two URLs to register a GitHub OAuth app with,
   under [github.com/settings/developers](https://github.com/settings/developers);
4. asks for that app's client ID and secret;
5. asks for your email, which makes you the **owner**. Use your primary, verified GitHub address;
6. builds and starts everything, and loads the starting set of catalog tags. The first build takes
   several minutes.

If you'd rather use an auth key, create it under
[Settings → Keys](https://login.tailscale.com/admin/settings/keys) and leave **Ephemeral** off.
It is used once and not saved.

**Parameters.** `./setup.sh --help` lists them all. Anything needed and not given is asked for.

| Option | Environment variable | What it is | Default |
|---|---|---|---|
| `--device-name` | `FBOOKS_TAILSCALE_DEVICE_NAME` | The first part of the address | `fbooks` |
| | `FBOOKS_TAILSCALE_AUTH_KEY` | Tailscale auth key, first login only | login link |
| `--github-client-id` | `FBOOKS_GITHUB_OAUTH_CLIENT_ID` | From your GitHub OAuth app | asked |
| | `FBOOKS_GITHUB_OAUTH_CLIENT_SECRET` | From your GitHub OAuth app | asked |
| `--google-client-id` | `FBOOKS_GOOGLE_OAUTH_CLIENT_ID` | From your Google OAuth client | none |
| | `FBOOKS_GOOGLE_OAUTH_CLIENT_SECRET` | From your Google OAuth client | none |
| `--owner-email` | `FBOOKS_OWNER_EMAILS` | Who owns the server; several can be comma-separated | asked |
| `--local`, `--url`, `--port` | `FBOOKS_PUBLIC_URL`, `FBOOKS_LOCAL_PORT` | [Without Tailscale](#running-without-tailscale) | |

Secrets have no option, so they don't end up in your shell history. Without a terminal, pass
everything as variables.

**Keep a copy of `deploy/.env` somewhere safe**, such as a password manager. Backups don't include it.

**Google sign-in** can be used instead of GitHub, or as well. Create an OAuth client ID of type
*Web application* at [console.cloud.google.com](https://console.cloud.google.com/apis/credentials)
with the redirect URI `<address>/api/auth/google/callback`, then pass its two values to
`./setup.sh` as above. Google restricts which addresses it accepts, and this hasn't been tried
with a `ts.net` one.

### 3. Turn off key expiry

In the [admin console](https://login.tailscale.com/admin/machines), open the `fbooks` device's menu
and choose **Disable key expiry**. Otherwise it has to log in again after a while (180 days by
default) and fbooks is unreachable until it does.

### 4. First sign-in

1. **Sign in.** Open the address the script printed, from a device on your tailnet, with the
   account whose email you gave. You are the owner and need no invite. The first visit can be slow
   while the certificate is fetched.
2. **Agree to the terms.** Everyone does, the owner included.
3. **Check the catalog tags** under **Admin → Tags**, and change them to suit you.
4. **Set up nightly backups** now, before anyone uploads anything. See [Backups](#backups).

## Letting other people in

Each person needs two things: a way to reach the device over Tailscale, and an fbooks invite.

**Reaching it.** In the [admin console](https://login.tailscale.com/admin/machines), open the
`fbooks` device's menu, choose **Share**, and send them the link. They need their own free Tailscale
account and the Tailscale app on each device they read on.

Sharing gives them that one device, on which only fbooks answers: not the server, its files or your
other machines. Share the device rather than inviting people into your tailnet, where Tailscale's
default access rules would let them reach everything.

**The fbooks invite.** Create one under **Admin → Invites** and send them the link yourself. An
invite can be limited to one email, which must be the verified address at their GitHub or Google
account.

**Admins.** Someone joins as a member first; then you, as owner, can make them an admin under
**Admin → Members**.

**Taking someone out.** Suspend or remove them under **Admin → Members**, and also remove their
share of the device in the Tailscale console. A removed member has 7 days to download their books.

## Running without Tailscale

To try fbooks, or to use it on one computer:

```sh
./setup.sh --local
```

It is then at `http://localhost:8080` (`--port` changes it), and only reachable from that computer.
Register that address with GitHub, as the script shows.

To put it behind an HTTPS reverse proxy or tunnel of your own:

```sh
./setup.sh --local --url https://books.example.com
```

Your proxy must:

- run on the same computer, and forward to `http://127.0.0.1:8080`;
- serve HTTPS at exactly the address you gave;
- set `X-Forwarded-For`, so sign-in limits count each visitor separately;
- accept request bodies as large as your upload limit (100 MiB by default), or large uploads fail.

`./setup.sh --tailscale` switches back.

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

The server brings the database tables up to date when it starts. `docker image prune -f` removes
the old image layers an update leaves behind; it never touches your data.

### Backups

```sh
./backup.sh                        # into deploy/backups/
./backup.sh /mnt/backup/fbooks     # or wherever you like
```

The script runs `docker`, so it needs root or a user in the `docker` group, from cron too. It's safe
while the app is running.

- Each run writes a new database dump. Dumps are kept 14 days; set `KEEP_DAYS` to change that.
- It also copies over any new books and covers.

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
- Books are never removed from the backup, including ones later deleted or taken down, and those of
  deleted accounts. If you must erase one, delete it from `books/` and `covers/` in the backup, and
  delete the dumps that mention it, yourself. Old dumps are removed after 14 days.

### Restoring

```sh
./restore.sh /mnt/backup/fbooks/db/fbooks-20260101T031500Z.dump
```

It asks you to type `restore` to confirm. It puts back the database and any missing books and
covers (it looks for them in the `files/` folder next to `db/`). The app is offline while it runs.

The database goes back to how it was at that moment. **Accounts deleted since then come back**, and
have to be deleted again.

The database being replaced is kept under another name, and the script prints how to remove it
once you're happy.

**On a new machine:**

1. Install what [step 1](#1-what-you-need) lists, and clone the repository.
2. Copy your saved `.env` to `deploy/.env`, and the backup folder across.
3. In the Tailscale admin console, remove the old `fbooks` device, so the new one gets the same name
   and your sign-in URLs keep working.
4. Run `./setup.sh`.
5. From `deploy/`, run `./restore.sh` on the newest dump.

### Checking its health

| Check | Command | Good result |
|---|---|---|
| Containers | `docker compose ps` | `db`, `api` and `caddy` healthy, `tailscale` up |
| Tailscale | `docker compose exec tailscale tailscale status` | the `fbooks` device, not logged out |
| Forwarding | `docker compose exec tailscale tailscale serve status` | your address, proxying to `127.0.0.1:80` |
| The app | open `<address>/api/healthz` | `{"status":"ok"}` |
| Recent errors | `docker compose logs --tail 100 api` | no `ERROR` lines |
| Disk space | `df -h /` | well under 90% used |

Container logs are capped at 50 MB per container, so they won't fill the disk. The free disk space
is also shown in the app, under **Admin → Members**.

fbooks turns down uploads, and downloads of everyone's own books, that would leave less than 2 GB
free, because the database stops when the disk is full. Reading goes on as usual. Backups and other
programs on the machine aren't held back by this.

### Limits

Storage per member (2 GB to begin with) is set in the app, under **Admin → Members**. The others go
in `deploy/.env`, followed by `docker compose up -d`:

| What | Default | Setting |
|---|---|---|
| Size of one book, in MiB | 100 | `FBOOKS_MAX_UPLOAD_FILE_MB` |
| Disk space always left free, in MiB | 2048 | `FBOOKS_MIN_FREE_DISK_MB` |
| Uploads per member, an hour | 120 | `FBOOKS_MAX_UPLOADS_PER_HOUR` |
| Reports per member, an hour | 20 | `FBOOKS_MAX_REPORTS_PER_HOUR` |
| New tags per member, an hour | 300 | `FBOOKS_MAX_NEW_TAGS_PER_HOUR` |
| "Fetch details" per member, an hour | 60 | `FBOOKS_MAX_DETAIL_LOOKUPS_PER_HOUR` |
| Sign-in attempts and invite checks, per address, per 10 minutes | 120 | `FBOOKS_MAX_SIGN_IN_ATTEMPTS_PER_10_MINUTES` |
| How long a sign-in lasts, in days | 30 | `FBOOKS_STAY_SIGNED_IN_DAYS` |
| How long an invite works, in days | 7 | `FBOOKS_INVITE_VALID_DAYS` |

The hourly and sign-in limits are counted in memory, and start again when the server restarts.

## Troubleshooting

| What you see | Likely cause and fix |
|---|---|
| `api` keeps restarting | `docker compose logs api` names the problem. Usually a setting missing from `.env`, or `FBOOKS_DATABASE_PASSWORD` changed after the first start. |
| The address doesn't load | Your device isn't connected to Tailscale, or the containers are down: run `docker compose up -d`, then see [health checks](#checking-its-health). |
| It stays unreachable after a reboot or a Tailscale restart | `caddy` normally rejoins by itself within a minute. If not, run `docker compose up -d`. |
| The `tailscale` container asks to log in again | Its key expired, or the device was removed. `docker compose logs tailscale` shows a new login link. Then turn off key expiry (step 3). |
| The device is called `fbooks-1` | An older `fbooks` device still exists. Remove it, rename this one in the console, then run `./setup.sh` again. |
| A shared user can't open it | They haven't accepted the share, or your access rules don't let shared users reach port 443. |
| Sign-in fails with "redirect_uri mismatch" or similar | The callback URL registered with GitHub must be `FBOOKS_PUBLIC_URL` from `.env` followed by `/api/auth/github/callback`. Run `./setup.sh` after renaming the device or tailnet. |
| Changes are refused as coming from another site | `FBOOKS_PUBLIC_URL` doesn't match the address in your browser. `localhost` and `127.0.0.1` count as different addresses. |
| Sign-in fails for everyone | Check the clock with `timedatectl`. Sign-in tokens and certificates depend on the time. |
| You changed your email at GitHub and are no longer the owner | Put the new address in `FBOOKS_OWNER_EMAILS`, run `docker compose up -d`, then sign in again. Invite links you made before that stop working. |
| An invited person sees "This invite can't be used" | The invite expired, was used up, was revoked, or is for a different email. Create a new one under **Admin → Invites**. |
| The build stops with "Killed" or runs out of memory | Not enough memory to build the server. Add swap, or use a bigger machine. |

## Developing

You need Docker and Node 24. Rust runs inside Docker (`server/dev.sh`), so it needn't be installed.

```sh
# Postgres on localhost:5432
docker compose -f deploy/docker-compose.dev.yml up -d

# The server on :8000
export FBOOKS_MODE=development FBOOKS_ALLOW_TEST_SIGN_IN=true
export FBOOKS_PUBLIC_URL=http://localhost:5173 FBOOKS_OWNER_EMAILS=you@example.com
export FBOOKS_DATABASE_URL=postgres://fbooks:fbooks@localhost:5432/fbooks_local_test
export SQLX_OFFLINE=true   # build from the committed query data in server/.sqlx/
server/dev.sh cargo run -- reset-test-database   # the first time, and to start over
server/dev.sh cargo run

# The frontend on :5173, in a second terminal
cd frontend
npm install
npm run dev
```

Open http://localhost:5173. The login page then has a test sign-in that needs no provider; use
`you@example.com` to be the owner. The server refuses to start with it in production.

`npm run dev` and `npm run build` copy PDF.js's worker and fonts into `frontend/static/pdfjs/`
first; that folder is generated and not committed.

### Project layout

```
server/                 the API server (Rust)
  src/routes/           one file per area of the HTTP API
  src/catalog/          submissions, review, removals, editions, shelves and the history
  src/library/          books as each person sees them, and taking in uploads
  src/extract/          reading titles, covers and text out of PDFs and EPUBs
  migrations/           the database schema
  .sqlx/                saved query data, so the server builds without a database
  tests/                API and database tests, races included
  terms.md              the terms everyone agrees to
frontend/               the web app (SvelteKit)
  src/routes/           one folder per page
  src/lib/reader/       the PDF and EPUB reading engines
  src/lib/components/   the pieces pages are built from
  src/lib/ui/           shared controls: menus, dialogs, toasts, tooltips
  src/app.css           design tokens (colours, type, spacing) and shared styles
  e2e/                  browser tests, with sample books
deploy/                 Docker Compose files, Caddy, and the backup and restore scripts
setup.sh                sets up a server from scratch
```

### Tests

```sh
server/check.sh                                              # needs the development database
cd frontend && npm run check && npx playwright test          # stop the dev servers first
```

After changing API routes or response types, run `npm run gen:api` in `frontend/` to regenerate
the typed client. After changing a database query, run
`server/dev.sh cargo sqlx prepare -- --all-targets` and commit `server/.sqlx/`.

**Database changes** go in a new file in `server/migrations/`. Once a server has been set up, don't
edit an earlier one: the server refuses to start on a database made from a different version of it.

**Against a production stack.** One test checks the real build behind Caddy: the
Content-Security-Policy, the security headers and the `/api` proxy. It only reads, so it is safe to
run against a deployed site, from a device on your tailnet:

```sh
cd frontend
PROD_URL=https://fbooks.tail1234.ts.net npx playwright test -c playwright.prod.config.ts
```

On a server set up with `--local`, leave `PROD_URL` out: the test then uses `http://localhost:8080`.

## License

fbooks is released under the [MIT License](LICENSE).
