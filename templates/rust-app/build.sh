#!/bin/sh
# Build release binary. Uses the workspace portable toolchain if present.
set -eu
cd "$(dirname "$0")"
if [ -d "$HOME/workspace/tools/cargo" ]; then
  export RUSTUP_HOME="$HOME/workspace/tools/rustup"
  export CARGO_HOME="$HOME/workspace/tools/cargo"
  export PATH="$HOME/workspace/tools/cargo/bin:$PATH"
fi
cargo build --release --offline
echo "binary: target/release/my-app"
ls -lh target/release/my-app
