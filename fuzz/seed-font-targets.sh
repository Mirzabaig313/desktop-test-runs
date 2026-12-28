#!/usr/bin/env bash
# Writes the seeds of the font targets into fuzz/corpus/<target>/. The framebind-text test below
# writes the fonts and PNGs that it builds. The committed fixtures are copied here, each with the
# bytes that its target reads from the end of the input:
#   font_open   the face index, 0
#   shape       the text "Network" or "OIH", its length, 32 px and the weight 400
#   outline     32 px, the weight 400, the sub-pixel bucket 0 and the glyph 0
#   colr        32 px and the glyph 0, for colour fonts only
# Numbers are little-endian u16. A size of 63 stands for 32 px (`px_of` in fuzz_entry.rs).
set -euo pipefail

cd "$(dirname "$0")"

fixtures="../crates/framebind-text/tests/fixtures"
corpus="$PWD/corpus"
for target in font_open shape outline colr strike_png; do
  mkdir -p "$corpus/$target"
done

# A filter that matches nothing also passes, so the files are checked below.
(cd .. && FONT_FUZZ_SEEDS="$corpus" cargo test -p framebind-text --lib \
  -- --exact font::fuzz_seeds::font_fuzz_seeds_hold_and_are_written)
if [ -z "$(find "$corpus/strike_png" -type f -print -quit)" ]; then
  echo "seed-font-targets: the seed test wrote no files into $corpus/strike_png" >&2
  exit 1
fi

# Copies a fixture with each target's bytes at its end. `colour` says whether it has colour glyphs.
copy_fixture() {
  local file="$1" name="$2" colour="$3"
  if [ ! -f "$fixtures/$file" ]; then
    echo "seed-font-targets: missing fixture $fixtures/$file" >&2
    exit 1
  fi
  { cat "$fixtures/$file"; printf '\x00'; } > "$corpus/font_open/$name"
  { cat "$fixtures/$file"; printf 'Network\x07\x00\x3f\x00\x90\x01'; } > "$corpus/shape/$name"
  # The strike fixtures have bitmaps or graphs for these letters.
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
