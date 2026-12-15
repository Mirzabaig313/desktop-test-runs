#!/usr/bin/env bash
# Opens the desktop gallery under a headless weston that really draws (pixman), takes a
# screenshot, and prints it as notices: GitHub keeps 4,096 characters a notice and ten notices a
# step, and shows them without a sign-in. tools/picture.py puts the pieces together again.
#
# Usage: tools/picture.sh <gallery binary> <work folder>
set -euo pipefail

binary=$1
work=$2
mkdir -p "$work"
export XDG_RUNTIME_DIR="$work/runtime"
mkdir -p -m 0700 "$XDG_RUNTIME_DIR"

weston --backend=headless --renderer=pixman --debug --width=1100 --height=800 \
  --socket=wayland-picture >"$work/weston.log" 2>&1 &
weston_pid=$!
trap 'kill "$weston_pid" 2>/dev/null || true' EXIT
for _ in $(seq 1 40); do
  if [ -S "$XDG_RUNTIME_DIR/wayland-picture" ]; then break; fi
  sleep 0.25
done
export WAYLAND_DISPLAY=wayland-picture

"$binary" >"$work/gallery.log" 2>&1 &
gallery_pid=$!
sleep 8
if ! kill -0 "$gallery_pid" 2>/dev/null; then
  echo "::error title=The gallery ended early::$(tail -5 "$work/gallery.log" | tr '\n' '|')"
  exit 1
fi
(cd "$work" && weston-screenshooter >shooter.log 2>&1) || {
  echo "::error title=No screenshot::$(cat "$work/shooter.log" | tr '\n' '|')"
  exit 1
}
kill "$gallery_pid"
wait "$gallery_pid" 2>/dev/null || true

shot=$(find "$work" -maxdepth 1 -name 'wayland-screenshot*.png' | head -1)
for colors in 64 32 16 8; do
  convert "$shot" -resize 820x -dither None -colors "$colors" -strip -define png:compression-level=9 "$work/small.png"
  if [ "$(stat -c %s "$work/small.png")" -le 26000 ]; then break; fi
done
text=$(base64 -w0 "$work/small.png")
size=3900
count=$(((${#text} + size - 1) / size))
echo "screenshot $(stat -c %s "$work/small.png") bytes, $colors colours, $count pieces; log: $(tr '\n' '|' <"$work/gallery.log")"
if [ "$count" -gt 10 ]; then
  echo "::error title=The picture is too big::$count pieces"
  exit 1
fi
for ((i = 0; i < count; i++)); do
  echo "::notice title=picture $((i + 1))/$count::${text:$((i * size)):$size}"
done
