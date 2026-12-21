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
  --local                  only on this computer, at 127.0.0.1

Options (each can also be given as the environment variable in brackets):
  --device-name NAME       Tailscale device name, default fbooks   [FBOOKS_TAILSCALE_DEVICE_NAME]
  --owner-email EMAIL      your email at GitHub or Google          [FBOOKS_OWNER_EMAILS]
  --github-client-id ID    from your GitHub OAuth app              [FBOOKS_GITHUB_OAUTH_CLIENT_ID]
  --google-client-id ID    from your Google OAuth client           [FBOOKS_GOOGLE_OAUTH_CLIENT_ID]
  --port NUMBER            --local only: port, default 8080        [FBOOKS_LOCAL_PORT]
  --url https://...        --local only, behind an HTTPS proxy of your own: the address people
                           open. Default http://localhost:<port>   [FBOOKS_PUBLIC_URL]
  -h, --help               this text

Secrets are asked for (hidden), or read from the environment. They are not options, so that they
don't end up in your shell history:
  FBOOKS_GITHUB_OAUTH_CLIENT_SECRET   from your GitHub OAuth app
  FBOOKS_GOOGLE_OAUTH_CLIENT_SECRET   from your Google OAuth client
  FBOOKS_TAILSCALE_AUTH_KEY           first login only. Without one you get a link. Not saved.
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
	--device-name | --owner-email | --github-client-id | --google-client-id | --url | --port)
		[ $# -ge 2 ] && [ -n "$2" ] || die "$1 needs a value"
		case "$1" in
		--device-name) export FBOOKS_TAILSCALE_DEVICE_NAME="$2" ;;
		--owner-email) export FBOOKS_OWNER_EMAILS="$2" ;;
		--github-client-id) export FBOOKS_GITHUB_OAUTH_CLIENT_ID="$2" ;;
		--google-client-id) export FBOOKS_GOOGLE_OAUTH_CLIENT_ID="$2" ;;
		--url) export FBOOKS_PUBLIC_URL="$2" ;;
		--port) export FBOOKS_LOCAL_PORT="$2" ;;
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

previous_mode=""
case "$(get_value COMPOSE_FILE)" in
*local*) previous_mode=local ;;
*tailscale*) previous_mode=tailscale ;;
esac
[ -n "$mode" ] || mode="${previous_mode:-tailscale}"

say "Checking this machine"
command -v docker >/dev/null || die "Docker is not installed: https://docs.docker.com/engine/install/"
docker info >/dev/null 2>&1 ||
	die "Cannot talk to Docker. Start it, or add yourself to the docker group (sudo usermod -aG docker \$USER) and log in again."
