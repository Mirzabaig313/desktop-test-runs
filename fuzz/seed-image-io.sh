#!/usr/bin/env bash
# Writes the seed corpus of the `image_io` target from the decoder's test pictures in
# crates/framebind-apple/src/image_decoder/fixtures/: one file per picture, in the input layout the
# target reads (`[ask width, u16 LE][ask height, u16 LE][file]`, see fuzz_targets/image_io.rs), with
# the ask 64 by 64 (a scaled decode) and again 4096 by 4096 (the picture at its own size). A raw
# picture as a seed would lose its first four bytes, its magic, to the two sides. Each file is
# named for the picture and the ask. Runs from any folder and writes into fuzz/corpus/, which is
# git-ignored.
set -euo pipefail

cd "$(dirname "$0")"

pictures="../crates/framebind-apple/src/image_decoder/fixtures"
out="corpus/image_io"
mkdir -p "$out"

for picture in "$pictures"/*; do
  [ -f "$picture" ] || continue
  name="$(basename "$picture")"
  # 64 is 0x0040 and 4096 0x1000, each little-endian.
  { printf '\x40\x00\x40\x00'; command cat "$picture"; } >"$out/$name-64"
  { printf '\x00\x10\x00\x10'; command cat "$picture"; } >"$out/$name-4096"
done
echo "seeds: $(find "$out" -type f | wc -l | tr -d ' ') files in fuzz/$out"
