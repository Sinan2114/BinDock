# systemd Backend Validation Report

**Date:** 2026-12-24
**Target release:** v0.1.0
**Host used for syntax verification:** Ubuntu 24.04 LTS, systemd 255.4

## Summary

| Check | Status | Notes |
|---|---|---|
| `cargo test --locked` (15 unit tests: common, manifest, pack, etc.) | ✅ **passed locally** (2026-12-24) | Built with Zig cc/linker on Ubuntu 24.04; 15 passed, 0 failed. CI workflow also runs `cargo test --locked --all-targets`. |
| `scripts/smoke.sh` (process backend end-to-end) | ✅ **passed locally** (2026-12-24) | `SMOKE OK — all checks passed`: init → agent (process) → panel → import → deploy → rollback → auth → MCP → logs → stop. |
| `scripts/quickstart.sh` (local demo) | ✅ **passed locally** (2026-12-24) | Started panel + agent + `quickstart-demo` app, health returned `{"ok":true,...}`, Ctrl-C/timeout cleanup stopped processes. |
| Generated systemd unit syntax (`systemd-analyze verify`) | ✅ verified locally | Rendered unit matching `common::systemd_unit()` for a demo app; `systemd-analyze verify` exited 0 with no warnings on systemd 255.4. |
| Full systemd backend runtime on a real host | ⏳ **pending external/root validation** | Requires a disposable VPS/VM with systemd and root to create `app-<name>` users, write `/etc/systemd/system/bindock-<name>.service`, start the service, and verify health + stop/start/rollback. Run `scripts/validate-systemd.sh` on such a host and open an issue/PR with results. |

**Honest status:** the systemd unit generation, quoting/escaping, user/ownership
logic, and service control code paths are implemented and covered by unit/tests
and syntax verification, but we have **not yet executed the full systemd backend
end-to-end on a real systemd host in this environment** (no root access here).
Do not treat the `systemd` backend as production-proven until that validation
is reported. The `process` backend is the tested developer/demo path.

## What was verified locally

A unit file shaped exactly like `common::systemd_unit()` was created with:

- `Type=simple`, `User=app-<name>`, `Group=app-<name>`
- `WorkingDirectory`/`ReadWritePaths` on the app `DATA_DIR`
- `ExecStart` pointing to `apps/<name>/current/app`
- `Environment=PORT/HOST/APP_NAME/DATA_DIR/HOME/BINDOCK_VERSION/PATH/VIRTUAL_ENV/BINDOCK_ENV_DIR/BINDOCK_FILES_DIR`
- `EnvironmentFile=apps/<name>/env.vars`
- `MemoryMax`, `CPUQuota`, `ProtectSystem=strict`, `ProtectHome=true`,
  `PrivateTmp=true`, `NoNewPrivileges=true`, `LimitNOFILE=4096`

Command:

```sh
systemd-analyze verify /tmp/bindock-validate-demo.service
# exit code 0 (Ubuntu 24.04, systemd 255.4)
```

## How to run the full systemd validation

On a **disposable** VPS/VM (Ubuntu 22.04/24.04 or Debian 12 recommended) as root:

```sh
git clone https://github.com/adambaylin21/BinDock.git
cd BinDock
cargo build --release --locked
sudo ./scripts/validate-systemd.sh ./target/release/bindock
```

The script creates a temporary validation home, a dedicated `bindock-validate`
panel user, a systemd unit `bindock-validate-demo.service`, and an
`app-validate-demo` user, then:

1. starts the agent with `--backend systemd`,
2. starts the panel as the unprivileged user,
3. declares and deploys the built-in `demo-app` binary,
4. checks `/health`, `systemctl is-active`, unit user/sandbox properties,
5. tests stop/start/rollback and cleans up.

Please report the full output (and any failures) in an issue or PR. Include OS
version, systemd version, VPS provider/architecture, and `journalctl -u
bindock-validate-demo.service` output if anything fails.

## Known limitations to validate

- Per-app `systemd` cgroup limits (`MemoryMax`, `CPUQuota`) enforcement.
- `ProtectSystem=strict` + `ReadWritePaths=DATA_DIR` write behavior.
- `EnvironmentFile` reading with secrets and special characters.
- `app-<name>` user creation/ownership when `useradd` uses `--user-group`.
- Restart/rollback behavior when a release exits immediately or ignores SIGTERM.
- Zone/architecture support: x86_64 release asset exists; aarch64 build is
  tracked as a good-first-issue.
