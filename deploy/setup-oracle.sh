#!/usr/bin/env bash
# Bootstrap a fresh Ubuntu (22.04/24.04, aarch64 or x86_64) VM to run musisearch.
# Written for Oracle Cloud Always Free Ampere A1, works on any Ubuntu VM.
#
# Safe to re-run: every step checks before changing anything. Re-running also
# pulls the latest code, rebuilds, reinstalls the binaries and restarts the service.
#
# Usage (as the default "ubuntu" user):
#   curl -fsSLO https://raw.githubusercontent.com/aryanjverma/musisearch/main/deploy/setup-oracle.sh
#   sudo API_DOMAIN=musisearch.duckdns.org bash setup-oracle.sh
#
# Optional environment:
#   REPO_URL    git URL to clone   (default: https://github.com/aryanjverma/musisearch.git)
#   BRANCH      branch to build    (default: main)
#   API_DOMAIN  hostname for Caddy (if unset, /etc/caddy/Caddyfile is left alone)
#   SRC_DIR     where to clone     (default: ~$SUDO_USER/musisearch)
set -euo pipefail

REPO_URL="${REPO_URL:-https://github.com/aryanjverma/musisearch.git}"
BRANCH="${BRANCH:-main}"
API_DOMAIN="${API_DOMAIN:-}"
SERVICE_USER=musisearch
APP_DIR=/srv/musisearch
DATA_DIR="$APP_DIR/data"

log() { printf '\n\033[1;34m==> %s\033[0m\n' "$*"; }
die() { printf '\033[1;31merror: %s\033[0m\n' "$*" >&2; exit 1; }

[[ $EUID -eq 0 ]] || die "run with sudo: sudo bash $0"
BUILD_USER="${SUDO_USER:-}"
[[ -n "$BUILD_USER" && "$BUILD_USER" != root ]] || die "run via sudo from a normal user (e.g. ubuntu), not as root directly"
BUILD_HOME="$(getent passwd "$BUILD_USER" | cut -d: -f6)"
SRC_DIR="${SRC_DIR:-$BUILD_HOME/musisearch}"
as_user() { sudo -u "$BUILD_USER" -H bash -c "$1"; }

export DEBIAN_FRONTEND=noninteractive

# --- 1. Packages ---------------------------------------------------------------
log "Installing build dependencies"
# Pre-answer iptables-persistent's "save current rules?" prompts.
echo "iptables-persistent iptables-persistent/autosave_v4 boolean true" | debconf-set-selections
echo "iptables-persistent iptables-persistent/autosave_v6 boolean true" | debconf-set-selections
apt-get update -y
apt-get install -y --no-install-recommends \
  build-essential pkg-config git curl ca-certificates gnupg \
  debian-keyring debian-archive-keyring apt-transport-https \
  iptables-persistent netfilter-persistent

# --- 2. Caddy (official apt repo) ---------------------------------------------
if ! command -v caddy >/dev/null 2>&1; then
  log "Installing Caddy"
  curl -1sLf https://dl.cloudsmith.io/public/caddy/stable/gpg.key \
    | gpg --dearmor --yes -o /usr/share/keyrings/caddy-stable-archive-keyring.gpg
  curl -1sLf https://dl.cloudsmith.io/public/caddy/stable/debian.deb.txt \
    > /etc/apt/sources.list.d/caddy-stable.list
  apt-get update -y
  apt-get install -y caddy
else
  log "Caddy already installed ($(caddy version | head -n1))"
fi

# --- 3. Firewall: open 80/443 in the OS (Oracle images REJECT them by default) -
log "Opening TCP 80/443 in iptables"
open_port() {
  local port=$1
  if iptables -C INPUT -p tcp -m conntrack --ctstate NEW --dport "$port" -j ACCEPT 2>/dev/null; then
    echo "port $port already open"
    return
  fi
  # Insert before Oracle's catch-all REJECT rule; append if there is none.
  local pos
  pos="$(iptables -L INPUT --line-numbers -n | awk '$2 == "REJECT" { print $1; exit }')"
  if [[ -n "$pos" ]]; then
    iptables -I INPUT "$pos" -p tcp -m conntrack --ctstate NEW --dport "$port" -j ACCEPT
  else
    iptables -A INPUT -p tcp -m conntrack --ctstate NEW --dport "$port" -j ACCEPT
  fi
  echo "opened port $port"
}
open_port 80
open_port 443
netfilter-persistent save >/dev/null

