#!/usr/bin/env bash
# Writes the seeds of `secure_store_blob` into fuzz/corpus/: one file per line below `# files` in
# plugins/secure-store/desktop/blob-vectors.txt, named as the line.
set -euo pipefail

cd "$(dirname "$0")"

vectors="../plugins/secure-store/desktop/blob-vectors.txt"
out="corpus/secure_store_blob"
mkdir -p "$out"

count=0
while IFS= read -r line; do
  name="${line%% => *}"
  hex="${line#* => }"
  hex="${hex%% => *}"
  if [[ "$hex" == - ]]; then hex=""; fi
  if [[ ! "$name" =~ ^[a-z0-9-]+$ || ! "$hex" =~ ^([0-9a-f]{2})*$ ]]; then
    echo "seed-secure-store-blobs: a line that is no file: $name" >&2
    exit 1
  fi
  # `\x41` for each `41`, which printf writes as the byte.
  # shellcheck disable=SC2001 # a group and its use in the replacement
  printf '%b' "$(sed 's/../\\x&/g' <<<"$hex")" >"$out/$name"
  if [[ "$(wc -c <"$out/$name")" -ne $((${#hex} / 2)) ]]; then
    echo "seed-secure-store-blobs: $name was written short" >&2
    exit 1
  fi
  count=$((count + 1))
done < <(sed -n '/^# files$/,$p' "$vectors" | sed '/^#/d;/^$/d')
[[ "$count" -gt 0 ]] || { echo "seed-secure-store-blobs: no line was read" >&2; exit 1; }
echo "seeds: $count files in fuzz/$out"
