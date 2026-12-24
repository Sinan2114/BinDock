#!/bin/sh
# BinDock smoke test: agent (process backend) + panel in a temp home,
# deploy the Rust template app, exercise auth/tokens/rollback/MCP.
set -eu
cd "$(dirname "$0")/.."
ROOT=$(pwd)
if [ -d "$HOME/workspace/tools/cargo" ]; then
  export RUSTUP_HOME="$HOME/workspace/tools/rustup"
  export CARGO_HOME="$HOME/workspace/tools/cargo"
  export PATH="$HOME/workspace/tools/cargo/bin:$PATH"
fi

echo "== build bindock + rust template =="
cargo build --release --offline 2>&1 | tail -1
(cd templates/rust-app && cargo build --release --offline 2>&1 | tail -1)
BIN="$ROOT/target/release/bindock"
TEMPLATE_BIN="$ROOT/templates/rust-app/target/release/my-app"

TMP=$(mktemp -d /tmp/bindock-smoke.XXXXXX)
PANEL_PORT=18099
PANEL="http://127.0.0.1:$PANEL_PORT"
cleanup() {
  kill $PANEL_PID $AGENT_PID 2>/dev/null || true
  sleep 1
  pkill -f "$TMP/apps" 2>/dev/null || true
  rm -rf "$TMP"
}
trap cleanup EXIT

pass() { echo "PASS: $1"; }
fail() { echo "FAIL: $1"; exit 1; }
contains() { case "$1" in *"$2"*) ;; *) fail "$3 (got: $1)";; esac; }
jget() { python3 -c "import sys,json;print(json.load(sys.stdin)$1)"; }

echo "== init + start agent/panel (home=$TMP) =="
"$BIN" init --home "$TMP" >/dev/null
TOKEN=$(cat "$TMP/admin-token.txt")
"$BIN" agent --home "$TMP" --backend process >"$TMP/agent.log" 2>&1 &
AGENT_PID=$!
"$BIN" panel --home "$TMP" --listen "127.0.0.1:$PANEL_PORT" >"$TMP/panel.log" 2>&1 &
PANEL_PID=$!
for i in $(seq 1 50); do curl -sf "$PANEL/healthz" >/dev/null && break || sleep 0.2; done
curl -sf "$PANEL/healthz" >/dev/null || { cat "$TMP/panel.log"; fail "panel did not start"; }
pass "panel up"

AUTH="Authorization: Bearer $TOKEN"
CODE=$(curl -s -o /dev/null -w '%{http_code}' "$PANEL/api/apps")
[ "$CODE" = "401" ] || fail "unauthenticated /api/apps should be 401, got $CODE"
pass "unauthenticated API = 401"

echo "== import template manifest + deploy template binary =="
IMPORT=$(curl -sf -X POST "$PANEL/api/apps/import" -H "$AUTH" \
  -H "Content-Type: text/plain" --data-binary @templates/rust-app/bindock.toml)
contains "$IMPORT" '"created":true' "import creates app"
APP_PORT=$(echo "$IMPORT" | jget "['app']['port']")
echo "app port: $APP_PORT"
DEPLOY=$(curl -sf -X POST "$PANEL/api/apps/my-app/deploy?version=v1.0.0" \
  -H "$AUTH" --data-binary @"$TEMPLATE_BIN")
contains "$DEPLOY" '"healthy":true' "deploy v1.0.0 healthy"
HEALTH=$(curl -sf "http://127.0.0.1:$APP_PORT/health")
contains "$HEALTH" '"app":"my-app"' "template app /health"
contains "$HEALTH" '"version":"v1.0.0"' "template app version env"
pass "template app deployed and healthy on port $APP_PORT"

echo "== env secret masking =="
curl -sf -X PUT "$PANEL/api/apps/my-app/env" -H "$AUTH" -H "Content-Type: application/json" \
  -d '{"vars":[{"key":"MY_SECRET","value":"shhh-do-not-leak","secret":true}]}' >/dev/null
ENVOUT=$(curl -sf "$PANEL/api/apps/my-app/env" -H "$AUTH")
contains "$ENVOUT" '"value":"***"' "secret masked in API"
case "$ENVOUT" in *shhh*) fail "secret leaked in env API";; esac
pass "secret env encrypted + masked"

echo "== app access token + /auth/verify =="
TOKRESP=$(curl -sf -X POST "$PANEL/api/tokens" -H "$AUTH" -H "Content-Type: application/json" \
  -d '{"name":"gateway","kind":"app","app_name":"my-app"}')
