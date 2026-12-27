#!/usr/bin/env bash
# Writes the seed corpora of the `file_picker_reply` and `file_picker_request` targets from
# plugins/file-picker/wire-vectors.txt. For `file_picker_reply`: one file per `pick-reply` line of
# either section, valid or refused, in the input layout the target reads (`[file cap, u32
# LE][reply]`, see fuzz_targets/file_picker_reply.rs), with the cap 33554432
# (MAX_PICKED_FILE_BYTES). For `file_picker_request`: one file per `pick` line of either section,
# which is the payload itself. A byte
# followed by `{n}` in a line's hex is that byte n times; a line whose repeat is over 65536 bytes
# (the largest file and the file one byte past it) is left out, so every seed stays small, and the
# fuzzer reaches the cap's refusal through the cap in the input. Each file is named for its line
# number. Runs from any folder and writes into fuzz/corpus/, which is git-ignored.
set -euo pipefail

command -v xxd >/dev/null || { echo "xxd is missing" >&2; exit 2; }

cd "$(dirname "$0")"

vectors="../plugins/file-picker/wire-vectors.txt"
replies="corpus/file_picker_reply"
requests="corpus/file_picker_request"
mkdir -p "$replies" "$requests"

awk -v replies="$replies" -v requests="$requests" '
  # The hex of a line with each `xx{n}` written out; empty when a repeat is over 65536 bytes.
  function expand(hex,    result, unit, count, i, piece) {
    result = ""
    while (match(hex, /[0-9a-f][0-9a-f]\{[0-9]+\}/)) {
      unit = substr(hex, RSTART, 2)
      count = substr(hex, RSTART + 3, RLENGTH - 4) + 0
      if (count > 65536) return ""
      piece = ""
      for (i = 0; i < count; i++) piece = piece unit
      result = result substr(hex, 1, RSTART - 1) piece
      hex = substr(hex, RSTART + RLENGTH)
    }
    return result hex
  }
  /^pick(-reply)? => / {
    split($0, parts, " => ")
    # A valid line is `name => fields => hex`; a refused one `name => hex => refusal`.
    hex = (parts[2] ~ /^(result|types)=/) ? parts[3] : parts[2]
    if (hex == "-") hex = ""
    else {
      hex = expand(hex)
      if (hex == "") next
    }
    is_reply = parts[1] == "pick-reply"
    cmd = "xxd -r -p > " (is_reply ? replies : requests) "/line-" NR
    print (is_reply ? "00000002" : "") hex | cmd
    close(cmd)
  }' "$vectors"
for out in "$replies" "$requests"; do
  echo "seeds: $(find "$out" -type f | wc -l | tr -d ' ') files in fuzz/$out"
done
