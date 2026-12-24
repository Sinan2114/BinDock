# Directory & newsletter submissions

## selfh.st — submitted ✅ (2026-12-24)

- Form: https://selfh.st/submit/
- Category: **My Project** (`kind: project`)
- Name: BinDock
- Link: https://github.com/adambaylin21/BinDock
- Type: Launch
- AI-written code disclosure: `some`
- Description: no-Docker mini-PaaS for small VPS (Rust + systemd), MIT, v0.1.0 + website/docs link.
- Endpoint response: `HTTP 201 {"ok":true}` ("Every submission is read, but not all are featured.")
- Note: submission was sent without an email because the form's email field is optional; follow-up/contact can happen through GitHub.

## awesome-selfhosted — NOT submitted (does not qualify yet + human-only rule)

Checked `awesome-selfhosted/awesome-selfhosted-data` `CONTRIBUTING.md` (2026-12-24):

1. **Agent policy:** The repo explicitly says AI agents must not create/submit/modify issues or PRs on behalf of a user, must not write the entry text, and machine/LLM-generated contributions can result in a ban. A human maintainer must submit it themselves.
2. **Category exclusion:** "Software acts as a platform to build and deploy arbitrary applications (PaaS, 'serverless'...)" does **not qualify**; generic deployment automation is directed to `awesome-sysadmin`.
3. **Release age:** "Any software project you are adding was first released more than 4 months ago." v0.1.0 was released 2026-12-24, so the earliest date would be **2027-04-24** (and the entry would still need to fit a qualifying category).

### Better human-led options later

- **awesome-sysadmin** (`awesome-foss/awesome-sysadmin-data`) may fit deployment automation better than awesome-selfhosted; check its current CONTRIBUTING/PR template and submit as a human if appropriate.
- Re-check awesome-selfhosted after 2027-04-24 in case scope/category rules change; submit as the human maintainer only.

## Awesome-list PRs opened (2026-12-24)

| List | Category | PR | Status |
|---|---|---|---|
| `debarshibasak/awesome-paas` (629★, active) | Self-Hosted PaaS or PaaS emulated | https://github.com/debarshibasak/awesome-paas/pull/167 | Open |
| `awesome-rust-cloud-native/awesome-rust-cloud-native` (265★, active) | Applications and Services | https://github.com/awesome-rust-cloud-native/awesome-rust-cloud-native/pull/105 | Open |
| `seifrajhi/awesome-platform-engineering-tools` (682★) | Continuous Delivery → Deployment | https://github.com/seifrajhi/awesome-platform-engineering-tools/pull/196 | Open |

### Checked & skipped (eligibility/policy)

- `awesome-selfhosted/awesome-selfhosted-data` — AI agents may not submit; PaaS apps don't qualify; first release must be >4 months old (v0.1.0: 2026-12-24 → earliest 2027-04-24).
- `awesome-foss/awesome-sysadmin-data` — requires first release >12 months old (earliest 2027-12-24); one PR per item.
- `shospodarets/awesome-platform-engineering` — requires ≥50 stars or 5 public user feedbacks and ≥1 month in public use; brand-new products/Self-promo declined.
- `wmariuss/awesome-devops` — requires ≥100 stars and 6 months of history for open-source tools.
- `rootsongjc/awesome-cloud-native` — requires ≥50 stars, repo ≥90 days old, tagged release.
- `rust-unofficial/awesome-rust` — requires >50 stars or >2000 crates.io downloads (or equivalent popularity evidence).
- `Minh141120/awesome-homelab` — list is Kubernetes/GitOps-centric; BinDock is not a GitOps/K8s tool, so no fit.
- `seifrajhi/awesome-platform-engineering-tools` — submitted; note repo has 86 pre-existing `awesome-lint` errors unrelated to the added line.

## Tech newsletter pitches (2026-12-24)

Full drafts and eligibility notes: `marketing/newsletter-pitches.md`.

- **Self-Host Weekly (selfh.st)** — ✅ submitted via public form (project launch); `HTTP 201 {"ok":true}`.
- **Top Self Hosted** — ✅ submitted via public form (`302 /submit/thanks/`); directory listing.
- **Console.dev** — email-only (`hello@console.dev`); draft ready; maintainer must send from own mailbox.
- **Changelog News** — requires Changelog account sign-in; draft ready.
- **SRE Weekly** — email-only and explicitly says agent-written submissions are usually left unread; maintainer must send personally.
- **DevOps'ish** — contact form has hCaptcha/email; draft ready.
- **This Week in Rust** — no longer accepts project PRs; must post on r/rust (draft ready).
- Skipped: Ops in Dev (archived 2024), Platform Weekly (404/inactive), Rust Weekly rustcn (inactive since 2022), Web Tools Weekly (submissions closed), PyCoder's Weekly (Python-only), TLDR/Rundown/Superhuman (paid only), KubeWeekly/KubeThings (K8s-centric), Hacker Newsletter (curated from HN only, no form).
