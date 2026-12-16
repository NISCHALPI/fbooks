# fbooks

A private, invite-only library for a small community. Members upload PDFs and EPUBs, read them in
the browser on any device, keep bookmarks and notes, and can share books into a catalog that an
admin curates.

- **Backend:** FastAPI, SQLAlchemy, PostgreSQL 17, Python 3.13 (`backend/`)
- **Frontend:** SvelteKit single-page app with PDF.js and epub.js (`frontend/`)
- **Deployment:** Docker Compose with Caddy for HTTPS (`deploy/`)

Contents:

- [Deploying on a Raspberry Pi](#deploying-on-a-raspberry-pi), step by step from a blank Pi
- [Deploying on another server](#deploying-on-another-server)
- [Running it](#running-it): updates, backups, restoring, health checks, limits
- [Troubleshooting](#troubleshooting)
- [Developing](#developing)

## How it fits together

Three containers run on one machine, started by `deploy/docker-compose.yml`:

| Container | What it does | Reachable from |
|---|---|---|
| `caddy` | Serves the app, gets and renews the HTTPS certificate, forwards `/api` to `api` | the internet, ports 80 and 443 |
| `api` | The FastAPI server. Runs database migrations by itself when it starts | `caddy` only |
| `db` | PostgreSQL 17 | `api` only |

All data lives in Docker volumes: `fbooks_pgdata` (the database), `fbooks_books` (uploaded books
and covers) and `fbooks_caddy_data` (the certificate). Rebuilding or updating the containers
keeps them. `docker compose down -v` or `docker volume prune` deletes them, books included.

When idle, all three use about 150 MB of memory together.

## Deploying on a Raspberry Pi

### 1. What you need

**Hardware**

- **A Raspberry Pi 5 or Pi 4 with 4 GB of memory or more.**
  - A 2 GB model runs the app fine but is tight for building it. Use [option B in step 7](#option-b-build-on-another-computer) for it.
  - A Pi 3 or Pi Zero 2 W won't do: they have only 1 GB of memory.
- **A USB 3 SSD, or an NVMe drive on a Pi 5.** Run the whole system from it, not from a microSD card.
  - A database writes constantly, and SD cards wear out and corrupt under that.
  - 128 GB or more leaves plenty of room. The software takes about 3 GB; the rest is for books.
  - On a Pi 4, plug the drive into a blue USB 3 port.
- **The official power supply:** 27 W USB-C for a Pi 5, 15 W for a Pi 4. Weak supplies cause random crashes and corrupt disks.
- **Cooling:** the Active Cooler on a Pi 5, or a case with a fan or heatsink on a Pi 4.
- **An Ethernet cable to your router.** It's steadier than Wi-Fi for a server.

**Other things**

- **A domain name pointing at your home connection.** A free [DuckDNS](https://www.duckdns.org)
  subdomain such as `mybooks.duckdns.org` works; step 4 covers it.
- **A Google or GitHub account** to register the sign-in with (step 5).
- **A router where you can forward ports**, and an internet connection with a public IPv4 address. Step 4 shows how to check.

### 2. Prepare the Pi

1. **Install the OS.** On your computer, open [Raspberry Pi Imager](https://www.raspberrypi.com/software/) and pick:
   - **Device:** your Pi model.
   - **OS:** Raspberry Pi OS (other) → **Raspberry Pi OS Lite (64-bit)**. Lite has no desktop, which a server doesn't need.
   - **Storage:** the SSD, connected to your computer with a USB adapter.
   - In the settings, set a hostname (for example `fbooks`), a username and password, and enable SSH with your public key.
2. **Boot from the SSD.** Connect it to the Pi and switch on, with no SD card inserted.
   - A Pi 5, and a Pi 4 with a recent bootloader, boot from USB by themselves.
   - If a Pi 4 doesn't, boot it once from an SD card and run `sudo raspi-config` → Advanced Options → Boot Order → USB Boot.
3. **Log in from your computer:**
   ```sh
   ssh you@fbooks.local
   ```
4. **Check it's the 64-bit system.** These must print `aarch64` and `64`:
   ```sh
   uname -m
   getconf LONG_BIT
   ```
5. **Update everything:**
   ```sh
   sudo apt update && sudo apt full-upgrade -y
   sudo apt install -y git unattended-upgrades
   sudo reboot
   ```
   `unattended-upgrades` installs security updates by itself from now on.
6. **Check the clock is synced.** Look for `System clock synchronized: yes`:
   ```sh
   timedatectl
   ```
   A wrong clock breaks HTTPS certificates and sign-in.
7. **Check there's enough swap (2 GB of memory models only).** Run `free -h`; the build needs swap if there's less than about 2 GB of it. How to add it depends on the release:
   - **Raspberry Pi OS based on Bookworm (Debian 12):** set `CONF_SWAPSIZE=2048` in `/etc/dphys-swapfile`, then run `sudo systemctl restart dphys-swapfile`.
   - **Newer releases** manage swap with `rpi-swap`. Put the change in a file under `/etc/rpi/swap.conf.d/` (see `man swap.conf`), then reboot.

### 3. Install Docker

Docker's install script works on Raspberry Pi OS. Download it, read it if you like, then run it:

```sh
curl -fsSL https://get.docker.com -o get-docker.sh
sudo sh get-docker.sh
sudo usermod -aG docker $USER
sudo systemctl enable docker
```

Log out and back in so the `docker` group applies, then check the versions. Compose must be 2.24
or newer:

```sh
docker version
docker compose version
```

Docker now starts at boot, and the containers come back by themselves after a reboot or power
cut. They're set to `restart: unless-stopped`.

### 4. Make it reachable from the internet

**Give the Pi a fixed address on your network.** In your router's settings, find the DHCP section
and reserve the Pi's current address. `hostname -I` on the Pi shows that address, for example
`192.168.1.50`.

**Forward ports 80 and 443** (TCP) on the router to that address. Caddy needs both: 80 to prove
to Let's Encrypt that you control the domain, and 443 for the site itself.

**Check you have a public IP address.** Compare two numbers:

- the "WAN" or "Internet" address on your router's status page;
- the address that this command prints, from any computer at home:
  ```sh
  curl -4 https://ifconfig.me
  ```

If they match, you're fine. If they differ, or the router's address starts with `100.64` to
`100.127`, your provider uses CGNAT: ports can't be forwarded to you, and the internet can't reach
the Pi directly. Ask your provider for a public IPv4 address; many give one on request. (Cloudflare
Tunnel and similar services get around CGNAT, but this setup doesn't support them yet. Caddy expects
to handle HTTPS itself, and every visitor would arrive from one address and share one sign-in rate
limit.)

**Point a domain at it.** Home addresses change from time to time, so use dynamic DNS. With DuckDNS:

1. Sign in at [duckdns.org](https://www.duckdns.org), create a subdomain (for example `mybooks`), and copy your token.
2. On the Pi, run `crontab -e` and add this line with your subdomain and token. It updates the address every 5 minutes:
   ```cron
   */5 * * * * curl -fsS "https://www.duckdns.org/update?domains=mybooks&token=YOUR-TOKEN&ip=" >/dev/null
   ```
   The token controls your subdomain, so keep it private.

If you own a domain, use your DNS provider's dynamic DNS instead, or an `A` record if your address
never changes.

The rest of this guide writes `books.example.com` for your domain; use yours instead.

### 5. Register a sign-in provider

You need Google, GitHub or both. People sign in with these; fbooks keeps no passwords.

**GitHub:** [github.com/settings/developers](https://github.com/settings/developers) → New OAuth App

- Homepage URL: `https://books.example.com`
- Authorization callback URL: `https://books.example.com/api/auth/github/callback`

**Google:** [console.cloud.google.com/apis/credentials](https://console.cloud.google.com/apis/credentials)
→ Create credentials → OAuth client ID → Web application

- Authorized redirect URI: `https://books.example.com/api/auth/google/callback`
- On the OAuth consent screen, set the publishing status to **In production**. While it says
  *Testing*, only the Google accounts listed as test users can sign in. fbooks asks only for
  name and email, which needs no review by Google.

Each gives you a client ID and a client secret for the next step.

### 6. Configure

If the repository is private, the Pi needs permission to read it first:

1. Create a key on the Pi with `ssh-keygen -t ed25519`.
2. On GitHub, open the repository's **Settings → Deploy keys** and add the contents of
   `~/.ssh/id_ed25519.pub`. Read-only access is enough.
3. Clone with the SSH address, `git@github.com:<you>/fbooks.git`, in the first command below.

On the Pi:

```sh
git clone https://github.com/<you>/fbooks.git
cd fbooks/deploy
cp .env.example .env
chmod 600 .env
nano .env
```

In `.env`, fill in every value; the comments in the file explain each one.

- **`DOMAIN`:** your domain alone, without `https://`.
- **`POSTGRES_PASSWORD` and `FBOOKS_SECRET_KEY`:** generate each with the command written above it in the file. Set them before the first start: Postgres reads its password only when it first creates the database, so changing it afterwards stops `api` from connecting.
- **`FBOOKS_ADMIN_EMAILS`:** your own address, for example `["you@example.com"]`. It must be an address Google or GitHub has verified for you. This account becomes the first admin.
- **The client ID and secret** from step 5. Leave a provider's two values empty if you didn't register it.

Keep a copy of `.env` somewhere safe, such as a password manager. Backups don't include it.

### 7. Build and start

There are two ways. Option A is simpler. Option B is for 2 GB models, or to save time.

#### Option A: build on the Pi

From the `deploy/` directory:

```sh
docker compose up -d --build
```

The first build downloads several hundred megabytes and takes a while, longer on a Pi 4 than on
a Pi 5. Later updates reuse most of it.

#### Option B: build on another computer

Docker can build the Pi's images on a PC. Your computer needs Docker with buildx, which current
Docker includes.

1. **Turn on ARM64 emulation**, once per computer. The API image runs install steps, so building it for the Pi needs this:
   ```sh
   docker run --privileged --rm tonistiigi/binfmt --install arm64
   ```
   The Caddy image needs no emulation: its build stage runs on your computer's own architecture.
2. **Build both images** from the repository folder:
   ```sh
   docker buildx build --platform linux/arm64 -t fbooks-api --load backend
   docker buildx build --platform linux/arm64 -t fbooks-caddy --load -f deploy/caddy.Dockerfile .
   ```
   These names replace any local `fbooks-api` and `fbooks-caddy` images on that computer.
3. **Copy them to the Pi:**
   ```sh
   docker save fbooks-api fbooks-caddy | gzip | ssh you@fbooks.local 'gunzip | docker load'
   ```
4. **Start on the Pi**, from `deploy/`. `--no-build` tells Compose to use the images you copied:
   ```sh
   docker compose up -d --no-build
   ```

#### Then check it

```sh
docker compose ps
```

After a minute or so, `db` and `api` should show `healthy` and `caddy` should show `Up`.

- If `api` keeps restarting, run `docker compose logs api`; a missing or wrong setting is named there.
- `docker compose logs caddy` shows the certificate being fetched. It needs ports 80 and 443 forwarded and the domain pointing at you.

Then check from a phone on mobile data. This tests the real internet path, not your home network:

```
https://books.example.com/api/healthz      → {"status":"ok"}
```

### 8. First sign-in

1. **Sign in as admin.** Open `https://books.example.com` and sign in with the account whose email you put in `FBOOKS_ADMIN_EMAILS`. It becomes an admin and needs no invite.
2. **Create the catalog tags**, either in **Admin → Tags** or by loading the example set:
   ```sh
   docker compose exec api python -m app.seed
   ```
   Books can't be submitted to the catalog until at least one tag exists.
3. **Invite people** from **Admin → Invites**. Each invite is a link you send them.
4. **Set up nightly backups** now, before anyone uploads anything. See [Backups](#backups).

## Deploying on another server

Any 64-bit Linux machine with Docker works the same way: an x86 or ARM VPS, or an old PC. Skip
the Pi-specific parts of steps 1 and 2. Install Docker (step 3). Make sure the server's public
address has ports 80 and 443 open and a domain pointing at it (step 4). Then follow steps 5 to 8.
On a VPS, the provider's firewall must allow 80 and 443.

## Running it

All commands are from the `deploy/` directory.

### Updating

```sh
./backup.sh
git pull
docker compose up -d --build
docker image prune -f
```

Migrations run by themselves when `api` restarts. `docker image prune -f` removes the old image
layers an update leaves behind; it never touches your data. With option B, build and copy the
images again, then run `docker compose up -d --no-build`.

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
`/etc/fstab`; `nofail` lets the Pi still boot without the drive:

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
would quietly go to the SSD it's meant to protect. Check the log now and then to see that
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

**On a new Pi:**

1. Do steps 2 to 7 with the same `.env`.
2. Copy the backup folder over.
3. Run `./restore.sh` on the newest dump.

### Keeping the Pi healthy

| Check | Command | Good result |
|---|---|---|
| Containers | `docker compose ps` | `db` and `api` healthy, `caddy` up |
| Recent errors | `docker compose logs --tail 100 api` | no tracebacks |
| Disk space | `df -h /` | well under 90% used |
| Temperature | `vcgencmd measure_temp` | under about 70 °C |
| Power and throttling | `vcgencmd get_throttled` | `throttled=0x0`. Anything else means a weak power supply or overheating |

Container logs are capped at 50 MB per container, so they won't fill the disk.

> **Never** run `docker compose down -v` or `docker volume prune` on the server. Both delete the
> volumes that hold the database and every uploaded book. To stop the app, use
> `docker compose stop` or `docker compose down` (without `-v`).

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
| The browser warns about the certificate, or `caddy` logs show ACME errors | Let's Encrypt can't reach the Pi. Check the domain points at your current public address, ports 80 and 443 are forwarded, and there's no CGNAT (step 4). Caddy retries by itself. |
| The site works on mobile data but not on home Wi-Fi | Your router doesn't support "NAT loopback". Make the domain point at the Pi's local address inside your home: add a local DNS entry on the router, or on Pi-hole if you use it. |
| Sign-in fails with "redirect_uri mismatch" or similar | The callback URL registered in step 5 must match `https://<DOMAIN>/api/auth/<provider>/callback` exactly. |
| Google sign-in works only for you | The consent screen is still in *Testing*. Set it to *In production* (step 5). |
| Sign-in fails for everyone and the Pi's clock is wrong | Run `timedatectl` and fix time sync. Sign-in tokens and certificates depend on the time. |
| An invited person sees "This invite can't be used" | The invite expired, was used up or was revoked. Create a new one in **Admin → Invites**. |
| The build stops with "Killed" or runs out of memory | Not enough memory. Add swap (step 2), or build on another computer (step 7, option B). |
| The Pi reboots or freezes under load | Run `vcgencmd get_throttled`. Anything other than `0x0` points at the power supply or cooling. |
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
Content-Security-Policy, the security headers and the `/api` proxy. Run it against a deployed site:

```sh
cd frontend
PROD_URL=https://books.example.com npx playwright test -c playwright.prod.config.ts
```

To try the production stack on your own computer, use `DOMAIN=localhost` with throwaway secrets.
Caddy then makes its own certificate, so add `PROD_INSECURE=1` to accept it:

```sh
PROD_URL=https://localhost PROD_INSECURE=1 npx playwright test -c playwright.prod.config.ts
```
