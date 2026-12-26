#!/usr/bin/env bash
# Writes the seed corpora of the five font targets (font_open, shape, outline, colr, strike_png)
# into fuzz/corpus/<target>/, which is git-ignored. The fonts and PNGs the tests build (the
# hostile CFF2 stores and outlines, the blend bomb, the 2.1 collections, the faces with no core
# tables, the six COLR tables, the PNGs of the decoder's tests) are written with their tails by the
# framebind-text test `font::fuzz_seeds::font_fuzz_seeds_hold_and_are_written`; the committed fixtures
# are copied here with the tail each target reads (docs/guides/testing.md, "Fuzzing"):
#   font_open   one byte, the face index (0)
#   shape       the text "Network" and again "OIH", then its length, the size 32 px and the weight 400
#   outline     the size 32 px, the weight 400, sub-pixel bucket 0 and the first glyph 0
#   colr        the size 32 px and the first glyph 0 (colour fonts only)
# Sizes and weights are little-endian u16 (`px_of` in fuzz_entry.rs: raw 63 is 32 px). Runs from
# any folder; needs cargo on the PATH, and a fixture missing from the tree stops it.
set -euo pipefail

cd "$(dirname "$0")"

fixtures="../crates/framebind-text/tests/fixtures"
corpus="$PWD/corpus"
for target in font_open shape outline colr strike_png; do
  mkdir -p "$corpus/$target"
done

# `--exact` and the check below: a filter that matches nothing passes with no test run, and the
# corpus would hold the fixtures alone.
(cd .. && FONT_FUZZ_SEEDS="$corpus" cargo test -p framebind-text --lib \
  -- --exact font::fuzz_seeds::font_fuzz_seeds_hold_and_are_written)
if [ -z "$(find "$corpus/strike_png" -type f -print -quit)" ]; then
  echo "seed-font-targets: the seed test wrote no files into $corpus/strike_png" >&2
  exit 1
fi

# Fixture files, with the target's tail appended: file name, then whether it has colour glyphs.
copy_fixture() {
  local file="$1" name="$2" colour="$3"
  if [ ! -f "$fixtures/$file" ]; then
    echo "seed-font-targets: missing fixture $fixtures/$file" >&2
    exit 1
  fi
  { cat "$fixtures/$file"; printf '\x00'; } > "$corpus/font_open/$name"
  { cat "$fixtures/$file"; printf 'Network\x07\x00\x3f\x00\x90\x01'; } > "$corpus/shape/$name"
  # A second text: "O", "I" and "H" are the glyphs the strike fixtures have bitmaps or graphs for.
  { cat "$fixtures/$file"; printf 'OIH\x03\x00\x3f\x00\x90\x01'; } > "$corpus/shape/$name-oih"
  { cat "$fixtures/$file"; printf '\x3f\x00\x90\x01\x00\x00\x00'; } > "$corpus/outline/$name"
  if [ "$colour" = colour ]; then
    { cat "$fixtures/$file"; printf '\x3f\x00\x00\x00'; } > "$corpus/colr/$name"
  fi
}

copy_fixture MPLUS1p-Latin.ttf latin plain
copy_fixture MPLUS1p-Latin-COLRv0.ttf colrv0 colour
copy_fixture MPLUS1p-Latin-sbix.ttf sbix colour
copy_fixture MPLUS1p-Latin-CBDT.ttf cbdt colour
copy_fixture NotoColorEmoji-COLRv1-subset.ttf noto-colrv1 colour

for target in font_open shape outline colr strike_png; do
  echo "seeds: $(find "$corpus/$target" -type f | wc -l | tr -d ' ') files in fuzz/corpus/$target"
done
