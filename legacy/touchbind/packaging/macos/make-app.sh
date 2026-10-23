#!/usr/bin/env bash
# Build a TouchBind.app bundle (macOS, unsigned) and zip it.
# Usage:  packaging/macos/make-app.sh [version]
# Requires: cargo build --release already done (target/release/touchbind)
set -euo pipefail

cd "$(dirname "$0")/../.."   # repo root

VER="${1:-${APP_VERSION:-0.1.0}}"
ARCH="$(uname -m)"   # arm64 / x86_64
APP="TouchBind.app"
ZIP_NAME="TouchBind-v${VER}-macos-${ARCH}.zip"

if [[ ! -f target/release/touchbind ]]; then
  echo "error: target/release/touchbind not found — run 'cargo build --release' first" >&2
  exit 1
fi

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

cp target/release/touchbind "$APP/Contents/MacOS/touchbind"

# Icon: convert png -> icns when tooling is available (best effort)
if command -v sips >/dev/null 2>&1 && command -v iconutil >/dev/null 2>&1; then
  ICONSET="$(mktemp -d)/touchbind.iconset"
  mkdir -p "$ICONSET"
  for sz in 16 32 64 128 256 512; do
    sips -z "$sz" "$sz" assets/tray.png --out "$ICONSET/icon_${sz}x${sz}.png" >/dev/null
    dbl=$((sz * 2))
    sips -z "$dbl" "$dbl" assets/tray.png --out "$ICONSET/icon_${sz}x${sz}@2x.png" >/dev/null
  done
  iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/touchbind.icns" || true
fi

ICON_REF=""
if [[ -f "$APP/Contents/Resources/touchbind.icns" ]]; then
  ICON_REF="  <key>CFBundleIconFile</key>
  <string>touchbind.icns</string>
"
fi

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key>
  <string>TouchBind</string>
  <key>CFBundleDisplayName</key>
  <string>TouchBind</string>
  <key>CFBundleIdentifier</key>
  <string>io.github.jiozhaoyue.touchbind</string>
  <key>CFBundleVersion</key>
  <string>${VER}</string>
  <key>CFBundleShortVersionString</key>
  <string>${VER}</string>
  <key>CFBundleExecutable</key>
  <string>touchbind</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
${ICON_REF}  <key>LSMinimumSystemVersion</key>
  <string>10.15</string>
  <key>NSHighResolutionCapable</key>
  <true/>
</dict>
</plist>
PLIST

# Best-effort ad-hoc signature so the binary runs on Apple Silicon
codesign --force --deep --sign - "$APP" >/dev/null 2>&1 || true

rm -f "$ZIP_NAME"
zip -qry "$ZIP_NAME" "$APP"
echo "built $ZIP_NAME"
