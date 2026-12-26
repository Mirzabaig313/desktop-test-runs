#!/usr/bin/env bash
# Tests seed-font-targets.sh on a copy of the tree in a temporary folder, with a stub `cargo`
# that writes one file where the real test writes its seeds, and small stand-ins for the fixtures.
# Checks the folders, the tail each target reads, the colour-only copy for `colr`, and that a
# missing fixture stops the script. No cargo, no device.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

fail() {
  echo "seed-font-targets-test: $*" >&2
  exit 1
}

# A tree of the layout the script expects: fuzz/ beside crates/framebind-text/tests/fixtures/.
mkdir -p "$work/fuzz" "$work/bin" "$work/crates/framebind-text/tests/fixtures"
cp "$here/seed-font-targets.sh" "$work/fuzz/"
fixtures="$work/crates/framebind-text/tests/fixtures"
for file in MPLUS1p-Latin.ttf MPLUS1p-Latin-COLRv0.ttf MPLUS1p-Latin-sbix.ttf \
  MPLUS1p-Latin-CBDT.ttf NotoColorEmoji-COLRv1-subset.ttf; do
  printf 'FONT:%s' "$file" > "$fixtures/$file"
done

# The stub: the real run writes <FONT_FUZZ_SEEDS>/<target>/<name>; this writes one file for the
# two targets the script's own copies never touch, and records its arguments.
# shellcheck disable=SC2016 # the stub's lines expand when it runs, not here
printf '%s\n' '#!/usr/bin/env bash' \
  'echo "$*" > "$STUB_LOG"' \
  '[ -n "${FONT_FUZZ_SEEDS:-}" ] || exit 9' \
  'echo built > "$FONT_FUZZ_SEEDS/strike_png/built"' > "$work/bin/cargo"
chmod +x "$work/bin/cargo"

export STUB_LOG="$work/cargo.log"
PATH="$work/bin:$PATH" bash "$work/fuzz/seed-font-targets.sh" > "$work/out.log"

grep -q 'test -p framebind-text --lib -- --exact font::fuzz_seeds::font_fuzz_seeds_hold_and_are_written' \
  "$STUB_LOG" || fail "cargo was not asked for the seed test: $(cat "$STUB_LOG")"
[ -f "$work/fuzz/corpus/strike_png/built" ] || fail "the test's seeds did not reach corpus/strike_png"

corpus="$work/fuzz/corpus"
tail_hex() { tail -c "$2" "$1" | od -An -tx1 | tr -d ' \n'; }

# font_open: the face index; shape (the second seed with the text "OIH"): "Network", its length 7, 32 px, weight 400.
[ "$(tail_hex "$corpus/font_open/latin" 1)" = "00" ] || fail "font_open tail"
[ "$(tail_hex "$corpus/shape/latin" 13)" = "4e6574776f726b07003f009001" ] || fail "shape tail"
[ "$(tail_hex "$corpus/shape/latin-oih" 9)" = "4f494803003f009001" ] || fail "second shape tail"
# outline: 32 px, weight 400, bucket 0, glyph 0.
[ "$(tail_hex "$corpus/outline/latin" 7)" = "3f009001000000" ] || fail "outline tail"
# Each seed starts with the fixture's own bytes.
[ "$(head -c 16 "$corpus/font_open/sbix")" = "FONT:MPLUS1p-Lat" ] || fail "font_open body"

# colr gets the colour fixtures only, with the four-byte tail.
[ ! -e "$corpus/colr/latin" ] || fail "colr has a plain font"
for name in colrv0 sbix cbdt noto-colrv1; do
  [ "$(tail_hex "$corpus/colr/$name" 4)" = "3f000000" ] || fail "colr tail of $name"
done

# A missing fixture stops the script with a message and a failure.
rm "$fixtures/MPLUS1p-Latin-CBDT.ttf"
if PATH="$work/bin:$PATH" bash "$work/fuzz/seed-font-targets.sh" > "$work/out2.log" 2> "$work/err2.log"; then
  fail "a missing fixture did not stop the script"
fi
grep -q 'missing fixture' "$work/err2.log" || fail "no message for a missing fixture"

# A seed test that matched nothing (the stub writes no file) stops the script too.
printf '%s\n' '#!/usr/bin/env bash' 'exit 0' > "$work/bin/cargo"
rm -rf "$corpus"
if PATH="$work/bin:$PATH" bash "$work/fuzz/seed-font-targets.sh" > "$work/out3.log" 2> "$work/err3.log"; then
  fail "a seed test that wrote nothing did not stop the script"
fi
grep -q 'wrote no files' "$work/err3.log" || fail "no message for an empty seed corpus"

echo "seed-font-targets-test: ok"
