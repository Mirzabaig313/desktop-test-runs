#!/usr/bin/env bash
# Writes the seed corpus of the `notifications_show` target from
# plugins/notifications/wire-vectors.txt: one file per `show`, `schedule` and `remove` line of either
# section, valid or refused, which is the payload itself. Each file is named for its line number. Runs
# from any folder and writes into fuzz/corpus/, which is git-ignored.
set -euo pipefail

cd "$(dirname "$0")"

# Without it every seed would be an empty file.
command -v xxd >/dev/null || { echo "xxd is missing" >&2; exit 2; }

vectors="../plugins/notifications/wire-vectors.txt"
out="corpus/notifications_show"
mkdir -p "$out"

awk -v out="$out" '
  # `61{3}` stands for `616161`.
  function repeated(hex,    at, byte, count, all) {
    while (match(hex, /[0-9a-f][0-9a-f]\{[0-9]+\}/)) {
      at = RSTART
      byte = substr(hex, at, 2)
      count = substr(hex, at + 3, RLENGTH - 4) + 0
      all = ""
      while (count-- > 0) all = all byte
      hex = substr(hex, 1, at - 1) all substr(hex, at + RLENGTH)
    }
    return hex
  }
  /^# invalid$/ { is_invalid = 1 }
  /^(show|schedule|remove) => / {
    split($0, parts, " => ")
    # A valid line is `show => fields => hex`; a refused one `show => hex => refusal`.
    hex = is_invalid ? parts[2] : parts[3]
    if (hex == "-") hex = ""
    hex = repeated(hex)
    cmd = "xxd -r -p > " out "/line-" NR
    print hex | cmd
    close(cmd)
  }' "$vectors"
echo "seeds: $(find "$out" -type f | wc -l | tr -d ' ') files in fuzz/$out"
