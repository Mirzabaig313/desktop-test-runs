#!/usr/bin/env bash
# Prints a PNG as notices: GitHub keeps 4,096 characters a notice and ten notices a step, and
# shows them without a sign-in. tools/picture.py puts the pieces together again.
#
# Usage: tools/emit-picture.sh <file.png> <name>
set -euo pipefail

small=$(mktemp --suffix=.png)
trap 'rm -f "$small"' EXIT
for colors in 64 32 16 8; do
  convert "$1" -resize 820x -dither None -colors "$colors" -strip -define png:compression-level=9 "$small"
  if [ "$(stat -c %s "$small")" -le 26000 ]; then break; fi
done
text=$(base64 -w0 "$small")
size=3900
count=$(((${#text} + size - 1) / size))
echo "$2: $(stat -c %s "$small") bytes, $colors colours, $count pieces"
if [ "$count" -gt 10 ]; then
  echo "::error title=The picture is too big::$2, $count pieces"
  exit 1
fi
for ((i = 0; i < count; i++)); do
  echo "::notice title=picture $2 $((i + 1))/$count::${text:$((i * size)):$size}"
done
