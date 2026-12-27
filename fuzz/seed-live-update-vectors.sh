#!/usr/bin/env bash
# Writes the seed corpus of the `live_update_show` target from plugins/live-update/wire-vectors.txt:
# one file per `show` line of either section, valid or refused, which is the payload itself. Each
# file is named for its line number. Runs from any folder and writes into fuzz/corpus/, which is
# git-ignored.
set -euo pipefail

command -v xxd >/dev/null || { echo "xxd is missing" >&2; exit 2; }

cd "$(dirname "$0")"

vectors="../plugins/live-update/wire-vectors.txt"
out="corpus/live_update_show"
mkdir -p "$out"

awk -v out="$out" '
  /^# invalid$/ { is_invalid = 1 }
  /^show => / {
    split($0, parts, " => ")
    # A valid line is `show => fields => hex`; a refused one `show => hex => refusal`.
    hex = is_invalid ? parts[2] : parts[3]
    if (hex == "-") hex = ""
    cmd = "xxd -r -p > " out "/line-" NR
    print hex | cmd
    close(cmd)
  }' "$vectors"
echo "seeds: $(find "$out" -type f | wc -l | tr -d ' ') files in fuzz/$out"
