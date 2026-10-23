#!/usr/bin/env bash
# Build a TouchBind AppImage (Linux x86_64).
# Usage:  packaging/linux/appimage.sh [version]
# Requires: cargo build --release already done (target/release/touchbind), curl, xorriso not needed.
set -euo pipefail

cd "$(dirname "$0")/../.."   # repo root

VER="${1:-${APP_VERSION:-0.1.0}}"
OUT_NAME="TouchBind-v${VER}-linux-x86_64.AppImage"

if [[ ! -f target/release/touchbind ]]; then
  echo "error: target/release/touchbind not found — run 'cargo build --release' first" >&2
  exit 1
fi

rm -rf AppDir
mkdir -p AppDir/usr/bin \
         AppDir/usr/share/applications \
         AppDir/usr/share/icons/hicolor/256x256/apps

cp target/release/touchbind AppDir/usr/bin/touchbind
cp packaging/linux/touchbind.desktop AppDir/usr/share/applications/touchbind.desktop
# AppImage icon convention: usr/share/icons + top-level .DirIcon
cp assets/tray.png AppDir/usr/share/icons/hicolor/256x256/apps/touchbind.png
cp AppDir/usr/share/icons/hicolor/256x256/apps/touchbind.png AppDir/.DirIcon

# linuxdeploy bundles the shared libraries the binary links (X11/winit runtime deps)
if [[ ! -x build/linuxdeploy-x86_64.AppImage ]]; then
  mkdir -p build
  curl -L --fail -o build/linuxdeploy-x86_64.AppImage \
    https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-x86_64.AppImage
fi
chmod +x build/linuxdeploy-x86_64.AppImage

# Keep FUSE-free in CI: extract and run with --appimage-extract-and-run
export APPIMAGE_EXTRACT_AND_RUN=1
./build/linuxdeploy-x86_64.AppImage --appimage-extract-and-run \
  --appdir AppDir \
  --desktop-file AppDir/usr/share/applications/touchbind.desktop \
  --icon-file AppDir/usr/share/icons/hicolor/256x256/apps/touchbind.png \
  --output appimage

# linuxdeploy names the output after the desktop entry id (touchbind.AppImage):
# rename whatever *.AppImage appeared in the repo root to the release name
shopt -s nullglob
built=(*.AppImage)
if (( ${#built[@]} == 0 )); then
  echo "error: linuxdeploy produced no AppImage" >&2
  exit 1
fi
for f in "${built[@]}"; do
  [[ "$f" == "$OUT_NAME" ]] && continue
  mv -f "$f" "$OUT_NAME"
done
shopt -u nullglob

if [[ ! -f "$OUT_NAME" ]]; then
  echo "error: $OUT_NAME missing after rename" >&2
  exit 1
fi
echo "built $OUT_NAME"
