#!/usr/bin/env bash
# Writes the seeds of `image_profile` into fuzz/corpus/: the colour profiles that the tests of
# framebind-image-decoder build.
set -euo pipefail

cd "$(dirname "$0")"

corpus="$PWD/corpus/image_profile"
mkdir -p "$corpus"
# A filter that matches nothing also passes, so the files are checked below.
(cd .. && IMAGE_PROFILE_FUZZ_SEEDS="$corpus" cargo test -p framebind-image-decoder --lib \
  -- --exact tests::color::profile_fuzz_seeds_convert_and_are_written)
if [ -z "$(find "$corpus" -type f -print -quit)" ]; then
  echo "seed-image-profile: the seed test wrote no files into $corpus" >&2
  exit 1
fi
echo "seeds: $(find "$corpus" -type f | wc -l | tr -d ' ') files in fuzz/corpus/image_profile"
