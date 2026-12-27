#!/usr/bin/env bash
# Writes the seed corpus of the `codec_reader` target from plugins/codec-vectors.txt: one file
# per vector, in the input layout the target reads (`[count][op; count][message]`, see
# fuzz_targets/codec_reader.rs). Runs from any folder and writes into fuzz/corpus/, which is
# git-ignored.
set -euo pipefail

command -v xxd >/dev/null || { echo "xxd is missing" >&2; exit 2; }

cd "$(dirname "$0")"

vectors="../plugins/codec-vectors.txt"
out="corpus/codec_reader"
mkdir -p "$out"

grep -v -e '^#' -e '^$' "$vectors" | awk -v out="$out" '
  function op_code(kind) {
    if (kind == "u8") return 0
    if (kind == "u32") return 1
    if (kind == "u64") return 2
    if (kind == "i64") return 3
    if (kind == "f64" || kind == "f64bits") return 4
    if (kind == "bool") return 5
    if (kind == "bytes") return 6
    if (kind == "str") return 7
    if (kind == "list" || kind == "list_min=1") return 8
    if (kind ~ /^list_min=/) return 9
    return 10                                    # none, some, option
  }
  {
    n = split($0, parts, " => ")
    ops_text = parts[1]
    hex = parts[2]
    # A valid vector has exactly one " => ", an invalid one has two (the error name last).
    count = split(ops_text, ops, ",")
    header = sprintf("%02x", count)
    for (i = 1; i <= count; i++) {
      kind = ops[i]
      sub(/=.*/, "", kind)
      if (ops[i] ~ /^list_min=/) kind = ops[i]
      header = header sprintf("%02x", op_code(kind))
    }
    file = sprintf("%s/vector-%03d", out, NR)
    cmd = "xxd -r -p > " file
    print header hex | cmd
    close(cmd)
  }'
echo "seeds: $(find "$out" -type f | wc -l | tr -d ' ') files in fuzz/$out"
