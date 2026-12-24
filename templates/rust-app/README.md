# BinDock Module template — Rust

Minimal Rust app that follows the BinDock contract (see
`../../docs/DEVELOPER-GUIDE.md`):

- Reads `HOST`/`PORT`/`DATA_DIR`/`APP_NAME`/`BINDOCK_VERSION` from env.
- `GET /health` returns 200, logs to stdout, exits cleanly on SIGTERM.

## Usage

1. Rename the package in `Cargo.toml` and `name` in `bindock.toml`.
2. Write your real logic in `src/main.rs` (add axum/tokio if needed).
3. Build with `./build.sh`.
4. Import the manifest + deploy: see the Developer Guide, "Steps" section.
