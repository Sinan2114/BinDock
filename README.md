# BinDock

Manager for **binary** mini-apps on small VPS instances — takes the ideas of
ServerDock (control plane, scoped tokens, audit, MCP) but replaces Docker with
**systemd + a single binary**. One Rust binary, two modes:

- **Panel** — web UI + REST API + MCP, SQLite desired-state, runs as an
  unprivileged user.
- **Host Agent** — runs as root, accepts typed commands over a unix socket
  (allowlist, no shell strings), generates hardened systemd units and controls
  apps. The `process` backend runs apps directly for dev/test without
  root/systemd.

A managed app only needs to honor the contract: bind `$HOST:$PORT`, `GET /health`
returns 200, log to stdout, exit cleanly on SIGTERM, store data in `$DATA_DIR`.
See **[docs/DEVELOPER-GUIDE.md](docs/DEVELOPER-GUIDE.md)** and the templates in
**[templates/](templates/)** (`rust-app` runs for real, `go-app` is a sample,
`bindock.toml` shows every manifest field).

## MVP features

- App CRUD, automatic port allocation in 10100–10999, RAM/CPU limits rendered
  into the unit.
- Declare an app from a `bindock.toml` manifest (`POST /api/apps/import`) or
  with JSON (`POST /api/apps`).
- Deploy uploads a binary → sha256 → `releases/<version>/` (versions are
  immutable, no overwrite) → switch the `current` symlink → restart → health
  gate → **auto-rollback** on failure (including restart errors); manual
  rollback.
- Deploy also accepts a **zip package**: `bindock.toml`, `bin/<binary>`,
  `files/**` (extracted into the release, exposed as `$BINDOCK_FILES_DIR`) and
  `pack.toml` declaring dependencies — `[apt]` system packages, `[pip]`
  pinned packages installed into the app's private **env venv**
  (`apps/<name>/env`, prepended to `PATH`, read-only at runtime under the
  systemd sandbox), and `[check]` verification-only commands (bare program +
  simple `--flags`; no shells/interpreters/scripts). Any non-empty pack
  requires admin scope and explicit confirmation bound to a `plan_hash`
  (app + version + pack + uploaded body); installs are idempotent (pack hash
  plus intact-env verification), run as the unprivileged app user, and are
  audited.
- Start/stop/restart/status/logs; desired vs actual state reconciliation,
  reports `unknown` instead of guessing.
- Env/secrets: encrypted at rest with ChaCha20-Poly1305; the API never returns
  secret values.
- Tokens: admin, API token scopes `read`/`deploy`/`admin` (optionally restricted
  to one app), app tokens for the gateway; `GET|POST /auth/verify` for Caddy
  `forward_auth`. Tokens are stored as hashes and shown once.
- Audit log, app metrics (RSS/uptime from `/proc`), and a host resources dashboard
  (CPU, RAM, swap, disk, load, uptime); systemd unit preview.
- Read-only MCP (`list_apps`, `app_status`, `app_logs`) over JSON-RPC.

## Run locally (process backend)

```sh
cargo build --release
./target/release/bindock init  --home ./bindock-data   # prints the admin token once
./target/release/bindock agent --home ./bindock-data --backend process &
./target/release/bindock panel --home ./bindock-data --listen 127.0.0.1:10099
# open http://127.0.0.1:10099 and paste the admin token
```

Deploy the sample Rust app:

```sh
cd templates/rust-app && ./build.sh && cd ../..
PANEL=http://127.0.0.1:10099 TOKEN=<admin-token>
curl -X POST $PANEL/api/apps/import -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: text/plain" --data-binary @templates/rust-app/bindock.toml
curl -X POST "$PANEL/api/apps/my-app/deploy?version=v1.0.0" \
  -H "Authorization: Bearer $TOKEN" \
  --data-binary @templates/rust-app/target/release/my-app
curl http://127.0.0.1:10100/health
```

Or use the built-in demo app: `bindock demo-app` (reads `$PORT`, serves `/health`
and `/`). Deploy the `bindock` binary itself with `args = ["demo-app"]` in the
manifest.

## API summary

Every API (except `/healthz`, `/`, `/auth/verify`) requires
`Authorization: Bearer <token>`. Missing auth → 401, missing scope → 403.

| Method | Path | Scope | Description |
|---|---|---|---|
| GET | `/api/apps` | read | List apps + actual state |
| POST | `/api/apps` | admin | Declare an app (JSON), allocate a port |
| POST | `/api/apps/import` | admin | Import `bindock.toml` (declare/update) |
| GET/PUT/DELETE | `/api/apps/<name>` | read/admin | Details / update / delete |
| POST | `/api/apps/<name>/deploy?version=vX` | deploy | Upload raw binary, health gate + auto-rollback |
| POST | `/api/apps/<name>/rollback` | deploy | Switch back to the previous release |
| POST | `/api/apps/<name>/start\|stop\|restart` | deploy | Control the app |
| GET | `/api/apps/<name>/logs?lines=100` | read | Recent logs |
| GET | `/api/apps/<name>/unit` | read | Generated systemd unit |
| GET/PUT | `/api/apps/<name>/env` | read/admin | Env (secrets masked) |
| GET/POST/DELETE | `/api/tokens[/<id>]` | admin | Token management |
| GET/POST | `/auth/verify` | app token | Caddy forward_auth |
| GET | `/api/audit`, `/api/metrics` | read | Audit log, metrics |
| POST | `/mcp` | read | Read-only MCP JSON-RPC |

## Security model

- Panel runs as an unprivileged user and only binds localhost; expose it through
  Caddy (`deploy/Caddyfile.example`). The agent runs as root but only accepts
  allowlisted ops (`install_release/activate/start/stop/restart/status/logs/remove`),
  app names are validated slugs, staging must be a regular file inside
  `<home>/staging` (canonicalized, no `..`/symlink tricks), and
  `systemctl`/`journalctl` are invoked with fixed argv — no shell strings. The
  agent socket is mode 0660 owned by `bindock` and protected by `SO_PEERCRED`.
- Apps run under a dedicated `app-<name>` system user (the systemd agent creates
  the user and chowns `DATA_DIR`), with hardened units: `ProtectSystem=strict`,
  `PrivateTmp`, `NoNewPrivileges`, `MemoryMax`, `CPUQuota`, write access only to
  `DATA_DIR`. Args are quoted/escaped when rendering `ExecStart`; the agent
  re-validates the whole spec. Env file is 0600.
- Secrets are encrypted with a master key (`<home>/master.key`, 0600). Losing
  the master key means stored secrets can no longer be read. The admin token is
  stored only as a hash.

## Not done yet (honestly)

- Automatic Caddy/domain/HTTPS setup (only an example file + `/auth/verify`).
- Automatic backup/restic (`backup_paths` is only a manifest declaration).
- Blue-green zero-downtime (deploy currently restarts, brief downtime).
- Multi-server/auxiliary agents, passkey/TOTP, multiple users/roles.
- The systemd backend has not been tested on a real systemd host yet (unit
  generation has unit tests; the process backend is tested end-to-end with
  `scripts/smoke.sh`).
- The Go template has not been build-verified (the build machine has no Go
  toolchain).

## Verification

```sh
cargo test          # unit tests: port, slug, scope, unit, secret, manifest
./scripts/smoke.sh  # end-to-end: import template, deploy, token, rollback, MCP
```

VPS deployment: see `deploy/install.sh` (read it carefully before running; it
creates the `bindock` user, `/var/lib/bindock` + `apps` mode 711, `staging`
mode 700) and `scripts/deploy-vps.sh` (dry-run by default). Short spec:
[SPEC.md](SPEC.md).
