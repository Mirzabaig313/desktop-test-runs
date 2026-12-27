#!/usr/bin/env bash
# Writes the seed corpus of the `secure_store_blob` target from
# plugins/secure-store/desktop/blob-vectors.txt: one file per line of its section `# files`, read or
# refused, which is the secret's file itself, named as the line. Needs no xxd. Runs from any folder
# and writes into fuzz/corpus/, which is git-ignored.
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
