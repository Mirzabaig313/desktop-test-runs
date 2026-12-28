#!/usr/bin/env bash
# Writes the seeds of `file_picker_reply` and `file_picker_request` into fuzz/corpus/, one file per
# line of plugins/file-picker/wire-vectors.txt, named for its line number.
#
# A reply gets the file cap 33554432 (MAX_PICKED_FILE_BYTES) in front, as the target expects. In a
# line, `61{3}` stands for `616161`. A line that repeats a byte more than 65536 times is left out,
# to keep the seeds small.
set -euo pipefail

command -v xxd >/dev/null || { echo "xxd is missing" >&2; exit 2; }

cd "$(dirname "$0")"

vectors="../plugins/file-picker/wire-vectors.txt"
replies="corpus/file_picker_reply"
requests="corpus/file_picker_request"
mkdir -p "$replies" "$requests"

awk -v replies="$replies" -v requests="$requests" '
  # The hex with each `xx{n}` written out, or empty when a repeat is over 65536 bytes.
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
