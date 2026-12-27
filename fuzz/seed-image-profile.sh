#!/usr/bin/env bash
# Writes the seeds of the image_profile target into fuzz/corpus/image_profile/, which is git-ignored:
# the colour profiles that framebind-image-decoder's tests build, one file each. An EXIF block needs
# no seed. Runs from any folder; needs cargo on the PATH.
set -euo pipefail

cd "$(dirname "$0")"

corpus="$PWD/corpus/image_profile"
mkdir -p "$corpus"
# `--exact` and the check below: a filter that matches nothing passes with no test run.
(cd .. && IMAGE_PROFILE_FUZZ_SEEDS="$corpus" cargo test -p framebind-image-decoder --lib \
  -- --exact tests::color::profile_fuzz_seeds_convert_and_are_written)
if [ -z "$(find "$corpus" -type f -print -quit)" ]; then
  echo "seed-image-profile: the seed test wrote no files into $corpus" >&2
  exit 1
fi
echo "seeds: $(find "$corpus" -type f | wc -l | tr -d ' ') files in fuzz/corpus/image_profile"
