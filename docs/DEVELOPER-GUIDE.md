# Guide to shipping an app on BinDock (BinDock Module)

A guide for developers who want to package an app as a **Module** running under
BinDock — a manager for binary mini-apps on small VPS instances. After reading
this you will know what contract the app must follow, and the concrete steps
from template to deploy.

Templates included in the repo:

- `templates/rust-app/` — minimal Rust app, built and run for real.
- `templates/go-app/` — equivalent Go app (sample source, not build-verified).
- `templates/bindock.toml` — full manifest example with explanations.

---

## 1. Module contract

A BinDock Module is **a single binary file** that follows these rules.
BinDock does not care what language the app is written in, as long as it honors
the contract.

| Rule | Requirement |
|---|---|
| Single binary | One executable file. No runtime installed on the VPS (no Node/Python interpreter). Static/musl builds are recommended to avoid glibc mismatches. |
| Bind address | Bind to `$HOST:$PORT` supplied by BinDock through env. Default `HOST=127.0.0.1`. **Do not hardcode the port**, and do not bind `0.0.0.0` unless configured with `public_mode = "port"`. |
| Health check | `GET <health_path>` (default `/health`) returns **HTTP 200** when the app is ready for traffic, non-200 when not ready. BinDock uses it as the gate after every deploy/restart; failure triggers auto-rollback. |
| Logging | Write logs to **stdout/stderr**. Do not write your own log files. BinDock collects them via journald (systemd) or the app log file (process backend). |
| Shutdown | On **SIGTERM**, exit cleanly within a few seconds (close connections, flush data). Do not ignore SIGTERM; after the timeout BinDock sends SIGKILL. |
| Data | Only persist data inside `$DATA_DIR`. Outside it the filesystem is read-only (`ProtectSystem=strict`) and writes fail. The app's working directory (cwd) is `DATA_DIR`. |
| No daemonizing | Run in the foreground, do not fork into the background, no root required. BinDock/systemd is the supervisor. |
| Fast startup | Be ready to return `/health` 200 within a few seconds. The health gate waits up to ~6 seconds (24 × 250ms). |

### Environment variables supplied by BinDock

| Variable | Meaning |
|---|---|
| `PORT` | Port the app must bind. Allocated in 10100–10999, unique per app. |
| `HOST` | Bind address, defaults to `127.0.0.1`. |
| `DATA_DIR` | Persistent data directory of the app. |
| `APP_NAME` | App name (slug from the manifest). |
| `BINDOCK_VERSION` | Version of the running release (the string you pass on deploy). |

Additionally, every variable under `[env]` in `bindock.toml` (or set via the API
`PUT /api/apps/<name>/env`) is supplied. These five names are reserved —
BinDock rejects duplicates. Variables declared in `secret_keys` are encrypted
at rest and never returned by the API.

---

## 2. The `bindock.toml` manifest

Each Module has a `bindock.toml` file at the project root. Full example with
comments: `templates/bindock.toml`. Minimal example:

```toml
name = "my-app"
args = []
health_path = "/health"
memory_mb = 128
cpu_percent = 50
public_mode = "private"
backup_paths = ["app.db"]
secret_keys = ["API_KEY"]

[env]
LOG_LEVEL = "info"
API_KEY = "replace-with-the-secret"
```

Field meanings:

- `name` — slug `a-z 0-9 -`, unique on the Panel, cannot change after declaring.
- `args` — command-line arguments for the binary. Prefer reading configuration
  from env.
- `health_path` — health check path, must start with `/`.
- `memory_mb` / `cpu_percent` — resource limits, rendered as `MemoryMax` /
  `CPUQuota` in the systemd unit. Exceeding `memory_mb` gets the app OOM-killed
  and restarted by systemd; leave headroom above actual RSS.
- `public_mode` — `private` (localhost only), `domain` (through Caddy + HTTPS +
  token), `port` (expose a plain public HTTP port, app handles auth itself).
- `domain` — hostname when `public_mode = "domain"`.
- `backup_paths` — paths relative to `DATA_DIR` to back up (declared already;
  automatic backup is not in the MVP yet).
- `secret_keys` — keys in `[env]` that are secret.
- `[env]` — default environment variables for the app.

Strict parser: unknown keys, non-slug names, absolute/`..` `backup_paths`, and
control characters/newlines in `args`, `health_path`, `domain`, or env values
are rejected with line numbers.

---

## 3. Steps to ship an app on BinDock

Assume the Panel runs at `$PANEL` (e.g. `http://127.0.0.1:10099`) and you have
the admin token in `$TOKEN`.

### Step 1 — Start from a template

```sh
cp -r templates/rust-app my-app && cd my-app
# rename the package in Cargo.toml and `name` in bindock.toml
# write your real logic in src/main.rs
./build.sh        # produces target/release/my-app
```

