#!/usr/bin/env bash
# Writes the seeds of `https_reply` and `https_request` into fuzz/corpus/, one file per line of
# plugins/https/wire-vectors.txt.
#
# A `reply-` line gets two values in front, as the target expects: the number of kept headers, which
# is the reply's own, and the body cap. The cap is 1024 when the line's comment names `limits`, and
# 33554432 otherwise. A `-filled` line also gets its body, that many bytes 0x61.
set -euo pipefail

command -v xxd >/dev/null || { echo "xxd is missing" >&2; exit 2; }

cd "$(dirname "$0")"

vectors="../plugins/https/wire-vectors.txt"
out="corpus/https_reply"
requests="corpus/https_request"
mkdir -p "$out" "$requests"

awk -v out="$out" '
  function byte(h) { return index("0123456789abcdef", substr(h, 1, 1)) * 16 - 16 + \
    index("0123456789abcdef", substr(h, 2, 1)) - 1 }
  function le32(n) {
    return sprintf("%02x%02x%02x%02x", n % 256, int(n / 256) % 256, int(n / 65536) % 256,
      int(n / 16777216) % 256)
  }
  /^#/ { if ($0 ~ /`limits`/) limits = 1; next }
  /^$/ { limits = 0; next }
  /^reply-/ {
    split($0, parts, " => ")
    name = parts[1]
    hex = parts[2]
    cap = limits ? 1024 : 33554432
    body = ""
    if (name ~ /-filled$/) {
      tail = substr(hex, length(hex) - 7)
      len = 0
      for (i = 7; i >= 1; i -= 2) len = len * 256 + byte(substr(tail, i, 2))
      for (i = 0; i < len; i++) body = body "61"
    }
    file = sprintf("%s/%s", out, name)
    cmd = "xxd -r -p > " file
    # The entry count follows the version byte and the status. It is at most 8, so its low byte is
    # all of it.
    print substr(hex, 11, 2) le32(cap) hex body | cmd
    close(cmd)
    limits = 0
  }' "$vectors"
echo "seeds: $(find "$out" -type f | wc -l | tr -d ' ') files in fuzz/$out"

awk -v out="$requests" '
  /^(request|unsent)-/ {
    split($0, parts, " => ")
    cmd = "xxd -r -p > " out "/" parts[1]
    print parts[2] | cmd
    close(cmd)
  }' "$vectors"
echo "seeds: $(find "$requests" -type f | wc -l | tr -d ' ') files in fuzz/$requests"
