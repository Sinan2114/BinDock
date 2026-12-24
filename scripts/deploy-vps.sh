#!/bin/sh
# Deploy BinDock to a VPS over SSH. By default ONLY prints the plan (dry-run).
# To actually run it you must pass --apply and review it yourself.
set -eu
HOST=${BINDOCK_VPS:-}
DRY=1
[ "${1:-}" = "--apply" ] && DRY=0
[ -n "$HOST" ] || { echo "set BINDOCK_VPS=user@host"; exit 1; }
cd "$(dirname "$0")/.."

run() { echo "+ $*"; [ "$DRY" = "1" ] || "$@"; }

echo "== BinDock deploy plan -> $HOST (dry-run=$DRY) =="
run scp target/release/bindock "$HOST:/tmp/bindock.new"
run scp deploy/bindock-agent.service deploy/bindock-panel.service deploy/install.sh "$HOST:/tmp/"
run ssh "$HOST" "mkdir -p /tmp/bindock-deploy && mv /tmp/bindock.new /tmp/bindock-deploy/bindock && mv /tmp/bindock-agent.service /tmp/bindock-panel.service /tmp/install.sh /tmp/bindock-deploy/ && chmod 700 /tmp/bindock-deploy && ls -la /tmp/bindock-deploy"
echo "Remaining manual steps on the VPS (review install.sh first):"
echo "  cd /tmp/bindock-deploy && sudo sh install.sh ./bindock"
echo "Note: install.sh creates user bindock, /var/lib/bindock (711), apps (711), staging (700),"
echo "and 2 bindock-* units; it does not modify existing services/ports. Panel binds 127.0.0.1:10099."
echo "The agent creates system users app-<name> and chowns DATA_DIR when deploying/systemd starts."
