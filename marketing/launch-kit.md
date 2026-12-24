# BinDock Launch Kit (Q1)

Use this kit for the coordinated launch wave. Read `docs/VALIDATION.md` first:
always describe the systemd runtime validation status honestly.

**Primary link:** https://github.com/adambaylin21/BinDock
**Docs site:** https://adambaylin21.github.io/BinDock/
**Release:** https://github.com/adambaylin21/BinDock/releases/tag/v0.1.0
**Positioning line:** *The no-Docker mini-PaaS for small VPS: one Rust binary, systemd sandbox per app, rollback deploys, secrets, tokens, and dependency packs.*

---

## Launch checklist (before posting anything)

- [ ] `LICENSE` (MIT), `SECURITY.md`, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md` on `main`.
- [ ] README hero + `docs/assets/demo.svg` visible; quickstart commands tested (`./scripts/quickstart.sh`).
- [ ] Release `v0.1.0` has `bindock-linux-x86_64` + `SHA256SUMS`; `scripts/install-release.sh` tested.
- [ ] `cargo test` (15 passed) and `scripts/smoke.sh` (passed) results are current.
- [ ] `docs/VALIDATION.md` accurately states: unit syntax verified; full root systemd runtime **pending community/VPS validation**.
- [ ] Good-first-issues seeded (18 open issues) and Discussions enabled.
- [ ] Founder available for 3–4 hours after posting to reply to comments.
- [ ] No secrets in repo/history; no inflated benchmark claims.
- [ ] Optional hosted demo is live OR the post clearly says “local quickstart, no public demo yet”.

---

## Show HN

**Title (<=80 chars):**
> Show HN: BinDock – a no-Docker mini-PaaS for tiny VPS (Rust + systemd)

**URL:** https://github.com/adambaylin21/BinDock

**First comment (post immediately after submitting):**

> Hi HN — I built BinDock because I wanted a clean way to run a handful of tiny binary apps on a 1 vCPU / 2 GB VPS without running Docker or hand-writing systemd units for every service.
>
> What it does today:
> - one Rust binary with two modes: an unprivileged web panel (axum + SQLite) and a root host agent over a Unix socket with typed allowlisted ops (no shell strings);
> - deploys with sha256, immutable release dirs, health gate, automatic rollback; raw binaries or zip packages with `files/**` and a `pack.toml` for declared apt/pip deps + verification-only checks (admin plan_hash confirmation);
> - per-app systemd sandbox: dedicated `app-<name>` user, ProtectSystem=strict, PrivateTmp, NoNewPrivileges, MemoryMax/CPUQuota, writes only to DATA_DIR;
> - encrypted env secrets, scoped hashed tokens, app tokens for Caddy forward_auth, audit log, metrics dashboard, read-only MCP.
>
> What is NOT done/verified yet (please read docs/VALIDATION.md):
> - systemd unit generation/escaping is unit-tested and syntax-verified on systemd 255, but full root runtime validation on a real VPS is still being collected — the process backend is the tested local/demo path;
> - no Docker replacement for multi-service stacks or multi-node orchestration; it is deliberately single-box and binary-oriented;
> - no automatic Caddy/HTTPS or backup automation yet.
>
> Quickstart (no root, process backend):
> `git clone … && cargo build --release && ./scripts/quickstart.sh`
>
> I would love feedback on the security model (panel/agent boundary, systemd unit hardening, zip/dependency install flow) and whether the tiny-VPS/no-Docker niche is useful to you. Issues/good-first-issues are open on GitHub.

**Reply guidelines:**
- Thank critics; ask what stack/VPS they run; never argue “Docker is bad” — say when Docker/Compose is the better choice.
- If someone reports a bug, ask for OS/systemd version/logs (redacted) and open an issue.
- Be explicit about validation status; do not claim production-proven systemd backend.

---

## Reddit

### r/selfhosted (showcase + lessons, not drive-by link)

**Title:** I built a no-Docker mini-PaaS for tiny VPS: one Rust binary, systemd sandbox per app, rollback deploys

**Body:**

> I run several small internal tools on a 1 vCPU / 2 GB VPS and got tired of either writing systemd units by hand or pulling in a container stack for three tiny binaries. So I built BinDock (MIT, Rust).
>
> It gives you a web panel + REST API/MCP, automatic ports (10100–10999), health-gated deploy with auto-rollback, encrypted env/secrets, scoped tokens, audit/metrics, and per-app systemd units with a dedicated `app-<name>` user and `ProtectSystem=strict`/`PrivateTmp`/`MemoryMax`/`CPUQuota`.
>
> It also supports zip packages with optional `pack.toml` (apt packages, pinned pip into a per-app venv, verification-only check commands) — dependency installs need an admin token and confirmation of a plan hash.
>
> Honest limitations: single-box only; no multi-node/K8s; no automatic Caddy/backups yet; systemd unit syntax is verified but full root runtime validation on a real VPS is still pending (I’m collecting reports via `scripts/validate-systemd.sh`). Local demo uses the process backend.
>
> Repo + 5-min quickstart: https://github.com/adambaylin21/BinDock
>
> Would this replace your setup? What would make you switch or bounce? Happy to answer questions about the systemd hardening or security model.

### r/rust (technical architecture)

**Title:** BinDock: a Rust panel + root agent (Unix socket, typed ops) for no-Docker mini-apps on tiny VPS

**Body:**

> I’ve been building BinDock in Rust: a single binary with an axum panel (SQLite WAL, embedded UI, REST + read-only MCP) and a root host agent over a Unix socket. Agent accepts typed allowlisted ops only (no shell strings), validates app specs itself, generates hardened systemd units, and handles zip/dependency installs with strict validation and timeouts.
>
> Current v0.1.0 has tests for validation/crypto/pack/zip and a process-backend end-to-end smoke test; systemd unit syntax is verified but full root runtime validation is still pending (docs/VALIDATION.md). Feedback on the agent protocol/auth (`SO_PEERCRED`, socket 0660 owned by panel user), systemd unit generation, and zip/dep safety is very welcome.
>
> Repo: https://github.com/adambaylin21/BinDock

### r/linuxadmin or r/devops (systemd sandbox/rollback angle)

**Title:** systemd as supervisor for tiny apps: per-app user, ProtectSystem/PrivateTmp/limits, rollback deploys without Docker

**Body:** Lead with the systemd unit approach and tradeoffs (why not containers, what fails, validation status). Link to the “When systemd is enough” guide and repo; ask for review of unit hardening/validation script. Do not cross-post identical body; tailor.

---

## Lobsters

**Title:** BinDock – a no-Docker mini-PaaS for small VPS (Rust, systemd sandbox)
**Tags:** devops, rust, linux
**Comment:** short technical note on architecture + explicit limitations + link to validation report; ask for feedback on systemd hardening.

---

## Product Hunt (second wave, 1–2 weeks after HN/Reddit)

**Tagline:** The no-Docker mini-PaaS for tiny VPS.
**Description:** Run multiple small binary apps on a 1 vCPU VPS with a web panel, hardened systemd sandboxes, health-gated rollback deploys, encrypted secrets, scoped tokens, and dependency packs — one Rust binary, no container runtime.
**First comment:** Founder story + demo GIF + honest limitations + ask questions. Link to `docs/VALIDATION.md` and quickstart.

---

## FAQ (use in comments and posts)

**Is this a Docker replacement?**
No. It is for the narrower case of a few small single-binary apps on one tiny VPS. Use Docker/Compose/Kubernetes for multi-service stacks, image portability, or multi-node scheduling.

**Is systemd backend tested?**
Unit generation/escaping is unit-tested and syntax-verified with `systemd-analyze verify` (Ubuntu 24.04/systemd 255, exit 0). Full root runtime validation on a real VPS is still being collected — see `docs/VALIDATION.md` and `scripts/validate-systemd.sh`. The process backend is tested end-to-end with `scripts/smoke.sh`.

**How does dependency install stay safe?**
Zip entries are validated (no traversal/symlinks/duplicates, bounded real decompression). Any non-empty `pack.toml` (apt/pip/check) needs an admin token + `plan_hash` confirmation bound to app+version+pack+body. `[check]` is verification-only (bare program + simple `--flags`; shells/interpreters/paths rejected) and runs as the unprivileged app user.

**Does it run on aarch64?**
Not in v0.1.0 release assets yet (tracked good-first-issue). Build from source or watch for the next release.

**Can I see a hosted demo?**
Not yet in v0.1.0; `./scripts/quickstart.sh` gives a local demo in under a minute. A hosted read-only demo is on the roadmap.

**Is it free?**
MIT. No paywall of core security/deploy features; future sustainability via sponsors/grants/support, decided openly.

---

## Five DM / outreach templates

**1. Newsletter editor (self-hosting/Linux/Rust)**
> Subject: Story pitch: no-Docker mini-PaaS for tiny VPS (Rust + systemd)
>
> Hi [Name], I’m the maintainer of BinDock, an MIT-licensed Rust project that runs small binary apps on a 1 vCPU/2 GB VPS with systemd sandboxes and rollback deploys — no Docker. It might fit your readers who self-host on small VPS/homelabs.
>
> Quick facts: one Rust binary (panel + root agent), hardened systemd units, encrypted secrets/scoped tokens, zip packages with declared deps. Honest status: process backend tested; systemd runtime validation on a real VPS is in progress.
>
> 60s demo/quickstart: https://github.com/adambaylin21/BinDock — happy to send a tailored write-up or answer questions. Thanks!

**2. YouTube creator (self-hosting/Linux)**
> Hi [Name], I liked your video on [topic]. I built BinDock, a no-Docker mini-PaaS for tiny VPS — one binary, systemd per-app sandbox, rollback deploys, zip dependency packs. Would a short walkthrough (“deploy 3 mini-apps on a $4 VPS without Docker”) fit your channel? Repo + quickstart here: …; no obligation, happy to provide demo assets or answer technical questions.

**3. Self-hosting blog / writer**
> Hi [Name], I’m reaching out about BinDock (MIT, Rust): a small-VPS/no-Docker alternative to Compose for single-binary mini-apps. I wrote an honest comparison vs Docker Compose/Coolify/Dokku/PM2 and a systemd validation report. If useful for your readers, I can provide an exclusive angle or data from early users. Link: …

**4. Rust community / meetup organizer**
> Hi [Name], would a short talk on “Rust + systemd as a tiny PaaS: panel/agent over Unix socket, hardening, and lessons from building a no-shell-string control plane” fit your meetup? I can do a 20–30 min technical talk with live local demo. Repo: …

**5. Self-hosting/homelab Discord moderator**
> Hi mods — I’m the maintainer of BinDock, an MIT no-Docker mini-PaaS for small VPS. Would it be okay to share in #showcase or #projects if I answer questions and follow your self-promo rules? Happy to stick to one post and not spam; repo/quickstart: …

---

## Comment playbook

- **“Why not Docker?”** → “Docker/Compose is often the right call. BinDock targets a narrower case: a few tiny single binaries on one tiny VPS where running a container runtime feels heavier than the apps.”
- **“systemd backend untested?”** → “Correct, and we say so in docs/VALIDATION.md. Unit syntax is verified; full VPS runtime validation is pending — the script is in scripts/validate-systemd.sh. We’d love a report from your VPS.”
- **“Security concerns?”** → Walk through trust boundaries and invite private report via SECURITY.md; never ask for exploit details in public.
- **“Will you add Kubernetes/multi-node/plugins?”** → “Not in the current scope; single-box is deliberate. Tell us your use case in Discussions.”
- **Bug report** → Ask for OS/systemd/backend/logs (redacted), open an issue, fix quickly if reproduced.

## Metrics to check 48h after each post

- repo views → stars, clones, release downloads, quickstart/README clicks (UTM links on site)
- comments sentiment/questions (log top 5 objections to FAQ)
- issues/Discussions opened, contributors
- hosted demo / docs traffic if available