# --- 4. Service user and data directory ---------------------------------------
log "Creating user '$SERVICE_USER' and $DATA_DIR"
if ! id "$SERVICE_USER" >/dev/null 2>&1; then
  useradd --system --home-dir "$APP_DIR" --no-create-home --shell /usr/sbin/nologin "$SERVICE_USER"
fi
install -d -m 755 -o "$SERVICE_USER" -g "$SERVICE_USER" "$APP_DIR"
install -d -m 775 -o "$SERVICE_USER" -g "$SERVICE_USER" "$DATA_DIR"
# Let the build user copy data in without sudo.
usermod -aG "$SERVICE_USER" "$BUILD_USER"

# --- 5. Rust toolchain (for the build user) -----------------------------------
if [[ ! -x "$BUILD_HOME/.cargo/bin/cargo" ]]; then
  log "Installing Rust via rustup for $BUILD_USER"
  as_user "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal"
else
  log "Updating Rust toolchain"
  as_user "\$HOME/.cargo/bin/rustup update stable"
fi

# --- 6. Clone / update and build ----------------------------------------------
if [[ -d "$SRC_DIR/.git" ]]; then
  log "Updating $SRC_DIR ($BRANCH)"
  as_user "git -C '$SRC_DIR' fetch --quiet origin '$BRANCH' && git -C '$SRC_DIR' checkout --quiet '$BRANCH' && git -C '$SRC_DIR' pull --ff-only --quiet origin '$BRANCH'"
else
  log "Cloning $REPO_URL ($BRANCH) into $SRC_DIR"
  as_user "git clone --branch '$BRANCH' '$REPO_URL' '$SRC_DIR'"
fi

log "Building release binaries (takes a few minutes the first time)"
as_user "cd '$SRC_DIR/engine' && \$HOME/.cargo/bin/cargo build --release --locked --bins"
install -m 755 "$SRC_DIR/engine/target/release/musisearch-server" /usr/local/bin/musisearch-server
install -m 755 "$SRC_DIR/engine/target/release/musisearch" /usr/local/bin/musisearch

# --- 7. Config + systemd unit -------------------------------------------------
if [[ ! -f /etc/musisearch.env ]]; then
  log "Installing /etc/musisearch.env (edit MUSISEARCH_ALLOWED_ORIGINS!)"
  install -m 640 -o root -g "$SERVICE_USER" "$SRC_DIR/deploy/musisearch.env.example" /etc/musisearch.env
else
  log "/etc/musisearch.env exists, leaving it alone"
fi

log "Installing systemd unit"
install -m 644 "$SRC_DIR/deploy/musisearch.service" /etc/systemd/system/musisearch.service
systemctl daemon-reload
systemctl enable musisearch >/dev/null 2>&1

if [[ -n "$API_DOMAIN" ]]; then
  if ! grep -q "^$API_DOMAIN " /etc/caddy/Caddyfile 2>/dev/null; then
    log "Writing /etc/caddy/Caddyfile for $API_DOMAIN"
    [[ -f /etc/caddy/Caddyfile ]] && cp /etc/caddy/Caddyfile "/etc/caddy/Caddyfile.bak.$(date +%s)"
    sed "s/^api\.example\.com /$API_DOMAIN /" "$SRC_DIR/deploy/Caddyfile" > /etc/caddy/Caddyfile
  fi
  caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile >/dev/null
  systemctl reload-or-restart caddy
else
  log "API_DOMAIN not set; configure /etc/caddy/Caddyfile yourself (see deploy/Caddyfile)"
fi

# --- 8. Start (only once data is in place) ------------------------------------
# shellcheck disable=SC1091
CORPUS="$(. /etc/musisearch.env && echo "${MUSISEARCH_CORPUS:-}")"
if [[ -n "$CORPUS" && -d "$CORPUS" ]]; then
  log "Restarting musisearch"
  systemctl restart musisearch
  echo "follow startup with: journalctl -u musisearch -f"
else
  log "No corpus at '${CORPUS:-<unset>}' yet; put data in $DATA_DIR (docs/DEPLOY.md step 1), then:"
  echo "  sudo systemctl start musisearch"
fi

log "Done"
echo "Remember: also open TCP 80/443 in the OCI subnet security list (cloud console)."
