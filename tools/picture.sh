#!/usr/bin/env bash
# Opens the desktop gallery in a headless sway, drives it with a virtual mouse, and takes a
# picture after each act: clicked.png (the counter after three clicks) and scrolled.png.
#
# Usage: tools/picture.sh <gallery binary> <work folder>
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
binary=$1
work=$2
width=1100
height=800
export XDG_RUNTIME_DIR="$work/runtime"
mkdir -p "$work"
mkdir -m 0700 "$XDG_RUNTIME_DIR"

printf '%s\n' "xwayland disable" "default_border none" "output HEADLESS-1 resolution ${width}x${height}" >"$work/sway.conf"
WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman sway -c "$work/sway.conf" >"$work/sway.log" 2>&1 &
sway_pid=$!
trap 'kill "$sway_pid" 2>/dev/null || true' EXIT
for _ in $(seq 1 40); do
  found=$(find "$XDG_RUNTIME_DIR" -maxdepth 1 -name 'wayland-*' ! -name '*.lock' | head -1)
  if [ -n "$found" ]; then break; fi
  sleep 0.25
done
if [ -z "$found" ]; then
  echo "::error title=sway did not start::$(tail -5 "$work/sway.log" | tr '\n' '|')"
  exit 1
fi
WAYLAND_DISPLAY=$(basename "$found")
export WAYLAND_DISPLAY

"$binary" >"$work/gallery.log" 2>&1 &
gallery_pid=$!
sleep 6
mouse() { python3 "$here/virtual-mouse.py" "$width" "$height" "$@"; }
mouse move:72,166 wait:300 click click click wait:500
grim "$work/clicked.png"
mouse move:550,600 wait:200 wheel:6 wait:1200
grim "$work/scrolled.png"
if ! kill -0 "$gallery_pid" 2>/dev/null; then
  echo "::error title=The gallery ended early::$(tail -5 "$work/gallery.log" | tr '\n' '|')"
  exit 1
fi
kill "$gallery_pid"
wait "$gallery_pid" 2>/dev/null || true
echo "::notice title=The gallery's log::$(tr '\n' '|' <"$work/gallery.log")"
