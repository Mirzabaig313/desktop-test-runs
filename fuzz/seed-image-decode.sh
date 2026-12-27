#!/usr/bin/env bash
# Writes the seeds of the image_decode target into fuzz/corpus/image_decode/<format>/, which is
# git-ignored: the files framebind-image-decoder's tests make, each behind the byte the target reads
# the format and the ask from (see fuzz_targets/image_decode.rs). A run takes the folder of one
# format. Runs from any folder; needs cargo on the PATH.
set -euo pipefail

cd "$(dirname "$0")"

corpus="$PWD/corpus/image_decode"
mkdir -p "$corpus"
# `--exact` and the check below: a filter that matches nothing passes with no test run.
(cd .. && IMAGE_DECODE_FUZZ_SEEDS="$corpus" cargo test -p framebind-image-decoder --lib \
  -- --exact tests::fuzz_seeds::decode_fuzz_seeds_are_answered_and_written)
for format in png jpeg webp gif; do
  if [ -z "$(find "$corpus/$format" -type f -print -quit 2>/dev/null)" ]; then
    echo "seed-image-decode: the seed test wrote no files into $corpus/$format" >&2
    exit 1
  fi
done
# A seed of one byte has no file behind it.
if [ -n "$(find "$corpus" -type f -size -2c -print -quit)" ]; then
  echo "seed-image-decode: a seed is empty" >&2
  exit 1
fi
echo "seeds: $(find "$corpus" -type f | wc -l | tr -d ' ') files in fuzz/corpus/image_decode"
