#!/bin/sh
# BinDock installer — READ CAREFULLY BEFORE RUNNING. This script does NOT run itself in the MVP.
# It: creates the bindock user, /var/lib/bindock, installs the binary + 2 systemd units.
# Does not touch any other app/service on the machine.
set -eu

BIN_SRC=${1:-./bindock}
[ -f "$BIN_SRC" ] || { echo "binary not found: $BIN_SRC"; exit 1; }
[ "$(id -u)" = "0" ] || { echo "must be run as root (sudo)"; exit 1; }

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
UNIT_AGENT="$SCRIPT_DIR/deploy/bindock-agent.service"
UNIT_PANEL="$SCRIPT_DIR/deploy/bindock-panel.service"
[ -f "$UNIT_AGENT" ] || UNIT_AGENT="$SCRIPT_DIR/bindock-agent.service"
[ -f "$UNIT_PANEL" ] || UNIT_PANEL="$SCRIPT_DIR/bindock-panel.service"
[ -f "$UNIT_AGENT" ] && [ -f "$UNIT_PANEL" ] || { echo "bindock-*.service unit files not found"; exit 1; }

id bindock >/dev/null 2>&1 || useradd --system --user-group --home-dir /var/lib/bindock --shell /usr/sbin/nologin bindock
BINDOCK_GROUP=$(id -gn bindock)
mkdir -p /var/lib/bindock/apps /var/lib/bindock/staging
chown -R bindock:"$BINDOCK_GROUP" /var/lib/bindock
# home/apps only allow traversal so app users can read binaries; they cannot list them.
chmod 711 /var/lib/bindock /var/lib/bindock/apps
chmod 700 /var/lib/bindock/staging

install -m 0755 "$BIN_SRC" /usr/local/bin/bindock
install -m 0644 "$UNIT_AGENT" /etc/systemd/system/bindock-agent.service
install -m 0644 "$UNIT_PANEL" /etc/systemd/system/bindock-panel.service

# Initialize master key + admin token (printed once, stored 0600)
umask 077
if command -v sudo >/dev/null 2>&1; then
  sudo -u bindock /usr/local/bin/bindock init --home /var/lib/bindock
else
  su -s /bin/sh bindock -c "/usr/local/bin/bindock init --home /var/lib/bindock"
fi

systemctl daemon-reload
systemctl enable --now bindock-agent.service bindock-panel.service
echo "Panel: http://127.0.0.1:10099 (expose it through Caddy, see deploy/Caddyfile.example)"
