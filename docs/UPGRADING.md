# Upgrading BinDock

## General upgrade procedure

1. **Back up** your BinDock home (`/var/lib/bindock` by default), especially
   `panel.db`, `master.key`, and any app `DATA_DIR`.
2. Replace the binary (`/usr/local/bin/bindock`) or install the new release.
3. Restart the services:
   ```sh
   sudo systemctl restart bindock-agent.service bindock-panel.service
   ```
4. Check the panel `/healthz` endpoint and `journalctl -u bindock-agent -u bindock-panel`.

Database schema changes are applied automatically on panel/`init` startup. Do
not upgrade the agent and panel separately across a breaking protocol change;
upgrade them together.

## Migrating from pre-release snapshots to v0.1.0

No formal release existed before v0.1.0, but snapshots had a few layout
differences that v0.1.0 handles:

### Env file path → `env.vars`, venv directory → `env/`

Older snapshots stored the app env file at `apps/<name>/env`. v0.1.0 uses:

- `apps/<name>/env.vars` — env file (`0600`),
- `apps/<name>/env/` — per-app venv/dependency directory.

The agent migrates automatically on the next start/activate/deploy/ensure-dirs:

- if `apps/<name>/env` is a regular file and `env.vars` does not exist, it is
  renamed to `env.vars` and permissions reset to `0600`;
- if both exist, the legacy file is renamed to `env.legacy`.

If you manage files manually, perform this rename before starting the new
agent.

### Pack hash location and dependency reinstall

The pack hash marker moved from `apps/<name>/env/.bindock-pack-hash` to the
root-owned `apps/<name>/run/pack.hash`. On the first deploy after upgrade the
new code verifies apt packages and the pip venv; if the environment is missing
or does not match `pack.toml`, the env venv is rebuilt and deps are reinstalled.
`pack.toml` changes with a non-empty pack require admin scope and confirmation
via `plan_hash`:

```sh
# first call returns 428 + plan_hash
curl -X POST "$PANEL/api/apps/my-app/deploy?version=v1.0.1" -H "Authorization: Bearer $TOKEN" --data-binary @my-app.zip
# confirm the exact plan
curl -X POST "$PANEL/api/apps/my-app/deploy?version=v1.0.1&confirm_deps=<plan_hash>" -H "Authorization: Bearer $TOKEN" --data-binary @my-app.zip
```

### Agent socket permissions

The agent socket is now `0660`, owned by the panel user/group (default
`bindock`, override with `BINDOCK_SOCKET_USER` / `BINDOCK_SOCKET_GROUP`), and
connections are checked with `SO_PEERCRED`. Ensure the panel `bindock-panel`
service user matches `BINDOCK_SOCKET_USER` (default `bindock`).

### systemd backend requirements

- App services now run as `User=app-<name>` / `Group=app-<name>`; the agent
  creates the user/group if `useradd` is available and chowns `DATA_DIR`.
- `/var/lib/bindock` and `/var/lib/bindock/apps` should be mode `711` for app
  user traversal; `staging` should be `700` (handled by `deploy/install.sh`).
- `BINDOCK_VERSION`, `BINDOCK_ENV_DIR`, `VIRTUAL_ENV`, `BINDOCK_FILES_DIR`, and
  `HOME` are set in the unit.

### Verification after upgrade

- `curl -sf http://127.0.0.1:10099/healthz`
- `sudo systemctl status bindock-agent bindock-panel`
- `curl -s http://127.0.0.1:10099/api/metrics -H "Authorization: Bearer <token>"`
- For each app: `bindock` unit preview via `/api/apps/<name>/unit` should show
  `User=app-<name>` and `EnvironmentFile=.../env.vars`.
