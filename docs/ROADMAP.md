# BinDock Roadmap

This is a living roadmap; priorities are shaped by user feedback, security
reports, and real-world validation. Look for issues labeled `good first issue`
or `help wanted` to contribute.

## Now — v0.1.x hardening & community foundation

- Add LICENSE, security policy, contributing guide, code of conduct, issue/PR templates.
- Add CI (unit tests + smoke test) and release workflow (Linux binaries + SHA256SUMS).
- Validate the systemd backend end-to-end on a real VPS (`scripts/validate-systemd.sh`) and publish results.
- One-command local quickstart (`scripts/quickstart.sh`) and prebuilt binary install script.
- Docs: 5-minute quickstart, upgrade/migration notes, systemd validation report, packaging guide.
- Seed good-first-issues, templates, and issue labels.

## Next — v0.2 (activation & reliability)

- One-command `bindock quickstart` alias / top-level demo mode.
- aarch64 Linux release binaries (tracked issue).
- Python zip-package template and more deployment recipes (Caddy, Tailscale, backup/restore).
- UI improvements: dependency/deps display, logs filtering, copy-to-clipboard, theme refinements.
- More tests: `run_timeout` behavior, zip extraction limits, legacy env migration, panel API auth scopes.
- Real-world case studies and showcase page.

## Later — v0.3 / v0.4

- Better backup/restore guidance and optional backup hooks (restic example).
- Multi-app dashboard/monitoring polish; optional opt-in anonymized usage stats (privacy-first, off by default).
- Packaging/check schema docs and more allowed verification patterns.
- Optional paid support / hosting model investigation (never paywalling core security/deploy features).

## Out of scope for now

- Kubernetes replacement / multi-node orchestration.
- Replacing Docker for large teams or existing container workloads.
- Paid ads before product adoption and funding/sponsor support.
- Enterprise SSO/RBAC/audit export until adoption justifies a second maintainer.
