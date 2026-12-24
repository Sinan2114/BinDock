# BinDock — SPEC (MVP)

## Goal
A single manager for many binary mini-apps on a small VPS
(1 vCPU / ~2 GiB RAM): which apps are running, which ports they use, who can
access them, deploy/rollback, logs, resource limits. No Docker.

## Architecture
- **Panel** (unprivileged user): axum + SQLite WAL, embedded UI, REST API,
  read-only MCP. Desired state lives in the DB; reconcile against actual state.
- **Host Agent** (root): unix socket JSON-lines, typed op allowlist
  (install_release, activate, start, stop, restart, status, logs, remove),
  no shell strings. `systemd` backend (generates hardened units, fixed systemctl
  argv) or `process` backend (direct spawn, pid/log files — dev/test).
- **Caddy** (external, optional): HTTPS/domain, forward_auth -> /auth/verify.
- Apps bind 127.0.0.1:$PORT, ports allocated in 10100-10999, env contract
  PORT/HOST/DATA_DIR/APP_NAME/BINDOCK_VERSION + custom env (secrets encrypted).

## Data layout (<home>, defaults to /var/lib/bindock on VPS)
panel.db, master.key (0600), admin-token.txt (0600, created at init), agent.sock,
staging/, apps/<name>/{releases/<version>/app, current -> releases/<v>,
data/, env (0600), logs/app.log, run/pid}

## Deploy
Upload raw binary + version -> sha256 -> agent installs the release, switches
the `current` symlink, restarts, health gate (~6s). Failure -> auto-rollback to
the previous release (if any). Manual rollback to prev_version. Releases are
immutable per version.

## Auth
Admin token (hash), API token scopes read<deploy<admin (optionally restricted
to an app), app tokens for the gateway /auth/verify. Audit every write action,
secrets redacted.

## Out of MVP scope
Caddy automation, backup/restic, blue-green, multi-server, passkey/TOTP,
multi-user. See the "Not done yet" section of the README.
