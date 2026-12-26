# BinDock

**The no-Docker mini-PaaS for small VPS: one Rust binary, systemd sandbox per app, rollback deploys, secrets, tokens, and dependency packs — on a 1 vCPU / 2 GB box.**

[![CI](https://github.com/adambaylin21/BinDock/actions/workflows/ci.yml/badge.svg)](https://github.com/adambaylin21/BinDock/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/adambaylin21/BinDock?display_name=tag)](https://github.com/adambaylin21/BinDock/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-d8b26a.svg)](LICENSE)

![BinDock quickstart demo](docs/assets/demo.svg)

**Website & guides:** https://adambaylin21.github.io/BinDock/ — [Quickstart](https://adambaylin21.github.io/BinDock/quickstart.html) · [Security model](https://adambaylin21.github.io/BinDock/security.html) · [Guides & comparisons](https://adambaylin21.github.io/BinDock/blog/without-docker.html)

BinDock runs multiple small **binary** apps on a single tiny VPS with a web panel, REST API, MCP, and a hardened host agent. It replaces Docker Compose/Kubernetes overhead with **systemd + one binary**: each app gets its own port, dedicated `app-<name>` user, hardened unit, memory/CPU limits, health-gated deploys, automatic rollback, encrypted env, and logs.

## Why BinDock?

- **No Docker, no Kubernetes, no YAML farm.** One Rust binary runs in two modes: an unprivileged **panel** and a root **host agent** over a Unix socket.
- **Secure by default.** Per-app systemd sandbox (`ProtectSystem=strict`, `PrivateTmp`, `NoNewPrivileges`, `MemoryMax`, `CPUQuota`), encrypted secrets, hashed scoped tokens, app-specific gateway tokens for Caddy `forward_auth`, and zip/dependency safety checks.
- **Safe deploys with rollback.** Upload a raw binary or a zip package → sha256 → immutable release → health gate → automatic rollback on failure (including restart errors). Dependency packs (`pack.toml`) declare apt, pinned pip into a per-app venv, and verification-only checks with an admin-approved `plan_hash`.

## 60-second quickstart (local, no root)

Requirements: Linux, Rust stable, `curl`, `python3` (optional, for JSON parsing in the demo script).

```sh
git clone https://github.com/adambaylin21/BinDock.git
cd BinDock
cargo build --release
./scripts/quickstart.sh
```

`quickstart.sh` creates a temporary home, starts the agent (process backend) and panel, declares a `quickstart-demo` app, deploys the built-in `demo-app`, and prints the panel URL, admin token, and health output. Press `Ctrl-C` to stop and clean up.

Prefer manual steps?

```sh
./target/release/bindock init  --home ./bindock-data   # prints the admin token once
./target/release/bindock agent --home ./bindock-data --backend process &
./target/release/bindock panel --home ./bindock-data --listen 127.0.0.1:10099
# open http://127.0.0.1:10099 and paste the admin token
```

## 5-minute production quickstart (systemd VPS)

On a disposable or new Ubuntu 22.04/24.04 (or Debian 12) VPS with systemd, as root:

```sh
# 1. Get the repo (unit files + installer) and a release binary (checksum verified)
git clone https://github.com/adambaylin21/BinDock.git
cd BinDock
curl -fsSL https://raw.githubusercontent.com/adambaylin21/BinDock/main/scripts/install-release.sh | sh
BIN="$HOME/.local/bin/bindock"
# ...or build from source: cargo build --release --locked && BIN="$PWD/target/release/bindock"

# 2. Install user, directories, systemd units, and initialize secrets
sudo ./deploy/install.sh "$BIN"

# 3. Open the panel (from your laptop via SSH tunnel)
ssh -L 10099:127.0.0.1:10099 root@YOUR_VPS
# then in a browser open http://127.0.0.1:10099 and paste the admin token:
#   sudo cat /var/lib/bindock/admin-token.txt
```

Declare and deploy an app via API:

```sh
PANEL=http://127.0.0.1:10099
TOKEN=$(sudo cat /var/lib/bindock/admin-token.txt)

curl -X POST "$PANEL/api/apps/import" -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: text/plain" --data-binary @templates/rust-app/bindock.toml

curl -X POST "$PANEL/api/apps/my-app/deploy?version=v1.0.0" \
  -H "Authorization: Bearer $TOKEN" \
  --data-binary @templates/rust-app/target/release/my-app

curl http://127.0.0.1:10100/health
```

> **systemd backend status:** unit generation/escaping is unit-tested and unit
> syntax is verified with `systemd-analyze verify` on Ubuntu 24.04/systemd 255.
> Full end-to-end root validation on a real VPS is in progress — see
> [`docs/VALIDATION.md`](docs/VALIDATION.md) and run
> `sudo ./scripts/validate-systemd.sh ./target/release/bindock` on a disposable
> host. The `process` backend is the tested local/demo path.

## Architecture

```text
                         ┌────────────────────────────┐
  Browser / curl / MCP ──▶│ Panel (unprivileged user)  │
  Caddy forward_auth ────▶│ axum + SQLite WAL + UI     │
                         │ desired state, audit, etc. │
                         └─────────────┬──────────────┘
                                       │ Unix socket (0660, SO_PEERCRED)
                                       ▼
                         ┌────────────────────────────┐
                         │ Host Agent (root)          │
                         │ typed allowlist ops only   │
                         │ no shell strings           │
                         └──────┬──────────────┬──────┘
                                │              │
                   ┌────────────▼───┐   ┌──────▼─────────────┐
                   │ systemd backend│   │ process backend    │
                   │ bindock-<app>  │   │ dev/test only      │
                   │ app-<name> user│   │ (no OS sandbox)    │
                   └────────────────┘   └────────────────────┘
```

- **Panel** — web UI + REST API + MCP, SQLite desired-state, runs as an
  unprivileged user, binds localhost by default.
- **Host Agent** — runs as root, accepts typed operations over a Unix socket
  (`install_release/activate/start/stop/restart/status/logs/remove`), validates
  every request, writes hardened systemd units, and never uses shell strings.
- Apps bind `$HOST:$PORT` (`127.0.0.1` assigned in `10100–10999`), return 200
  from `GET /health`, log to stdout/stderr, exit cleanly on SIGTERM, and store
  data in `$DATA_DIR`. See the **[Developer Guide](docs/DEVELOPER-GUIDE.md)**.

## Features

- **App lifecycle:** declare apps (`POST /api/apps` or import `bindock.toml`), auto-assigned ports, update/delete, start/stop/restart, logs, systemd unit preview, audit log, host resources dashboard (CPU, RAM, swap, disk, load, uptime), app RSS/uptime/disk usage.
- **Deploy & rollback:** raw binary upload or zip package; immutable versions; sha256; health gate (~6s); automatic rollback on failed deploy/restart; manual rollback.
- **Zip packages:** `bindock.toml`, `bin/<binary>`, `files/**` exposed as `$BINDOCK_FILES_DIR`, optional `pack.toml`:
  - `[apt]` system packages,
  - `[pip]` exact pinned packages into a per-app venv (`apps/<name>/env`, on `PATH`, `VIRTUAL_ENV`),
  - `[check]` verification-only commands (bare program + simple `--flags`; no shells/interpreters/scripts).
  - Any non-empty pack requires **admin scope** and explicit confirmation bound to a `plan_hash` (app + version + pack + uploaded body). Zip-slip/symlink/duplicate/size checks and real decompression limits apply.
- **Env/secrets:** ChaCha20-Poly1305 at rest with a `master.key` (0600); the API masks secrets.
- **Notes & tokens in Applications:** per-app Notes editable from the UI (`PUT /api/apps/<name>/note`); Token dialog to create/rotate and store an app token encrypted at rest. The Panel's **Open** button logs domain apps in automatically through `/__bindock_login` (one-time 60s ticket → HttpOnly app-domain cookie → `/auth/verify`), so users don't have to paste or save tokens manually. Admin token (hash), API tokens with `read < deploy < admin` scopes (optionally restricted to one app), app tokens for Caddy `forward_auth` (`GET|POST /auth/verify`), hashed at rest, shown once, revocable.
- **MCP (read-only):** `list_apps`, `app_status`, `app_logs` over JSON-RPC at `POST /mcp`.
- **Packaging guide:** built-in `/help` page and [`docs/DEVELOPER-GUIDE.md`](docs/DEVELOPER-GUIDE.md); templates in [`templates/`](templates/) (`rust-app` runs for real, `go-app` sample, `pack.toml` example).

## API summary

Every API (except `/healthz`, `/`, `/help`, `/auth/verify`) requires
`Authorization: Bearer <token>` (or `X-Bindock-Token`). Missing auth → 401, missing scope → 403.

| Method | Path | Scope | Description |
|---|---|---|---|
| GET | `/api/apps` | read | List apps + actual state, disk usage |
| POST | `/api/apps` | admin | Declare an app (JSON), allocate a port |
| POST | `/api/apps/import` | admin | Import `bindock.toml` (declare/update) |
| GET/PUT/DELETE | `/api/apps/<name>` | read/admin | Details + releases + deps / update / delete |
| POST | `/api/apps/<name>/deploy?version=vX` | deploy | Upload binary/zip, health gate + auto-rollback |
| POST | `/api/apps/<name>/deploy?version=vX&confirm_deps=<plan_hash>` | admin + deploy | Confirm pack install plan (first call returns 428 + plan_hash) |
| POST | `/api/apps/<name>/rollback` | deploy | Switch back to previous release |
| POST | `/api/apps/<name>/start\|stop\|restart` | deploy | Control the app |
| GET | `/api/apps/<name>/logs?lines=100` | read | Recent logs |
| GET | `/api/apps/<name>/unit` | read | Generated systemd unit |
| GET/PUT | `/api/apps/<name>/env` | read/admin | Env (secrets masked) |
| PUT | `/api/apps/<name>/note` | deploy | Save a private note for the app |
| GET | `/api/apps/<name>/token` | admin | Get stored app token (if created after v0.1; encrypted at rest) |
| POST | `/api/apps/<name>/token/rotate` | admin | Revoke old app tokens, create + store a new one |
| POST | `/api/apps/<name>/open-url` | deploy | One-time login URL for Open button (domain apps) |
| GET | `/__bindock_login?ticket=…` | one-time ticket | Set HttpOnly app-domain cookie and redirect `/` |
| GET/POST/DELETE | `/api/tokens[/<id>]` | admin | Token management |
| GET/POST | `/auth/verify` | app/admin token or cookie | Caddy `forward_auth` |
| GET | `/api/audit`, `/api/metrics` | read | Audit log, host + app metrics |
| POST | `/mcp` | read | Read-only MCP JSON-RPC |

## Security model

- Panel runs as an unprivileged user and binds localhost; expose it through
  Caddy (`deploy/Caddyfile.example`). The agent runs as root but only accepts
  allowlisted typed ops; app names/versions are validated slugs; staging must
  be a regular file inside `<home>/staging` (canonicalized, no `..`/symlinks);
  `systemctl`/`journalctl` use fixed argv. Agent socket is `0660` owned by the
  panel user/group and protected by `SO_PEERCRED`.
- Apps run as dedicated `app-<name>` system users (the agent creates them and
  chowns `DATA_DIR`) in hardened units: `ProtectSystem=strict`,
  `ProtectHome=true`, `PrivateTmp=true`, `NoNewPrivileges=true`, `MemoryMax`,
  `CPUQuota`, write access only to `DATA_DIR`. Args are quoted/escaped; spec is
  re-validated by the agent.
- Secrets use a 32-byte master key (`<home>/master.key`, `0600`); losing it
  means stored secrets cannot be read. Admin/API tokens are stored hashed.
- Dependency/check commands run as the unprivileged app user (never root in
  the systemd backend; process backend drops to app user if agent is root),
  with bounded output, timeouts, and process-group cleanup.

See [`SECURITY.md`](SECURITY.md) for reporting vulnerabilities.

## Documentation

- [Developer Guide](docs/DEVELOPER-GUIDE.md) — app contract, manifest, steps, packaging, troubleshooting.
- [Upgrading & Migration](docs/UPGRADING.md) — upgrade procedure and pre-release layout migration notes.
- [systemd Validation Report](docs/VALIDATION.md) — what is verified, what needs a real VPS.
- [Roadmap](docs/ROADMAP.md) — now / next / later.
- [Changelog](CHANGELOG.md) — release notes.
- [Security Policy](SECURITY.md) · [Contributing](CONTRIBUTING.md) · [Code of Conduct](CODE_OF_CONDUCT.md)
- [Website & Guides](https://adambaylin21.github.io/BinDock/) — quickstart, security model, tutorials and comparisons:
  - [Deploy multiple mini-apps on a $4 VPS without Docker](https://adambaylin21.github.io/BinDock/blog/without-docker.html)
  - [When systemd + one binary is enough (and when it isn’t)](https://adambaylin21.github.io/BinDock/blog/when-systemd-is-enough.html)
  - [BinDock vs Docker Compose, Coolify, Dokku and PM2](https://adambaylin21.github.io/BinDock/blog/vs-docker-compose-coolify-dokku-pm2.html)
- Templates & recipes: [`templates/rust-app`](templates/rust-app), [`templates/go-app`](templates/go-app), [`templates/python-zip-app`](templates/python-zip-app), and [`templates/recipes`](templates/recipes) (Caddy `forward_auth`, Tailscale private panel, backup/restore).
- Built-in `/help` packaging guide when the panel is running.

## Not done yet (honest limitations)

- Automatic Caddy/domain/HTTPS setup (only an example file + `/auth/verify`).
- Automatic backup/restic (`backup_paths` is only a manifest declaration).
- Blue-green zero-downtime (deploy restarts, brief downtime).
- Multi-server/auxiliary agents, passkey/TOTP, multiple users/roles.
- Full systemd backend end-to-end validation on a real host is pending community/VPS testing (see `docs/VALIDATION.md`).
- aarch64 release binaries are not published yet (tracked issue).
- Go template has not been build-verified on the release machine (no Go toolchain there).

## Verification

```sh
cargo test          # unit tests: port, slug, scope, unit, secret, manifest, pack, zip
./scripts/smoke.sh  # end-to-end process backend: import, deploy, rollback, tokens, MCP, logs, stop
```

## Contributing

PRs, issues, templates, deployment recipes, and real-VPS validation reports are
welcome. Start with [`CONTRIBUTING.md`](CONTRIBUTING.md), look for issues
labeled `good first issue` or `help wanted`, and join
[GitHub Discussions](https://github.com/adambaylin21/BinDock/discussions).

## License

MIT — see [LICENSE](LICENSE).