### Step 2 — Declare the app (import manifest: declare/update, allocate port)

```sh
curl -X POST "$PANEL/api/apps/import" \
  -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: text/plain" \
  --data-binary @bindock.toml
# -> {"ok":true,"created":true,"app":{"name":"my-app","port":10100,...}}
```

Importing the same manifest again updates the configuration while preserving
the port, data, and replaces the env set with the manifest's env keys.

### Step 3 — Deploy a binary

Deploy is a raw binary upload with the version in the query string:

```sh
curl -X POST "$PANEL/api/apps/my-app/deploy?version=v1.0.0" \
  -H "Authorization: Bearer $TOKEN" \
  --data-binary @target/release/my-app
# -> {"ok":true,"version":"v1.0.0","sha256":"...","healthy":true,"rolled_back":false}
```

BinDock stores the release under `apps/my-app/releases/v1.0.0/`, switches the
`current` symlink, restarts the app, and calls the health check. **If health
fails, it auto-rolls back** to the previous release and returns
`"rolled_back":true`. Versions are immutable: deploying an existing version
returns `409 Conflict`; bump the version for any change.

### Step 4 — Operations

```sh
curl "$PANEL/api/apps" -H "Authorization: Bearer $TOKEN"                 # list + state
curl -X POST "$PANEL/api/apps/my-app/restart" -H "Authorization: Bearer $TOKEN"
curl -X POST "$PANEL/api/apps/my-app/stop"    -H "Authorization: Bearer $TOKEN"
curl -X POST "$PANEL/api/apps/my-app/start"   -H "Authorization: Bearer $TOKEN"
curl "$PANEL/api/apps/my-app/logs?lines=100"  -H "Authorization: Bearer $TOKEN"
curl -X POST "$PANEL/api/apps/my-app/rollback" -H "Authorization: Bearer $TOKEN"  # previous release
curl "$PANEL/api/apps/my-app/unit" -H "Authorization: Bearer $TOKEN"     # generated systemd unit
curl "$PANEL/api/metrics" -H "Authorization: Bearer $TOKEN"              # RSS/uptime per app
```

### Step 5 — App token & opening apps (public through a domain)

App tokens are used for Caddy `forward_auth`: requests to the app's domain must
carry a valid token belonging to that exact app. From the **Applications** table
open **Token** to reveal/copy, or **Rotate token** to revoke all old app tokens
and create a new one. Tokens created/rotated in Applications are stored encrypted
in BinDock so the Panel's **Open** button can log the browser in automatically
(no manual token saving). Notes per app can be edited from the **Note** cell.

```sh
# rotate/create and store an app token (admin; old tokens revoked)
curl -X POST "$PANEL/api/apps/my-app/token/rotate" \
  -H "Authorization: Bearer $TOKEN"
# -> {"ok":true,"id":1,"token":"bd_app_...","note":"..."}

# read the stored token (admin)
curl "$PANEL/api/apps/my-app/token" -H "Authorization: Bearer $TOKEN"

# verify the way Caddy will (header or cookie)
curl -i "$PANEL/auth/verify" \
  -H "X-Bindock-App: my-app" -H "Authorization: Bearer bd_app_..."
# 200 + X-Bindock-Identity: app-gateway   |   wrong token/app -> 401
```

For domain apps, clicking **Open** in the Panel asks BinDock for a one-time 60s
login URL (`POST /api/apps/<name>/open-url`) that points to
`https://<domain>/__bindock_login?ticket=...`. Route `/__bindock_login*` to the
Panel in Caddy (see `deploy/Caddyfile.example`). The Panel consumes the ticket,
sets an HttpOnly `bindock_app_token` cookie on the app domain, and redirects to
`/`; `/auth/verify` accepts that cookie. Rotating the token invalidates old
cookies immediately.

Per-app Notes are saved with:

```sh
curl -X PUT "$PANEL/api/apps/my-app/note" -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: application/json" -d '{"note":"Owner: ops; needs VPN"}'
```

API tokens for CI/agents have scopes `read` < `deploy` < `admin` and can be
restricted to one app:

```sh
curl -X POST "$PANEL/api/tokens" -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"name":"ci-my-app","kind":"api","scope":"deploy","app_name":"my-app"}'
```

Tokens are stored hashed; revoke with `DELETE /api/tokens/<id>`.

### Step 6 — Calling another app (service-to-service)

Apps call each other over localhost using the ports assigned by the Panel,
with an app token for the target app if the target checks it. For example, app
A calling app B on port 10101:

```sh
curl http://127.0.0.1:10101/health
curl http://127.0.0.1:10101/api/data -H "Authorization: Bearer bd_app_<token-for-B>"
```

