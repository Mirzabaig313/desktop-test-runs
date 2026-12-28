#!/usr/bin/env bash
# Writes the seeds of `image_io` into fuzz/corpus/: each test picture of the Apple decoder after the
# width and height to decode it at, 64 by 64 and 4096 by 4096.
set -euo pipefail

cd "$(dirname "$0")"

pictures="../crates/framebind-apple/src/image_decoder/fixtures"
out="corpus/image_io"
mkdir -p "$out"

for picture in "$pictures"/*; do
  [ -f "$picture" ] || continue
  name="$(basename "$picture")"
  # Two little-endian u16.
  { printf '\x40\x00\x40\x00'; command cat "$picture"; } >"$out/$name-64"
  { printf '\x00\x10\x00\x10'; command cat "$picture"; } >"$out/$name-4096"
done
echo "seeds: $(find "$out" -type f | wc -l | tr -d ' ') files in fuzz/$out"
