#!/bin/sh
# Download and install a prebuilt BinDock release binary with SHA256 verification.
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/adambaylin21/BinDock/main/scripts/install-release.sh | sh
#   BINDOCK_VERSION=v0.1.0 ./scripts/install-release.sh
#   BINDOCK_INSTALL_DIR=/usr/local/bin sudo ./scripts/install-release.sh
set -eu

REPO=${BINDOCK_REPO:-adambaylin21/BinDock}
VERSION=${BINDOCK_VERSION:-latest}
INSTALL_DIR=${BINDOCK_INSTALL_DIR:-$HOME/.local/bin}

arch=$(uname -s)/$(uname -m)
case "$arch" in
  Linux/x86_64|Linux/amd64) ASSET="bindock-linux-x86_64" ;;
  Linux/aarch64|Linux/arm64) ASSET="bindock-linux-aarch64" ;;
  *) echo "Unsupported platform: $arch (Linux x86_64/aarch64 only)" >&2; exit 1 ;;
esac

if [ "$VERSION" = "latest" ]; then
  BASE="https://github.com/$REPO/releases/latest/download"
else
  BASE="https://github.com/$REPO/releases/download/$VERSION"
fi

if ! command -v curl >/dev/null 2>&1; then
  echo "curl is required" >&2
  exit 1
fi
if ! command -v sha256sum >/dev/null 2>&1; then
  echo "sha256sum is required for checksum verification" >&2
  exit 1
fi

TMP=$(mktemp -d "${TMPDIR:-/tmp}/bindock-install.XXXXXX")
trap 'rm -rf "$TMP"' EXIT

echo "Downloading $ASSET from $REPO ($VERSION)..."
if ! curl -fsSL "$BASE/$ASSET" -o "$TMP/$ASSET"; then
  echo "Download failed. No prebuilt asset for your platform/version yet? Use 'cargo build --release' or see releases." >&2
  exit 1
fi
curl -fsSL "$BASE/SHA256SUMS" -o "$TMP/SHA256SUMS"

expected=$(grep "  $ASSET\$" "$TMP/SHA256SUMS" | awk '{print $1}')
if [ -z "$expected" ]; then
  echo "Checksum entry for $ASSET not found in SHA256SUMS" >&2
  exit 1
fi
actual=$(sha256sum "$TMP/$ASSET" | awk '{print $1}')
if [ "$expected" != "$actual" ]; then
  echo "Checksum mismatch for $ASSET!" >&2
  echo "expected: $expected" >&2
  echo "actual:   $actual" >&2
  exit 1
fi

mkdir -p "$INSTALL_DIR"
install -m 0755 "$TMP/$ASSET" "$INSTALL_DIR/bindock"
echo "Installed $INSTALL_DIR/bindock (checksum verified)"
echo "Add $INSTALL_DIR to PATH if needed, then run: bindock --help"
