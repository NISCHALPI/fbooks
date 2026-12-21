#!/usr/bin/env bash
# Set up fbooks: write deploy/.env, build the containers and start them. Run `./setup.sh --help`.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
deploy="$here/deploy"
env_file="$deploy/.env"

usage() {
	cat <<'EOF'
Usage: ./setup.sh [options]

Writes deploy/.env (generating the secrets, asking for the rest), builds the containers and starts
them. Safe to run again, for example after `git pull`: what is already in .env is kept.
After the first run, `docker compose up -d` in deploy/ is all you need.

How fbooks is reached:
  --tailscale              its own device on your tailnet (the default)
  --local                  127.0.0.1 on this machine, behind an HTTPS proxy of your own

Options (each can also be given as the environment variable in brackets):
  --hostname NAME          Tailscale device name, default fbooks          [TS_HOSTNAME]
  --admin-email EMAIL      your primary, verified GitHub email            [FBOOKS_ADMIN_EMAILS]
  --github-client-id ID    from your GitHub OAuth app                     [FBOOKS_GITHUB_CLIENT_ID]
  --url https://...        --local only: the address people will open     [FBOOKS_BASE_URL]
  --port NUMBER            --local only: port on 127.0.0.1, default 8080  [FBOOKS_PORT]
  -h, --help               this text

Secrets are asked for (hidden), or read from the environment. They are not options, so that they
don't end up in your shell history:
  FBOOKS_GITHUB_CLIENT_SECRET   from your GitHub OAuth app
  TS_AUTHKEY                    Tailscale auth key, first login only. Without one you get a link.
EOF
}

die() {
	echo "setup: $*" >&2
	exit 1
}
say() { printf '\n==> %s\n' "$*"; }

mode=""
while [ $# -gt 0 ]; do
	case "$1" in
	--tailscale) mode=tailscale ;;
	--local) mode=local ;;
	-h | --help)
		usage
		exit 0
		;;
	--hostname | --admin-email | --github-client-id | --url | --port)
		[ $# -ge 2 ] && [ -n "$2" ] || die "$1 needs a value"
		case "$1" in
		--hostname) export TS_HOSTNAME="$2" ;;
		--admin-email) export FBOOKS_ADMIN_EMAILS="$2" ;;
		--github-client-id) export FBOOKS_GITHUB_CLIENT_ID="$2" ;;
		--url) export FBOOKS_BASE_URL="$2" ;;
		--port) export FBOOKS_PORT="$2" ;;
		esac
		shift
		;;
	*) die "unknown option: $1 (see ./setup.sh --help)" ;;
	esac
	shift
done

get_value() {
	[ -f "$env_file" ] || return 0
	sed -n "s/^$1=//p" "$env_file" | tail -n 1
}

set_value() {
	local tmp
	tmp="$(umask 077 && mktemp "$env_file.XXXXXX")"
	VALUE="$2" awk -v key="$1" '
		index($0, key "=") == 1 { print key "=" ENVIRON["VALUE"]; done = 1; next }
		{ print }
		END { if (!done) print key "=" ENVIRON["VALUE"] }
	' "$env_file" >"$tmp"
	mv "$tmp" "$env_file"
}

# The environment wins over .env, which wins over the default.
setting() {
	local value="${!1:-}"
	[ -n "$value" ] || value="$(get_value "$1")"
	echo "${value:-${2:-}}"
}

random_hex() { head -c "$1" /dev/urandom | od -An -tx1 | tr -d ' \n'; }

ask() { # ask VARIABLE "Prompt" [secret]
	local answer=""
	[ -t 0 ] || die "$1 is not set. Run this in a terminal, or pass it in (see ./setup.sh --help)."
	if [ "${3:-}" = secret ]; then
		read -r -s -p "$2: " answer
		echo >&2
	else
		read -r -p "$2: " answer
	fi
	echo "$answer"
}

# ---------------------------------------------------------------- what this machine needs

if [ -z "$mode" ]; then
	case "$(get_value COMPOSE_FILE)" in
	*local*) mode=local ;;
	*) mode=tailscale ;;
	esac
fi

say "Checking this machine"
command -v docker >/dev/null || die "Docker is not installed: https://docs.docker.com/engine/install/"
command -v python3 >/dev/null || die "python3 is not installed."
docker info >/dev/null 2>&1 ||
	die "Cannot talk to Docker. Start it, or add yourself to the docker group (sudo usermod -aG docker \$USER) and log in again."