Convention: put service-to-service tokens in the calling app's secret env
(`secret_keys`), never hardcode them in the binary.

---

## 4. Naming and version conventions

- App name: short, stable slug, e.g. `fb-ultra`, `hearframe`, `llm-proxy`.
- Release version: semver with a `v` prefix (`v1.2.3`) or a date (`2026-12-24`).
  Only letters/digits and `. - _ +`. Every version is immutable: change the
  code and bump the version; never redeploy a different binary under the same
  version (BinDock records sha256 and rejects overwrites).
- Build the binary for the VPS architecture (`x86_64` or `aarch64`), preferring
  static/musl: `cargo build --release --target x86_64-unknown-linux-musl`.

---

## 5. Pre-deploy checklist

- [ ] Binary runs in the foreground, binds `$HOST:$PORT`, no hardcoded port.
- [ ] `GET /health` returns 200 when ready, and **not** 200 when not ready.
- [ ] SIGTERM exits cleanly within a few seconds.
- [ ] All persistent data is written inside `$DATA_DIR`; no writes to `/etc`,
      `/var`, or the home directory.
- [ ] Logs go to stdout/stderr; no secrets in logs.
- [ ] Runs as an unprivileged user, no root, no writes outside `DATA_DIR`.
- [ ] Actual RSS is below `memory_mb` in the manifest (measure via `/api/metrics`).
- [ ] `bindock.toml` has the right app name and secrets listed in `secret_keys`.
- [ ] Tested locally: `PORT=18080 DATA_DIR=/tmp/x ./my-app` then curl `/health`.

## 6. Common issues

| Symptom | Cause / fix |
|---|---|
| Deploy returns `"rolled_back":true` | New release failed the health gate: app crashes on startup, binds the wrong port, or `/health` does not return 200 within ~6s. Check `GET /api/apps/<name>/logs`. |
| App runs but health fails | App binds `0.0.0.0`/a fixed port instead of `$HOST:$PORT`, or `health_path` in the manifest does not match the real route. |
| `port already allocated` / app cannot bind | Ports are assigned by the Panel; do not pick ports in code. Check whether another app holds the port via `/api/apps`. |
| File writes fail with `Read-only file system` | App writes outside `DATA_DIR`, blocked by `ProtectSystem=strict`. Move all persistent writes into `$DATA_DIR`. |
| `exec format error` / `GLIBC_x.xx not found` | Wrong architecture or glibc newer than the VPS. Build static/musl or on an older environment. |
| App restarts repeatedly | Exceeds `MemoryMax` (OOM) or crash loop. Check logs + `/api/metrics`, raise `memory_mb` if real RSS is higher. |
| Env changes have no effect | Env is applied on start/restart/deploy. Restart the app after editing env. |
| `/auth/verify` returns 401 | Wrong token, revoked token, or token for another app (`X-Bindock-App` must match the token's app). |


## Zip package + pack.toml (dependencies)

Instead of a raw binary you can deploy a zip:

```text
my-app.zip
├── bindock.toml     # manifest (name must match the app)
├── bin/my-app       # the binary
├── files/           # bundled files -> $BINDOCK_FILES_DIR
│   └── worker.py
└── pack.toml        # dependencies (see templates/pack.toml)
```

`pack.toml` declares `[apt]` system packages, `[pip]` pinned packages
(`name==version`, installed into the app's private env venv at
`apps/<name>/env`, which is prepended to `PATH` and exposed as
`$BINDOCK_ENV_DIR` / `$VIRTUAL_ENV`), and `[check]` verification commands run
after install. `[check]` is intentionally narrow: a bare program name followed
by simple `--flags` (e.g. `ffmpeg -version`, `colab --help`); shells,
interpreters, scripts, paths, and free-form arguments are rejected. Commands
run as the app's unprivileged user, never as root; in the systemd backend the
deps/check work happens outside the app's unit sandbox, so `[check]` must stay
verification-only. The env dir is read-only while the app runs (systemd
`ProtectSystem=strict`; only `DATA_DIR` is writable), is deleted with the
app, and is rebuilt from `pack.toml` — no need to back it up. Apt packages
are system-wide, tracked per app, and never auto-removed.

Deploying a zip with a non-empty `pack.toml` (apt, pip, or check) requires an
**admin** token and explicit confirmation bound to the exact plan: the first
request returns `428` with the plan and a `plan_hash` (binding app, version,
pack contents, and uploaded body); re-send the same body/version with
`&confirm_deps=<plan_hash>` to proceed (the Panel UI asks in a dialog and sends
the hash automatically). Re-deploys with an unchanged pack skip installation
after verifying apt packages and the venv are still intact; missing/damaged
envs are rebuilt.
