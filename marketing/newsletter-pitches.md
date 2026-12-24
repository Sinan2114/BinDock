# Tech newsletter / launch-newsletter pitches

**Status as of 2026-12-24.** Use the repo link `https://github.com/adambaylin21/BinDock`, docs `https://adambaylin21.github.io/BinDock/`, release `https://github.com/adambaylin21/BinDock/releases/tag/v0.1.0`. Always mention the honest systemd validation status.

## Submitted / done

| Newsletter / directory | Audience | How | Status |
|---|---|---|---|
| **Self-Host Weekly (selfh.st)** | 35k+ self-hosters | Public form `https://selfh.st/submit/` (`kind: project`, Type: Launch) | ✅ Submitted 2026-12-24 (`HTTP 201 {"ok":true}`); project launch queue, review by editor. |
| **Top Self Hosted** | Self-hosted app directory (form feeds listings) | Public form `https://www.topselfhosted.com/submit/` | ✅ Submitted 2026-12-24 (302 → `/submit/thanks/`), repo + note, no email provided. |
| **awesome-paas** (not a newsletter, but strong self-hosted PaaS list) | PaaS/self-hosters | PR https://github.com/debarshibasak/awesome-paas/pull/167 | Open PR. |

## Email / account-only newsletters — ready to send by maintainer

These require the maintainer's own email or account. **SRE Weekly explicitly says agent-written submissions are usually left unread**, so send personally from your own mailbox.

### 1. Console.dev — weekly devtools newsletter (30k+)
- Selection criteria: https://console.dev/selection-criteria
- Submit: email **hello@console.dev** (no form). Favors developer tools with self-service try, good docs, active maintenance; betas/pre-1.0 section.
- BinDock fit: pre-1.0, developer tool, MIT, CLI/panel + docs + quickstart.

**Subject:** BinDock — no-Docker mini-PaaS for small VPS (Rust, v0.1.0)

> Hi Console team,
>
> I'd like to suggest BinDock for review/betas: a no-Docker mini-PaaS for small VPS instances (1 vCPU / 2 GB). One Rust binary gives developers a web panel + REST API/MCP, a root host agent over a Unix socket, per-app systemd sandboxing, health-gated deploys with automatic rollback, encrypted secrets, scoped tokens, and zip package dependency declarations (apt/pip in a per-app venv).
>
> - Repo: https://github.com/adambaylin21/BinDock (MIT)
> - Docs/quickstart: https://adambaylin21.github.io/BinDock/
> - Release: https://github.com/adambaylin21/BinDock/releases/tag/v0.1.0
> - 60s local demo: `git clone … && cargo build --release && ./scripts/quickstart.sh`
>
> Honest status: unit tests and process-backend smoke tests pass; systemd unit syntax is verified, full root systemd runtime validation on a real VPS is in progress (see docs/VALIDATION.md). It is not a Docker/Kubernetes replacement — it targets a few small binary apps on one tiny VPS.
>
> Thanks for taking a look,
> [Name]

### 2. Changelog News — developer news newsletter/podcast
- Submit: https://changelog.com/news/submit (requires free Changelog account/sign-in; URL + title + "What's interesting about it?").
- Rules: own open-source work is welcome; no how-to/tutorial/commercial pitches.

**URL:** https://github.com/adambaylin21/BinDock/releases/tag/v0.1.0
**Title:** BinDock v0.1.0 — no-Docker mini-PaaS for small VPS

**What's interesting about it?**

> BinDock is an MIT-licensed Rust tool for running a handful of tiny binary apps on a single 1 vCPU / 2 GB VPS without Docker. It pairs an unprivileged web panel (axum + SQLite + REST/MCP) with a root host agent over a Unix socket that only accepts typed, allowlisted ops — no shell strings. Each app gets a dedicated systemd user/unit with ProtectSystem=strict, PrivateTmp, NoNewPrivileges, MemoryMax/CPUQuota, health-gated deploys with auto-rollback, encrypted env secrets, scoped API tokens, and zip packages with declared apt/pip dependencies in a per-app venv. v0.1.0 includes a 60-second local quickstart; full systemd root validation on a real VPS is still being collected (docs/VALIDATION.md).

