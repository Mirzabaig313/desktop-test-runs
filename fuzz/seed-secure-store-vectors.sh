#!/usr/bin/env bash
# Writes the seed corpora of the `secure_store_reply` and `secure_store_request` targets from
# plugins/secure-store/wire-vectors.txt: one file per line of either section, valid or refused, in
# the layout the targets read, `[method, u8][message]`. A line named `<method>-reply` is a reply and
# any other a request. Each file is named for its line number. Runs from any folder and writes into
# fuzz/corpus/, which is git-ignored.
set -euo pipefail

command -v xxd >/dev/null || { echo "xxd is missing" >&2; exit 2; }

cd "$(dirname "$0")"

vectors="../plugins/secure-store/wire-vectors.txt"
replies="corpus/secure_store_reply"
requests="corpus/secure_store_request"
mkdir -p "$replies" "$requests"

awk -v replies="$replies" -v requests="$requests" '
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
  BEGIN {
    count = split("put get delete clear security unlock", names, " ")
    for (i = 1; i <= count; i++) method[names[i]] = sprintf("%02x", i)
  }
  /^# invalid$/ { is_invalid = 1 }
  /^[a-z]+(-reply)? => / {
    split($0, parts, " => ")
    # A valid line is `name => fields => hex`; a refused one `name => hex => refusal`.
    hex = is_invalid ? parts[2] : parts[3]
    if (hex == "-") hex = ""
    name = parts[1]
    is_reply = sub(/-reply$/, "", name)
    if (!(name in method)) {
      print "seed-secure-store-vectors: no method " name " (line " NR ")" > "/dev/stderr"
      exit 1
    }
    cmd = "xxd -r -p > " (is_reply ? replies : requests) "/line-" NR
    print method[name] repeated(hex) | cmd
    close(cmd)
  }' "$vectors"
for out in "$replies" "$requests"; do
  echo "seeds: $(find "$out" -type f | wc -l | tr -d ' ') files in fuzz/$out"
done
