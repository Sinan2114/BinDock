# Contributing to BinDock

Thanks for considering a contribution! BinDock is a small, security-conscious
project; focused PRs, honest bug reports, docs fixes, and deployment recipes
are all valuable.

## Ways to contribute

- **Documentation:** fix unclear steps, add a deployment recipe, write a
  troubleshooting note.
- **Templates:** add an app template or `pack.toml` example under `templates/`.
- **Tests:** unit/integration tests for `common`, `manifest`, `pack`, `db`,
  `agent`, and the panel API.
- **UI:** accessibility, responsive fixes, clearer status display.
- **Bug reports:** include version/commit, backend (`process`/`systemd`), OS,
  reproduction steps, and logs with secrets removed.
- **Real-world validation:** run BinDock on a real systemd VPS and report
  results (see `docs/VALIDATION.md`).

Look for issues labeled `good first issue` or `help wanted`. For larger
changes, open an issue/discussion first so we can agree on the approach.

## Development setup

Requirements: Rust (stable), Linux, `sqlite3` not required (bundled), and for
the process backend no root/systemd is needed.

```sh
cargo test
cargo build --release
./scripts/smoke.sh
```

Run locally with the process backend:

```sh
./target/release/bindock init --home ./bindock-data
./target/release/bindock agent --home ./bindock-data --backend process &
./target/release/bindock panel --home ./bindock-data --listen 127.0.0.1:10099
```

Or use the one-command quickstart script: `./scripts/quickstart.sh`.

For systemd backend testing, use a disposable VM/container with systemd and
`root`; never test on a shared production host. See `scripts/validate-systemd.sh`.

## Coding guidelines

- Keep changes small and focused; one logical change per PR.
- Match the existing style in `src/` (no extra dependencies without a clear reason).
- **Security invariants:**
  - Never pass untrusted strings through a shell; use fixed argv/typed ops.
  - Never trust panel input in the agent; validate specs/pack/manifest on both sides.
  - Sanitize/validate names, versions, paths, args, env, and zip entries.
  - Do not log secrets or tokens; keep secret material `0600`.
- Update `README.md`, `docs/DEVELOPER-GUIDE.md`, or `CHANGELOG.md` when behavior changes.
- Add/extend tests for bug fixes and new features.

## Pull request checklist

- [ ] `cargo test` passes.
- [ ] `./scripts/smoke.sh` passes (when backend/API changed).
- [ ] No secrets, tokens, private paths, or temporary files committed.
- [ ] Docs/changelog updated (if user-visible).
- [ ] Security impact considered (see `SECURITY.md`).
- [ ] PR description explains **what**, **why**, and **how it was tested**.

## Commit messages

Short imperative summaries are preferred, e.g.:

- `Add Python zip-package template`
- `Fix env migration for legacy apps`
- `Document Caddy forward_auth setup`

## Reporting security issues

Do **not** open a public issue for vulnerabilities. Follow `SECURITY.md`.

## Community

Be respectful and constructive; see `CODE_OF_CONDUCT.md`. New contributors:
introduce yourself in Discussions and pick a `good first issue`.
