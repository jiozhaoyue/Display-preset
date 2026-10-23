#!/usr/bin/env bash
# WSLg X11 smoke test for the Linux X11 backend.
# Extracts xrandr/xinput without sudo, forces X11, then runs read-only CLI.
set -u

cd /tmp/debs
mkdir -p /tmp/x11tools
for deb in *.deb; do
  dpkg -x "$deb" /tmp/x11tools
done

export PATH="/tmp/x11tools/usr/bin:$PATH"
export DISPLAY=:0
export XDG_SESSION_TYPE=x11
unset WAYLAND_DISPLAY

echo "=== xrandr --query ==="
xrandr --query 2>&1 | head -30 || true

echo "=== xinput list --long ==="
xinput list --long 2>&1 | head -30 || true

echo "=== display-rig --list ==="
cd /mnt/d/Repo/Github-repo/Pubilc/Display-preset
./target/release/display-rig --list 2>&1 | head -20 || true

echo "=== display-rig --touch-list ==="
./target/release/display-rig --touch-list 2>&1 | head -20 || true

echo "=== display-rig --capabilities --json ==="
./target/release/display-rig --capabilities --json 2>&1 | head -30 || true