### 3. SRE Weekly — reliability/operations newsletter
- Submit: email **lex@sreweekly.com** from your own address (see https://sreweekly.com/about-sre-weekly-2/). The editor says agent-written submissions usually go unread; send personally. No pre-release/embargoed content; a reliability/operations write-up fits better than a pure product announcement.
- Better angle: write a short post about the systemd-sandbox + rollback design (link to `docs/VALIDATION.md` and `https://adambaylin21.github.io/BinDock/blog/when-systemd-is-enough.html`).

**Subject:** Suggestion for SRE Weekly: systemd sandbox + rollback deploy pattern for tiny VPS

> Hi Lex,
>
> A suggestion for SRE Weekly: I wrote up BinDock (MIT, Rust), a small no-Docker deployment manager for 1 vCPU / 2 GB VPS. The reliability angle is per-app systemd sandboxing (dedicated app users, ProtectSystem=strict, MemoryMax/CPUQuota), health-gated releases and automatic rollback, plus an unprivileged panel/root-agent boundary over a Unix socket.
>
> Write-up: https://adambaylin21.github.io/BinDock/blog/when-systemd-is-enough.html
> Source: https://github.com/adambaylin21/BinDock
> Validation status (honest): unit tests/smoke pass; systemd runtime validation on a real VPS is in progress: https://github.com/adambaylin21/BinDock/blob/main/docs/VALIDATION.md
>
> No worries if it's not a fit — thanks for the newsletter.
>
> [Name]

### 4. DevOps'ish — weekly cloud native/DevOps newsletter
- Contact: https://devopsish.com/contact/ (form has hCaptcha; email required) or social DMs.
- Keep it short; link to the guide/release, not a sales pitch.

**Subject:** Tip: no-Docker mini-PaaS for tiny VPS (Rust + systemd)

> Hi Chris,
>
> A possible link for DevOps'ish: BinDock, an MIT Rust project that runs small binary apps on a 1 vCPU / 2 GB VPS with systemd sandboxes, health-gated rollback deploys, encrypted secrets, scoped tokens and a zip dependency-pack model — no container runtime.
>
> Guide: https://adambaylin21.github.io/BinDock/blog/without-docker.html
> Repo/release: https://github.com/adambaylin21/BinDock/releases/tag/v0.1.0
> Status: tests/smoke pass; systemd real-VPS validation pending (docs/VALIDATION.md).
>
> Thanks, [Name]

### 5. This Week in Rust — Projects/Tooling section
- **Do not open a PR for project updates:** TWiR stopped accepting PR submissions for Projects/Tooling (issue #8575); editors pick from r/rust posts.
- Action: post the project to **r/rust** (follow subreddit self-promo/content rules; include technical details, not just a link) and tag @ThisWeekInRust on Mastodon / @thisweekinrust.bsky.social on Bluesky.

**r/rust post (draft):**

**Title:** BinDock: a Rust panel + root agent (Unix socket, typed ops) for no-Docker mini-apps on tiny VPS

**Body:**

> I've been building BinDock in Rust: one binary with an axum panel (SQLite WAL, embedded UI, REST + read-only MCP) and a root host agent over a Unix socket. The agent accepts typed allowlisted ops only (no shell strings), re-validates every app spec, generates hardened systemd units, and handles zip/dependency installs with strict validation, timeouts and process-group cleanup.
>
> v0.1.0 has unit tests for validation/crypto/pack/zip and a process-backend end-to-end smoke test; systemd unit syntax is verified with systemd-analyze verify, while full root runtime validation on a real VPS is still pending (docs/VALIDATION.md).
>
> Feedback on the agent protocol/auth (socket 0660 owned by panel user + SO_PEERCRED), systemd hardening, and zip/dep safety is welcome. Repo: https://github.com/adambaylin21/BinDock — quickstart: https://adambaylin21.github.io/BinDock/quickstart.html

### 6. Hacker Newsletter — curated from Hacker News
- No direct submission form; links are hand-picked from HN. Get a good Show HN post first (see `marketing/launch-kit.md`), then Hacker Newsletter may pick it up. Do not pitch directly.

## Checked and skipped (dead / closed / wrong audience)

| Newsletter | Reason |
|---|---|
| Ops in Dev Newsletter (`opsindev.news`) | Archive last updated 2024; Buttondown disabled after 2024-03 (newsletter discontinued). |
| Platform Weekly (`platformweekly.com/contribute`) | Returns HTTP 404/Substack 404; no active contribution page. |
| Rust Weekly (`rustcn-org/rust-weekly`) | Last issue/commit 2022; inactive. |
| Web Tools Weekly | Submission closed until new year (per Dec 2026 check). |
| PyCoder's Weekly | Python-specific; BinDock is Rust. |
| TLDR / The Rundown / Superhuman AI | Paid sponsorship only; no free editorial project submission. |
| KubeWeekly / KubeThings | Kubernetes-centric; BinDock is explicitly non-Kubernetes, weak fit. |
| Hacker Newsletter | Curation from HN only; no submission form. |

## Before sending any email

1. Send from the maintainer's own email address (not an agent/automation).
2. Blur/omit admin tokens; link to public docs, not private dashboards.
3. Keep the honest validation status in the message; don't claim systemd runtime validation is complete.
4. Log date/sent/response in this file.
