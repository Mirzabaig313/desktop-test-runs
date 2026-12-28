#!/usr/bin/env bash
# Writes the seeds of `live_update_show` into fuzz/corpus/: one file per `show`, `end` and
# `set-channel-name` line of plugins/live-update/wire-vectors.txt, named for its line number.
set -euo pipefail

command -v xxd >/dev/null || { echo "xxd is missing" >&2; exit 2; }

cd "$(dirname "$0")"

vectors="../plugins/live-update/wire-vectors.txt"
out="corpus/live_update_show"
mkdir -p "$out"

awk -v out="$out" '
  /^# invalid$/ { is_invalid = 1 }
  /^(show|end|set-channel-name) => / {
    split($0, parts, " => ")
    # A valid line is `show => fields => hex`; a refused one `show => hex => refusal`.
    hex = is_invalid ? parts[2] : parts[3]
    if (hex == "-") hex = ""
    cmd = "xxd -r -p > " out "/line-" NR
    print hex | cmd
    close(cmd)
  }' "$vectors"
echo "seeds: $(find "$out" -type f | wc -l | tr -d ' ') files in fuzz/$out"
