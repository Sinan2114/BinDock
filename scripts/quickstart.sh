#!/bin/sh
# One-command local BinDock demo (process backend, no root/systemd required).
# Usage: ./scripts/quickstart.sh
# Requires: built binary at ./target/release/bindock (or set BINDOCK_BIN), curl.
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
BIN=${BINDOCK_BIN:-$ROOT/target/release/bindock}
PANEL_PORT=${BINDOCK_QUICKSTART_PORT:-10099}
PANEL="http://127.0.0.1:$PANEL_PORT"

if [ ! -x "$BIN" ]; then
  echo "BinDock binary not found at $BIN" >&2
  echo "Build it first: cargo build --release" >&2
  echo "or set BINDOCK_BIN=/path/to/bindock" >&2
  exit 1
fi
if ! command -v curl >/dev/null 2>&1; then
  echo "curl is required for the quickstart script" >&2
  exit 1
fi

HOME_DIR=$(mktemp -d "${TMPDIR:-/tmp}/bindock-quickstart.XXXXXX")
AGENT_PID=""
PANEL_PID=""
TOKEN=""

CLEANED=0
cleanup() {
  [ "$CLEANED" = "1" ] && return
  CLEANED=1
  if [ -n "$TOKEN" ]; then
    curl -sf -X POST "$PANEL/api/apps/quickstart-demo/stop" \
      -H "Authorization: Bearer $TOKEN" >/dev/null 2>&1 || true
  fi
  if [ -n "$PANEL_PID" ]; then kill "$PANEL_PID" 2>/dev/null || true; fi
  if [ -n "$AGENT_PID" ]; then kill "$AGENT_PID" 2>/dev/null || true; fi
  wait 2>/dev/null || true
  echo ""
  echo "Stopped quickstart demo. Data/logs were in: $HOME_DIR"
}
trap cleanup EXIT INT TERM

"$BIN" init --home "$HOME_DIR" >/dev/null
TOKEN=$(cat "$HOME_DIR/admin-token.txt")

"$BIN" agent --home "$HOME_DIR" --backend process >"$HOME_DIR/agent.log" 2>&1 &
AGENT_PID=$!
"$BIN" panel --home "$HOME_DIR" --listen "127.0.0.1:$PANEL_PORT" >"$HOME_DIR/panel.log" 2>&1 &
PANEL_PID=$!

i=0
while ! curl -sf "$PANEL/healthz" >/dev/null 2>&1; do
  i=$((i + 1))
  if [ "$i" -ge 50 ]; then
    echo "Panel did not start. Logs:" >&2
    cat "$HOME_DIR/panel.log" >&2 || true
    exit 1
  fi
  sleep 0.2
done

DECLARE=$(curl -sf -X POST "$PANEL/api/apps" \
  -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"name":"quickstart-demo","memory_mb":64,"cpu_percent":25,"args":["demo-app"]}')
APP_PORT=$(printf '%s' "$DECLARE" | python3 -c 'import sys,json;print(json.load(sys.stdin)["app"]["port"])' 2>/dev/null || true)
if [ -z "$APP_PORT" ]; then
  APP_PORT=$(printf '%s' "$DECLARE" | sed -n 's/.*"port":\([0-9][0-9]*\).*/\1/p' | head -1)
fi
if [ -z "$APP_PORT" ]; then
  echo "Could not allocate app port: $DECLARE" >&2
  exit 1
fi

DEPLOY=$(curl -sf -X POST "$PANEL/api/apps/quickstart-demo/deploy?version=v0.1.0-quickstart" \
  -H "Authorization: Bearer $TOKEN" \
  --data-binary @"$BIN")
case "$DEPLOY" in
  *'"healthy":true'*) : ;;
  *)
    echo "Deploy failed: $DEPLOY" >&2
    exit 1
    ;;
esac

HEALTH=$(curl -sf "http://127.0.0.1:$APP_PORT/health" || true)
echo "BinDock quickstart is running (process backend)."
echo ""
echo "  Panel:       $PANEL"
echo "  Admin token: $TOKEN"
echo "  Demo app:    http://127.0.0.1:$APP_PORT/health"
echo "  Health:      $HEALTH"
echo "  Home:        $HOME_DIR"
echo ""
echo "Press Ctrl-C to stop and clean up."
wait "$PANEL_PID"
