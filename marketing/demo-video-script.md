# 60–90s demo video script & storyboard

**Goal:** Show a real BinDock panel with a real quickstart demo, on a 1 vCPU VPS.

**Status:** storyboard/script ready; actual recording + upload to YouTube requires a screen recorder/browser and the maintainer's YouTube account. The static terminal/dashboard visual is `docs/assets/demo.svg`.

## Shot list (60–90s, no voice or light narration)

| Time | Visual | Caption / text |
|---|---|---|
| 0:00–0:06 | GitHub README top / BinDock logo | “Run multiple mini-apps on a tiny VPS. No Docker.” |
| 0:06–0:16 | Terminal: `cargo build --release && ./scripts/quickstart.sh` (or release install) | “One Rust binary. Panel + hardened agent.” |
| 0:16–0:28 | Terminal output: panel URL, admin token, health JSON | “60-second local quickstart — no root needed.” |
| 0:28–0:45 | Browser: panel dashboard → Applications table with `quickstart-demo` running, CPU/RAM/Swap/Disk cards | “Web panel: host + app resources, deploy status.” |
| 0:45–0:58 | Browser: Declare app form → deploy raw binary or zip → health gate/rollback response | “Health-gated deploys with automatic rollback.” |
| 0:58–1:10 | Terminal: show `GET /api/apps/my-app/unit` with `User=app-my-app`, `ProtectSystem=strict`, `MemoryMax`; maybe `document` | “Per-app systemd sandbox: own user, limits, DATA_DIR only.” |
| 1:10–1:22 | Terminal/browser: `pack.toml` dependency plan 428 → confirm plan_hash → deployed | “Zip packages with declared apt/pip deps — admin-approved plan.” |
| 1:22–1:30 | End card: repo URL, MIT license, “systemd runtime validation in progress — try it on a disposable VPS” | “github.com/adambaylin21/BinDock — MIT” |

## Recording steps (when a machine with browser + recorder is available)

1. On a clean Ubuntu 22.04/24.04 VPS or local VM with browser:
   ```sh
   git clone https://github.com/adambaylin21/BinDock.git && cd BinDock
   cargo build --release && ./scripts/quickstart.sh
   ```
   (Or run `deploy/install.sh` on a disposable VPS for the systemd path once validated.)
2. Record terminal at 1440x900 or 1920x1080; browser window at 1440x900 zoomed 100–110%.
3. Keep tokens blurred/fake in the video (never show a real admin token tied to a public host).
4. Export MP4 1080p under 90s; upload to YouTube as unlisted/public with title:
   `BinDock — no-Docker mini-PaaS for tiny VPS (60s demo)`.
5. Embed in README (`[Video demo](...)`) and `docs/index.html` near the hero.

## Short clips for social (from the same recording)

- 15s: quickstart terminal + health JSON
- 15s: dashboard metrics + Applications table
- 15s: systemd unit preview (`User=app-...`, `ProtectSystem=strict`, `MemoryMax`)
- 15s: zip deploy with dependency plan_hash confirmation
