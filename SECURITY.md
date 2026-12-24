# Security Policy

BinDock runs a privileged host agent that controls systemd units and per-app
system users, so security reports are taken seriously.

## Supported versions

| Version | Supported |
|---|---|
| `main` / latest release | ✅ |
| older releases | best effort only |

## Reporting a vulnerability

Please **do not open a public issue** for security vulnerabilities.

Use GitHub's private vulnerability reporting on this repository:
**Security → Report a vulnerability** (or open a private Security Advisory).
If that is unavailable, contact the maintainer privately via the GitHub
profile [@adambaylin21](https://github.com/adambaylin21).

Include:

- affected version/commit and backend (`systemd` or `process`),
- reproduction steps or proof-of-concept,
- impact assessment (what an attacker can achieve),
- suggested fix if you have one.

We aim to acknowledge reports within 72 hours and provide a remediation plan
within 7 days. Please allow a reasonable disclosure window while a fix is
prepared and released.

## Scope

In scope:

- privilege escalation from the `bindock` panel user or from an app user
  (`app-<name>`) to root/host/other apps,
- authentication/authorization bypass in panel tokens, `/auth/verify`, MCP,
  or the agent unix-socket protocol,
- command/unit injection, path traversal, zip-slip/zip-bomb, or unsafe
  dependency/check execution in `pack.toml`,
- secret disclosure (env secrets, master key, admin/API tokens, agent socket),
- denial-of-service issues reachable through the panel API or agent socket.

Out of scope / not vulnerabilities by design:

- an operator with the admin token or root on the host can install packages
  and manage apps — that is the intended trust model,
- `process` backend is for local development/testing only (no per-app OS
  sandbox; do not use it on an untrusted multi-tenant host),
- apps themselves are arbitrary code running as their dedicated user inside
  the systemd sandbox.

## Security model summary

- Panel: unprivileged user, binds localhost, tokens stored as SHA-256 hashes.
- Agent: root, unix socket `0660` owned by the panel user/group, peer
  credentials checked (`SO_PEERCRED`), allowlisted typed operations, no shell
  strings, app names/versions validated, systemd units re-validated and args
  escaped.
- Apps: dedicated `app-<name>` user, hardened unit (`ProtectSystem=strict`,
  `PrivateTmp`, `NoNewPrivileges`, `MemoryMax`, `CPUQuota`, write access only
  to `DATA_DIR`).
- Secrets: ChaCha20-Poly1305 with a 32-byte master key stored `0600`.
- Packages: zip entries validated (no traversal/symlinks/duplicates, size
  limits with real decompression accounting), `pack.toml` dependency/check
  plan requires admin scope + `plan_hash` confirmation, checks are
  verification-only and run as the app user.

See `README.md`, `docs/DEVELOPER-GUIDE.md`, and `docs/VALIDATION.md` for details.
