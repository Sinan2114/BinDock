#!/bin/sh
# End-to-end systemd backend validation on a DISPOSABLE root systemd host.
# WARNING: creates a temporary bindock-validate user, a systemd unit
# bindock-validate-demo.service, app user app-validate-demo, and temp home.
# Never run on a shared production host.
# Usage: sudo ./scripts/validate-systemd.sh ./target/release/bindock
set -eu

BIN=${1:-./target/release/bindock}
PANEL_PORT=${BINDOCK_VALIDATE_PANEL_PORT:-18099}
APP_NAME="validate-demo"
UNIT_NAME="bindock-${APP_NAME}.service"

[ "$(id -u)" = "0" ] || { echo "must be run as root on a disposable systemd host" >&2; exit 1; }
[ -x "$BIN" ] || { echo "binary not found/executable: $BIN" >&2; exit 1; }
[ -d /run/systemd/system ] || { echo "systemd is not the running init" >&2; exit 1; }
command -v systemctl >/dev/null 2>&1 || { echo "systemctl not found" >&2; exit 1; }
command -v curl >/dev/null 2>&1 || { echo "curl not found" >&2; exit 1; }

BIN=$(readlink -f "$BIN")
HOME_DIR=$(mktemp -d /var/lib/bindock-validate.XXXXXX)
PANEL_USER="bindock-validate"
PANEL="http://127.0.0.1:$PANEL_PORT"
AGENT_PID=""
PANEL_PID=""
TOKEN=""

cleanup() {
  if [ -n "$TOKEN" ]; then
    curl -sf -X DELETE "$PANEL/api/apps/$APP_NAME" \
      -H "Authorization: Bearer $TOKEN" >/dev/null 2>&1 || true
  fi
  [ -n "$PANEL_PID" ] && kill "$PANEL_PID" 2>/dev/null || true
  [ -n "$AGENT_PID" ] && kill "$AGENT_PID" 2>/dev/null || true
  wait 2>/dev/null || true
  systemctl disable --now "$UNIT_NAME" >/dev/null 2>&1 || true
  rm -f "/etc/systemd/system/$UNIT_NAME" 2>/dev/null || true
  systemctl daemon-reload >/dev/null 2>&1 || true
  rm -rf "$HOME_DIR"
  userdel "app-$APP_NAME" >/dev/null 2>&1 || true
  groupdel "app-$APP_NAME" >/dev/null 2>&1 || true
  userdel "$PANEL_USER" >/dev/null 2>&1 || true
  groupdel "$PANEL_USER" >/dev/null 2>&1 || true
}
trap cleanup EXIT INT TERM

id "$PANEL_USER" >/dev/null 2>&1 || \
  useradd --system --user-group --home-dir "$HOME_DIR" --shell /usr/sbin/nologin "$PANEL_USER"
PANEL_GROUP=$(id -gn "$PANEL_USER")
chown "$PANEL_USER:$PANEL_GROUP" "$HOME_DIR"
chmod 711 "$HOME_DIR"

runuser -u "$PANEL_USER" -- "$BIN" init --home "$HOME_DIR" >"$HOME_DIR/init.log"
TOKEN=$(cat "$HOME_DIR/admin-token.txt")
mkdir -p "$HOME_DIR/staging" "$HOME_DIR/apps"
chown -R "$PANEL_USER:$PANEL_GROUP" "$HOME_DIR/staging" "$HOME_DIR/apps"
chmod 700 "$HOME_DIR/staging"
chmod 711 "$HOME_DIR/apps"

BINDOCK_SOCKET_USER="$PANEL_USER" BINDOCK_SOCKET_GROUP="$PANEL_GROUP" \
  "$BIN" agent --home "$HOME_DIR" --backend systemd --unit-dir /etc/systemd/system \
  >"$HOME_DIR/agent.log" 2>&1 &
AGENT_PID=$!

i=0
while [ ! -S "$HOME_DIR/agent.sock" ]; do
  i=$((i + 1))
  [ "$i" -ge 50 ] && { echo "agent socket did not appear" >&2; cat "$HOME_DIR/agent.log" >&2 || true; exit 1; }
  sleep 0.2
done

runuser -u "$PANEL_USER" -- "$BIN" panel --home "$HOME_DIR" \
  --listen "127.0.0.1:$PANEL_PORT" >"$HOME_DIR/panel.log" 2>&1 &
PANEL_PID=$!

i=0
while ! curl -sf "$PANEL/healthz" >/dev/null 2>&1; do
  i=$((i + 1))
  [ "$i" -ge 50 ] && { echo "panel did not start" >&2; cat "$HOME_DIR/panel.log" >&2 || true; exit 1; }
  sleep 0.2
done

DECLARE=$(curl -sf -X POST "$PANEL/api/apps" \
  -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
  -d "{\"name\":\"$APP_NAME\",\"memory_mb\":64,\"cpu_percent\":25,\"args\":[\"demo-app\"]}")
APP_PORT=$(printf '%s' "$DECLARE" | python3 -c 'import sys,json;print(json.load(sys.stdin)["app"]["port"])')

DEPLOY=$(curl -sf -X POST "$PANEL/api/apps/$APP_NAME/deploy?version=v0.1.0-validate" \
  -H "Authorization: Bearer $TOKEN" --data-binary @"$BIN")
case "$DEPLOY" in
  *'"healthy":true'*) echo "PASS deploy healthy" ;;
  *) echo "FAIL deploy: $DEPLOY" >&2; exit 1 ;;
esac

sleep 0.5
systemctl is-active --quiet "$UNIT_NAME" || { echo "FAIL unit not active" >&2; journalctl -u "$UNIT_NAME" -n 50 --no-pager >&2 || true; exit 1; }
echo "PASS systemctl is-active $UNIT_NAME"

UNIT_USER=$(systemctl show -p User --value "$UNIT_NAME")
[ "$UNIT_USER" = "app-$APP_NAME" ] || { echo "FAIL unit User=$UNIT_USER" >&2; exit 1; }
echo "PASS unit runs as app-$APP_NAME"

curl -sf "http://127.0.0.1:$APP_PORT/health" >/dev/null || { echo "FAIL health endpoint" >&2; exit 1; }
echo "PASS health endpoint on port $APP_PORT"

curl -sf -X POST "$PANEL/api/apps/$APP_NAME/stop" -H "Authorization: Bearer $TOKEN" >/dev/null
sleep 0.3
! systemctl is-active --quiet "$UNIT_NAME" || { echo "FAIL stop" >&2; exit 1; }
echo "PASS stop"

curl -sf -X POST "$PANEL/api/apps/$APP_NAME/start" -H "Authorization: Bearer $TOKEN" >/dev/null
curl -sf "http://127.0.0.1:$APP_PORT/health" >/dev/null || { echo "FAIL start health" >&2; exit 1; }
echo "PASS start"

echo "SYSTEMD VALIDATION OK (home=$HOME_DIR, unit=$UNIT_NAME, port=$APP_PORT)"