compose_version="$(docker compose version --short 2>/dev/null)" || die "Docker Compose v2 is not installed."
[ "$(printf '%s\n' 2.24.0 "${compose_version#v}" | sort -V | head -n 1)" = 2.24.0 ] ||
	die "Docker Compose 2.24 or newer is needed; this is $compose_version."
if [ "$mode" = tailscale ] && [ ! -c /dev/net/tun ]; then
	die "/dev/net/tun is missing, which the Tailscale container needs. Try: sudo modprobe tun"
fi

# A new .env means a new database password, which an existing database would reject.
volume="${COMPOSE_PROJECT_NAME:-fbooks}_pgdata"
if [ -z "$(get_value POSTGRES_PASSWORD)" ] && docker volume inspect "$volume" >/dev/null 2>&1; then
	die "The database volume $volume exists but deploy/.env has no password for it. Put your old .env back."
fi

# ---------------------------------------------------------------- deploy/.env: what is known now

say "Writing deploy/.env"
[ -f "$env_file" ] || (umask 077 && cp "$deploy/.env.example" "$env_file")
chmod 600 "$env_file"

# Compose refuses even `logs` and `down` without an address, so hold the place until it is known.
pending=https://pending.invalid
previous_url="$(get_value FBOOKS_BASE_URL)"
[ "$previous_url" != "$pending" ] || previous_url=""
[ -n "$previous_url" ] || set_value FBOOKS_BASE_URL "$pending"
ts_hostname="$(setting TS_HOSTNAME fbooks)"
port="$(setting FBOOKS_PORT 8080)"
[[ "$ts_hostname" =~ ^[A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?$ ]] ||
	die "not a device name (letters, digits and hyphens): $ts_hostname"
[[ "$port" =~ ^[0-9]+$ ]] || die "not a port number: $port"

compose_files="docker-compose.yml:docker-compose.$mode.yml"
set_value COMPOSE_FILE "$compose_files"
set_value TS_HOSTNAME "$ts_hostname"
set_value FBOOKS_PORT "$port"
[ -n "$(get_value POSTGRES_PASSWORD)" ] || set_value POSTGRES_PASSWORD "$(random_hex 24)"
[ -n "$(get_value FBOOKS_SECRET_KEY)" ] || set_value FBOOKS_SECRET_KEY "$(random_hex 48)"

# Compose prefers the shell's environment to .env, so make the two agree.
cd "$deploy"
export COMPOSE_FILE="$compose_files" TS_HOSTNAME="$ts_hostname" FBOOKS_PORT="$port"
unset POSTGRES_PASSWORD FBOOKS_SECRET_KEY

# ---------------------------------------------------------------- the address

# Three lines: the backend state, the login link if any, and this device's full name.
ts_status() {
	docker compose exec -T tailscale tailscale status --json 2>/dev/null | python3 -c '
import json, sys
s = json.load(sys.stdin)
print(s.get("BackendState", ""))
print(s.get("AuthURL", ""))
print((s.get("Self") or {}).get("DNSName", "").rstrip("."))
print("yes" if s.get("CertDomains") else "no")
' 2>/dev/null
}

if [ "$mode" = tailscale ]; then
	say "Starting Tailscale"
	authkey="${TS_AUTHKEY:-}"
	logged_in=""
	if docker volume inspect "${COMPOSE_PROJECT_NAME:-fbooks}_tailscale" >/dev/null 2>&1; then
		logged_in=maybe
	fi
	if [ -z "$authkey" ] && [ -z "$logged_in" ] && [ -t 0 ]; then
		authkey="$(ask TS_AUTHKEY "Tailscale auth key (hidden; press Enter to get a login link instead)" secret)"
	fi
	TS_AUTHKEY="$authkey" FBOOKS_BASE_URL="${previous_url:-$pending}" docker compose up -d tailscale

	shown=""
	dns_name=""
	for _ in $(seq 300); do
		status="$(ts_status)" || status=""
		{
			read -r state || true
			read -r auth_url || true
			read -r dns_name || true
			read -r https_enabled || true
		} <<<"$status"
		[ "${state:-}" = Running ] && break
		if [ -n "${auth_url:-}" ] && [ "$auth_url" != "$shown" ]; then
			printf '\nOpen this link to add the device "%s" to your tailnet:\n\n  %s\n\n' "$ts_hostname" "$auth_url"
			shown="$auth_url"
		fi
		if [ "${state:-}" = NeedsMachineAuth ] && [ "$shown" != approval ]; then
			echo "Approve the device at https://login.tailscale.com/admin/machines"
			shown=approval
		fi
		sleep 2
	done
	[ "${state:-}" = Running ] ||
		die "Tailscale did not connect. See: cd deploy && docker compose logs tailscale"

	# Applies a changed --hostname to a device that was already logged in.
	docker compose exec -T tailscale tailscale set --hostname="$ts_hostname"
	sleep 3
	status="$(ts_status)"
	{
		read -r state
		read -r auth_url
		read -r dns_name
		read -r https_enabled
	} <<<"$status"
	[ -n "$dns_name" ] ||
		die "The device has no tailnet name. Turn on MagicDNS: https://login.tailscale.com/admin/dns"
	[ "$https_enabled" = yes ] ||
		die "HTTPS certificates are off for your tailnet. Turn on 'HTTPS Certificates' at https://login.tailscale.com/admin/dns and run this again."
	base_url="https://$dns_name"
else
	base_url="${FBOOKS_BASE_URL:-$previous_url}"
	[ -n "$base_url" ] || base_url="$(ask FBOOKS_BASE_URL "The https:// address people will open")"
	base_url="${base_url%/}"
	[[ "$base_url" =~ ^https://[A-Za-z0-9.-]+(:[0-9]+)?$ ]] ||
		die "the address must be https://host or https://host:port, with no path: $base_url"
fi
set_value FBOOKS_BASE_URL "$base_url"
echo "Address: $base_url"

# ---------------------------------------------------------------- sign-in and admin

github_id="$(setting FBOOKS_GITHUB_CLIENT_ID)"
github_secret="$(setting FBOOKS_GITHUB_CLIENT_SECRET)"
google_id="$(setting FBOOKS_GOOGLE_CLIENT_ID)"
google_secret="$(setting FBOOKS_GOOGLE_CLIENT_SECRET)"
if ! { [ -n "$google_id" ] && [ -n "$google_secret" ]; }; then
	if [ -z "$github_id" ] || [ -z "$github_secret" ]; then
		cat <<EOF

Members sign in with GitHub. Register an app at https://github.com/settings/developers
(OAuth Apps -> New OAuth App) with these values, then generate a client secret:

  Homepage URL:               $base_url
  Authorization callback URL: $base_url/api/auth/github/callback

EOF
		[ -n "$github_id" ] || github_id="$(ask FBOOKS_GITHUB_CLIENT_ID "GitHub client ID")"
		[ -n "$github_secret" ] || github_secret="$(ask FBOOKS_GITHUB_CLIENT_SECRET "GitHub client secret (hidden)" secret)"
		[ -n "$github_id" ] && [ -n "$github_secret" ] || die "Both the client ID and the secret are needed."
	fi
fi
set_value FBOOKS_GITHUB_CLIENT_ID "$github_id"
set_value FBOOKS_GITHUB_CLIENT_SECRET "$github_secret"
set_value FBOOKS_GOOGLE_CLIENT_ID "$google_id"
set_value FBOOKS_GOOGLE_CLIENT_SECRET "$google_secret"

admins="$(setting FBOOKS_ADMIN_EMAILS)"
if [ -z "$admins" ] || [ "$admins" = "[]" ]; then
	admins="$(ask FBOOKS_ADMIN_EMAILS "Your email (the primary, verified one on GitHub); it becomes the admin")"
fi
# Accept a bare address or a comma-separated list as well as the JSON list the app reads.
admins="$(python3 - "$admins" <<'EOF'
import json, sys

text = sys.argv[1].strip()
try:
    emails = json.loads(text) if text.startswith("[") else text.split(",")
    emails = [e.strip() for e in emails]
    assert emails and all("@" in e and " " not in e for e in emails)
except (ValueError, AssertionError, AttributeError):
    sys.exit(f"setup: not a list of email addresses: {text!r}")
print(json.dumps(emails, separators=(",", ":")))
EOF
)"
set_value FBOOKS_ADMIN_EMAILS "$admins"

export FBOOKS_BASE_URL="$base_url" FBOOKS_ADMIN_EMAILS="$admins"
export FBOOKS_GITHUB_CLIENT_ID="$github_id" FBOOKS_GITHUB_CLIENT_SECRET="$github_secret"
export FBOOKS_GOOGLE_CLIENT_ID="$google_id" FBOOKS_GOOGLE_CLIENT_SECRET="$google_secret"
# The login is saved in the Tailscale volume now; don't leave the key in the container's settings.
unset TS_AUTHKEY

# ---------------------------------------------------------------- containers

say "Building and starting the containers (the first build takes a few minutes)"
docker compose up -d --build --wait --remove-orphans || {
	docker compose logs --tail 40 api >&2 || true
	die "The containers did not come up. See the log above, or: cd deploy && docker compose logs"
}

if [ "$mode" = tailscale ]; then
	served() { docker compose exec -T tailscale tailscale serve status 2>/dev/null | grep -q '127\.0\.0\.1:80'; }
	for _ in $(seq 15); do
		served && break
		sleep 2
	done
	if ! served; then
		docker compose up -d --force-recreate --wait tailscale caddy
		sleep 5
		served || die "Tailscale is not serving fbooks. See: cd deploy && docker compose logs tailscale"
	fi
	# The path `serve` uses: Tailscale's loopback, caddy, then the API.
	docker compose exec -T tailscale wget -qO /dev/null -T 10 http://127.0.0.1/api/healthz ||
		die "Tailscale is up, but fbooks isn't answering inside it. See: cd deploy && docker compose logs caddy api"
fi

say "Done: $base_url"
if [ -n "$previous_url" ] && [ "$previous_url" != "$base_url" ]; then
	echo "The address changed from $previous_url."
	echo "Update the homepage and callback URLs in your sign-in provider's app."
fi
if [ "$mode" = tailscale ]; then
	cat <<EOF
Next, at https://login.tailscale.com/admin/machines, open the menu of "${dns_name%%.*}":
  - Disable key expiry, or the device has to log in again after a while.
  - Share, to let other people in.
The first visit may take a little while: the certificate is fetched then.
EOF
else
	echo "Point your HTTPS proxy at http://127.0.0.1:$port"
fi
cat <<EOF
Sign in with the admin account. To load the example catalog tags:
  cd $deploy && docker compose exec api python -m app.seed
EOF