compose_version="$(docker compose version --short 2>/dev/null)" || die "Docker Compose v2 is not installed."
[ "$(printf '%s\n' 2.24.0 "${compose_version#v}" | sort -V | head -n 1)" = 2.24.0 ] ||
	die "Docker Compose 2.24 or newer is needed; this is $compose_version."
if [ "$mode" = tailscale ] && [ ! -c /dev/net/tun ]; then
	die "/dev/net/tun is missing, which the Tailscale container needs. Try: sudo modprobe tun"
fi

if [ -n "$(get_value FBOOKS_SECRET_KEY)$(get_value POSTGRES_PASSWORD)" ]; then
	die "deploy/.env was written for the old fbooks, whose settings have other names. Move it aside
(keep it: your GitHub client ID and secret in it still work) and run this again."
fi

# A new .env means a new database password, which an existing database would reject.
volume="${COMPOSE_PROJECT_NAME:-fbooks}_pgdata"
if [ -z "$(get_value FBOOKS_DATABASE_PASSWORD)" ] && docker volume inspect "$volume" >/dev/null 2>&1; then
	die "The database volume $volume exists but deploy/.env has no password for it. Put your old .env back."
fi

# ---------------------------------------------------------------- deploy/.env: what is known now

say "Writing deploy/.env"
[ -f "$env_file" ] || (umask 077 && cp "$deploy/.env.example" "$env_file")
chmod 600 "$env_file"

# Compose refuses even `logs` and `down` without an address, so hold the place until it is known.
pending=https://pending.invalid
given_url="${FBOOKS_PUBLIC_URL:-}"
previous_url="$(get_value FBOOKS_PUBLIC_URL)"
[ "$previous_url" != "$pending" ] || previous_url=""
[ -n "$previous_url" ] || set_value FBOOKS_PUBLIC_URL "$pending"
device_name="$(setting FBOOKS_TAILSCALE_DEVICE_NAME fbooks)"
port="$(setting FBOOKS_LOCAL_PORT 8080)"
[[ "$device_name" =~ ^[A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?$ ]] ||
	die "not a device name (letters, digits and hyphens): $device_name"
[[ "$port" =~ ^[0-9]+$ ]] || die "not a port number: $port"

compose_files="docker-compose.yml:docker-compose.$mode.yml"
set_value COMPOSE_FILE "$compose_files"
set_value FBOOKS_TAILSCALE_DEVICE_NAME "$device_name"
set_value FBOOKS_LOCAL_PORT "$port"
[ -n "$(get_value FBOOKS_DATABASE_PASSWORD)" ] || set_value FBOOKS_DATABASE_PASSWORD "$(random_hex 24)"
[ -n "$(get_value FBOOKS_SIGN_IN_COOKIE_SECRET)" ] || set_value FBOOKS_SIGN_IN_COOKIE_SECRET "$(random_hex 48)"

# Compose prefers the shell's environment to .env, so make the two agree.
cd "$deploy"
authkey="${FBOOKS_TAILSCALE_AUTH_KEY:-}"
export COMPOSE_FILE="$compose_files" FBOOKS_TAILSCALE_DEVICE_NAME="$device_name" FBOOKS_LOCAL_PORT="$port"
unset FBOOKS_DATABASE_PASSWORD FBOOKS_SIGN_IN_COOKIE_SECRET FBOOKS_PUBLIC_URL FBOOKS_TAILSCALE_AUTH_KEY

# ---------------------------------------------------------------- the address

# One text value out of the JSON that `tailscale status --json` prints, one field to a line. The
# first match is this device's own, which comes before any other's.
json_text() { sed -n "s/^ *\"$1\": \"\([^\"]*\)\".*/\1/p" | head -n 1; }

# Sets state, auth_url, dns_name and https_enabled.
read_tailscale_status() {
	local status
	status="$(docker compose exec -T tailscale tailscale status --json --peers=false 2>/dev/null)" || status=""
	state="$(json_text BackendState <<<"$status")"
	auth_url="$(json_text AuthURL <<<"$status")"
	dns_name="$(json_text DNSName <<<"$status")"
	dns_name="${dns_name%.}"
	https_enabled=no
	! grep -q '"CertDomains": \[' <<<"$status" || https_enabled=yes
}

if [ "$mode" = tailscale ]; then
	say "Starting Tailscale"
	logged_in=""
	if docker volume inspect "${COMPOSE_PROJECT_NAME:-fbooks}_tailscale" >/dev/null 2>&1; then
		logged_in=maybe
	fi
	if [ -z "$authkey" ] && [ -z "$logged_in" ] && [ -t 0 ]; then
		authkey="$(ask FBOOKS_TAILSCALE_AUTH_KEY "Tailscale auth key (hidden; press Enter to get a login link instead)" secret)"
	fi
	FBOOKS_TAILSCALE_AUTH_KEY="$authkey" docker compose up -d tailscale

	shown=""
	state="" auth_url="" dns_name="" https_enabled=no
	for _ in $(seq 300); do
		read_tailscale_status
		[ "$state" = Running ] && break
		if [ -n "$auth_url" ] && [ "$auth_url" != "$shown" ]; then
			printf '\nOpen this link to add the device "%s" to your tailnet:\n\n  %s\n\n' "$device_name" "$auth_url"
			shown="$auth_url"
		fi
		if [ "$state" = NeedsMachineAuth ] && [ "$shown" != approval ]; then
			echo "Approve the device at https://login.tailscale.com/admin/machines"
			shown=approval
		fi
		sleep 2
	done
	[ "$state" = Running ] ||
		die "Tailscale did not connect. See: cd deploy && docker compose logs tailscale"

	# Applies a changed --device-name to a device that was already logged in.
	docker compose exec -T tailscale tailscale set --hostname="$device_name"
	sleep 3
	read_tailscale_status
	[ -n "$dns_name" ] ||
		die "The device has no tailnet name. Turn on MagicDNS: https://login.tailscale.com/admin/dns"
	[ "$https_enabled" = yes ] ||
		die "HTTPS certificates are off for your tailnet. Turn on 'HTTPS Certificates' at https://login.tailscale.com/admin/dns and run this again."
	public_url="https://$dns_name"
else
	public_url="$given_url"
	if [ -z "$public_url" ] && [ "$previous_mode" = local ]; then
		public_url="$previous_url"
	fi
	# The address this script made up follows --port.
	if [ -z "$given_url" ] && { [ -z "$public_url" ] || [[ "$public_url" =~ ^http://localhost(:[0-9]+)?$ ]]; }; then
		public_url="http://localhost:$port"
	fi
	public_url="${public_url%/}"
	[[ "$public_url" =~ ^https://[A-Za-z0-9.-]+(:[0-9]+)?$ || "$public_url" =~ ^http://(localhost|127\.0\.0\.1)(:[0-9]+)?$ ]] ||
		die "the address must be https://host, or http://localhost, with no path: $public_url"
fi
set_value FBOOKS_PUBLIC_URL "$public_url"
echo "Address: $public_url"

# ---------------------------------------------------------------- sign-in and owner

github_id="$(setting FBOOKS_GITHUB_OAUTH_CLIENT_ID)"
github_secret="$(setting FBOOKS_GITHUB_OAUTH_CLIENT_SECRET)"
google_id="$(setting FBOOKS_GOOGLE_OAUTH_CLIENT_ID)"
google_secret="$(setting FBOOKS_GOOGLE_OAUTH_CLIENT_SECRET)"
if [ -n "$google_id" ] && [ -z "$google_secret" ]; then
	google_secret="$(ask FBOOKS_GOOGLE_OAUTH_CLIENT_SECRET "Google client secret (hidden)" secret)"
	[ -n "$google_secret" ] || die "The Google client secret is needed."
fi
[ -n "$google_id" ] || [ -z "$google_secret" ] || die "FBOOKS_GOOGLE_OAUTH_CLIENT_ID is not set."
# GitHub is asked for unless Google alone is set up.
if [ -z "$google_id" ] || [ -n "$github_id$github_secret" ]; then
	if [ -z "$github_id" ] || [ -z "$github_secret" ]; then
		cat <<EOF

Members sign in with GitHub. Register an app at https://github.com/settings/developers
(OAuth Apps -> New OAuth App) with these values, then generate a client secret:

  Homepage URL:               $public_url
  Authorization callback URL: $public_url/api/auth/github/callback

EOF
		[ -n "$github_id" ] || github_id="$(ask FBOOKS_GITHUB_OAUTH_CLIENT_ID "GitHub client ID")"
		[ -n "$github_secret" ] || github_secret="$(ask FBOOKS_GITHUB_OAUTH_CLIENT_SECRET "GitHub client secret (hidden)" secret)"
		[ -n "$github_id" ] && [ -n "$github_secret" ] || die "Both the client ID and the secret are needed."
	fi
fi
set_value FBOOKS_GITHUB_OAUTH_CLIENT_ID "$github_id"
set_value FBOOKS_GITHUB_OAUTH_CLIENT_SECRET "$github_secret"
set_value FBOOKS_GOOGLE_OAUTH_CLIENT_ID "$google_id"
set_value FBOOKS_GOOGLE_OAUTH_CLIENT_SECRET "$google_secret"

owners="$(setting FBOOKS_OWNER_EMAILS)"
if [ -z "$owners" ]; then
	owners="$(ask FBOOKS_OWNER_EMAILS "Your email (the primary, verified one on GitHub); it makes you the owner")"
fi
owners="${owners//[[:space:]]/}"
one_email='[^@,]+@[^@,]+'
[[ "$owners" =~ ^$one_email(,$one_email)*$ ]] || die "not an email address, or a comma-separated list of them: $owners"
set_value FBOOKS_OWNER_EMAILS "$owners"

export FBOOKS_PUBLIC_URL="$public_url" FBOOKS_OWNER_EMAILS="$owners"
export FBOOKS_GITHUB_OAUTH_CLIENT_ID="$github_id" FBOOKS_GITHUB_OAUTH_CLIENT_SECRET="$github_secret"
export FBOOKS_GOOGLE_OAUTH_CLIENT_ID="$google_id" FBOOKS_GOOGLE_OAUTH_CLIENT_SECRET="$google_secret"

# ---------------------------------------------------------------- containers

say "Building and starting the containers (the first build takes several minutes)"
docker compose up -d --build --wait --remove-orphans || {
	docker compose logs --tail 40 api >&2 || true
	die "The containers did not come up. See the log above, or: cd deploy && docker compose logs"
}

# The starting catalog tags, only while there are none: an admin's deletions are not undone.
tags="$(docker compose exec -T db psql -U fbooks -d fbooks -tAc 'SELECT count(*) FROM tags WHERE owner_id IS NULL')"
if [ "$tags" = 0 ]; then
	docker compose exec -T api fbooks seed
fi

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
fi
# The path a visitor takes inside Docker: caddy, then the server. In Tailscale mode caddy shares
# the Tailscale container's network, so this is also the path `serve` uses.
answered=""
for _ in $(seq 15); do
	if docker compose exec -T caddy wget -qO /dev/null -T 10 http://127.0.0.1/api/healthz 2>/dev/null; then
		answered=yes
		break
	fi
	sleep 2
done
[ -n "$answered" ] || die "fbooks isn't answering. See: cd deploy && docker compose logs caddy api"

say "Done: $public_url"
if [ -n "$previous_url" ] && [ "$previous_url" != "$public_url" ]; then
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
elif [[ "$public_url" == https://* ]]; then
	echo "Point your HTTPS proxy at http://127.0.0.1:$port"
else
	echo "Open it in a browser on this computer."
fi
echo "Sign in with the owner's account. Then set up nightly backups: see Backups in README.md."
