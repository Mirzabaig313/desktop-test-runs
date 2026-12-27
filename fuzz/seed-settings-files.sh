#!/usr/bin/env bash
# Writes the seed corpus of the `settings_file` target from
# crates/framebind-settings/file-vectors.txt: one file per line, valid or refused, which is the
# settings file itself, named as the line. Runs from any folder and writes into fuzz/corpus/, which
# is git-ignored.
set -euo pipefail

command -v xxd >/dev/null || { echo "xxd is missing" >&2; exit 2; }

cd "$(dirname "$0")"

vectors="../crates/framebind-settings/file-vectors.txt"
out="corpus/settings_file"
mkdir -p "$out"

awk -v out="$out" '
  /^#/ || /^$/ { next }
  {
    split($0, parts, " => ")
    cmd = "xxd -r -p > " out "/" parts[1]
    print (parts[2] == "-" ? "" : parts[2]) | cmd
    close(cmd)
  }' "$vectors"
echo "seeds: $(find "$out" -type f | wc -l | tr -d ' ') files in fuzz/$out"
