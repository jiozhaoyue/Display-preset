#!/usr/bin/env bash
# Build a portable Linux tar.gz for Display Rig.
# Usage: packaging/linux/package.sh [version]
set -euo pipefail

cd "$(dirname "$0")/../.."

VER="${1:-${APP_VERSION:-0.3.3}}"
NAME="DisplayRig-v${VER}-linux-x86_64"

if [[ ! -f target/release/display-rig ]]; then
  echo "error: target/release/display-rig not found — run 'cargo build --release' first" >&2
  exit 1
fi

rm -rf "dist/$NAME" "dist/$NAME.tar.gz"
mkdir -p "dist/$NAME"

cp target/release/display-rig "dist/$NAME/"
cp packaging/linux/display-rig.desktop "dist/$NAME/"
cp packaging/linux/display-rig.service "dist/$NAME/"
cp assets/tray.png "dist/$NAME/display-rig.png"
cp LICENSE NOTICE README.md "dist/$NAME/"

tar -C dist -czf "dist/$NAME.tar.gz" "$NAME"
echo "built dist/$NAME.tar.gz"
