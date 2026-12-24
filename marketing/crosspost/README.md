# Cross-post drafts (dev.to / Hashnode)

Publishing to dev.to/Hashnode requires the maintainer's account/API key (not
configured in the repo). Use the canonical GitHub Pages posts:

- **#1 Deploy multiple mini-apps on a $4 VPS without Docker**
  - Canonical: https://adambaylin21.github.io/BinDock/blog/without-docker.html
  - Source: `docs/blog/without-docker.html`
  - Tags: selfhosted, linux, systemd, devops
- **#2 When systemd + one binary is enough (and when it isn’t)**
  - Canonical: https://adambaylin21.github.io/BinDock/blog/when-systemd-is-enough.html
  - Source: `docs/blog/when-systemd-is-enough.html`
  - Tags: architecture, systemd, docker, devops
- **#5 BinDock vs Docker Compose, Coolify, Dokku and PM2**
  - Canonical: https://adambaylin21.github.io/BinDock/blog/vs-docker-compose-coolify-dokku-pm2.html
  - Source: `docs/blog/vs-docker-compose-coolify-dokku-pm2.html`
  - Tags: selfhosted, docker, comparison, vps

## How to publish

1. Copy the article body into dev.to/Hashnode.
2. Set the canonical URL to the GitHub Pages URL above (so SEO stays on the
   project site).
3. Add the same title/description, and link to the repo/quickstart in the intro.
4. Put the published URL back into `docs/index.html` / README or a social post.

No credentials are stored in this repo; the maintainer publishes manually (or
wires an API token via GitHub Actions secrets once Actions is enabled).
