#!/usr/bin/env bash
# Writes the seeds of `image_decode` into fuzz/corpus/image_decode/<format>/: the files that the
# tests of framebind-image-decoder make, each after the byte that selects the format and the ask. A
# run takes the folder of one format.
set -euo pipefail

cd "$(dirname "$0")"

corpus="$PWD/corpus/image_decode"
mkdir -p "$corpus"
# A filter that matches nothing also passes, so the files are checked below.
(cd .. && IMAGE_DECODE_FUZZ_SEEDS="$corpus" cargo test -p framebind-image-decoder --lib \
  -- --exact tests::fuzz_seeds::decode_fuzz_seeds_are_answered_and_written)
for format in png jpeg webp gif; do
  if [ -z "$(find "$corpus/$format" -type f -print -quit 2>/dev/null)" ]; then
    echo "seed-image-decode: the seed test wrote no files into $corpus/$format" >&2
    exit 1
  fi
done
# A seed of one byte has no picture in it.
if [ -n "$(find "$corpus" -type f -size -2c -print -quit)" ]; then
  echo "seed-image-decode: a seed is empty" >&2
  exit 1
fi
echo "seeds: $(find "$corpus" -type f | wc -l | tr -d ' ') files in fuzz/corpus/image_decode"