APP_TOKEN=$(echo "$TOKRESP" | jget "['token']")
CODE=$(curl -s -o /dev/null -w '%{http_code}' "$PANEL/auth/verify" \
  -H "X-Bindock-App: my-app" -H "Authorization: Bearer $APP_TOKEN")
[ "$CODE" = "200" ] || fail "auth/verify good token should be 200, got $CODE"
CODE=$(curl -s -o /dev/null -w '%{http_code}' "$PANEL/auth/verify" \
  -H "X-Bindock-App: my-app" -H "Authorization: Bearer bd_app_wrong")
[ "$CODE" = "401" ] || fail "auth/verify bad token should be 401, got $CODE"
CODE=$(curl -s -o /dev/null -w '%{http_code}' "$PANEL/auth/verify" \
  -H "X-Bindock-App: other-app" -H "Authorization: Bearer $APP_TOKEN")
[ "$CODE" = "401" ] || fail "auth/verify wrong app should be 401, got $CODE"
pass "/auth/verify good=200 bad=401 wrong-app=401"

echo "== scoped API token (read cannot deploy/start) =="
READRESP=$(curl -sf -X POST "$PANEL/api/tokens" -H "$AUTH" -H "Content-Type: application/json" \
  -d '{"name":"reader","kind":"api","scope":"read"}')
READ_TOKEN=$(echo "$READRESP" | jget "['token']")
curl -sf "$PANEL/api/apps" -H "Authorization: Bearer $READ_TOKEN" >/dev/null \
  || fail "read token should list apps"
CODE=$(curl -s -o /dev/null -w '%{http_code}' -X POST "$PANEL/api/apps/my-app/restart" \
  -H "Authorization: Bearer $READ_TOKEN")
[ "$CODE" = "403" ] || fail "read token restart should be 403, got $CODE"
pass "scope enforcement read<deploy"

echo "== bad release auto-rollback =="
printf '#!/bin/sh\necho broken; exit 1\n' > "$TMP/bad.bin"
BAD=$(curl -sf -X POST "$PANEL/api/apps/my-app/deploy?version=v2.0.0-bad" \
  -H "$AUTH" --data-binary @"$TMP/bad.bin")
contains "$BAD" '"rolled_back":true' "bad deploy rolled back"
HEALTH=$(curl -sf "http://127.0.0.1:$APP_PORT/health")
contains "$HEALTH" '"version":"v1.0.0"' "still on v1.0.0 after rollback"
pass "auto-rollback on health failure"

echo "== deploy v1.0.1 + manual rollback =="
DEPLOY=$(curl -sf -X POST "$PANEL/api/apps/my-app/deploy?version=v1.0.1" \
  -H "$AUTH" --data-binary @"$TEMPLATE_BIN")
contains "$DEPLOY" '"healthy":true' "deploy v1.0.1"
RB=$(curl -sf -X POST "$PANEL/api/apps/my-app/rollback" -H "$AUTH")
contains "$RB" '"current_version":"v1.0.0"' "manual rollback to v1.0.0"
pass "manual rollback"

echo "== unit preview / metrics / audit / MCP =="
UNIT=$(curl -sf "$PANEL/api/apps/my-app/unit" -H "$AUTH")
contains "$UNIT" "MemoryMax=128M" "unit MemoryMax from manifest"
contains "$UNIT" "ProtectSystem=strict" "unit hardening"
contains "$UNIT" "User=app-my-app" "unit dedicated user"
METRICS=$(curl -sf "$PANEL/api/metrics" -H "$AUTH")
contains "$METRICS" '"rss_kb"' "metrics rss"
AUDIT=$(curl -sf "$PANEL/api/audit?limit=50" -H "$AUTH")
contains "$AUDIT" "app.deploy" "audit has deploy"
case "$AUDIT" in *shhh*) fail "secret leaked in audit";; esac
MCP=$(curl -sf -X POST "$PANEL/mcp" -H "$AUTH" -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_apps","arguments":{}}}')
contains "$MCP" "my-app" "MCP list_apps"
pass "unit/metrics/audit/MCP"

echo "== logs + stop + status =="
LOGS=$(curl -sf "$PANEL/api/apps/my-app/logs?lines=20" -H "$AUTH")
contains "$LOGS" "listening" "app logs"
curl -sf -X POST "$PANEL/api/apps/my-app/stop" -H "$AUTH" >/dev/null
sleep 0.5
LIST=$(curl -sf "$PANEL/api/apps" -H "$AUTH")
contains "$LIST" '"state":"stopped"' "status stopped after stop"
pass "stop + reconciled status"

echo ""
echo "SMOKE OK — all checks passed"
