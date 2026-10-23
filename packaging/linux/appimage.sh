#!/usr/bin/env bash
# Build a Display Rig AppImage (Linux x86_64).
# Usage: packaging/linux/appimage.sh [version]
# Requires: cargo build --release already done, curl, linuxdeploy.
set -euo pipefail

cd "$(dirname "$0")/../.."

VER="${1:-${APP_VERSION:-0.1.0}}"
OUT_NAME="DisplayRig-v${VER}-linux-x86_64.AppImage"

if [[ ! -f target/release/display-rig ]]; then
  echo "error: target/release/display-rig not found — run 'cargo build --release' first" >&2
  exit 1
fi

rm -rf AppDir
mkdir -p AppDir/usr/bin \
         AppDir/usr/share/applications \
         AppDir/usr/share/icons/hicolor/256x256/apps

cp target/release/display-rig AppDir/usr/bin/display-rig
cp packaging/linux/display-rig.desktop AppDir/usr/share/applications/display-rig.desktop
cp assets/tray.png AppDir/usr/share/icons/hicolor/256x256/apps/display-rig.png
cp assets/tray.png AppDir/.DirIcon

if [[ ! -x build/linuxdeploy-x86_64.AppImage ]]; then
  mkdir -p build
  curl -L --fail -o build/linuxdeploy-x86_64.AppImage \
    https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-x86_64.AppImage
fi
chmod +x build/linuxdeploy-x86_64.AppImage

export APPIMAGE_EXTRACT_AND_RUN=1
./build/linuxdeploy-x86_64.AppImage --appimage-extract-and-run \
  --appdir AppDir \
  --desktop-file AppDir/usr/share/applications/display-rig.desktop \
  --icon-file AppDir/usr/share/icons/hicolor/256x256/apps/display-rig.png \
  --output appimage

shopt -s nullglob
built=(*.AppImage)
if (( ${#built[@]} == 0 )); then
  echo "error: linuxdeploy produced no AppImage" >&2
  exit 1
fi
for file in "${built[@]}"; do
  [[ "$file" == "$OUT_NAME" ]] && continue
  mv -f "$file" "$OUT_NAME"
done
shopt -u nullglob

[[ -f "$OUT_NAME" ]] || { echo "error: $OUT_NAME missing" >&2; exit 1; }
echo "built $OUT_NAME"
