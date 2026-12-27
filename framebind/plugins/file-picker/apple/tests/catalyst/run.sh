#!/usr/bin/env bash
# Builds the file picker's Catalyst check app and starts it, for a person: a window with six
# buttons over the half. What each pick answered is printed here.
# Usage: run.sh [--build]   (--build: the bundle and its checks only, no window)
# The bundle is target/apple/file-picker-check/File Picker Check.app under the repository's root, signed ad hoc.
# Exit 0 passed or quit, 1 a check failed, 64 bad arguments.
set -euo pipefail

case "${1:-}" in
  '' | --build) ;;
  *) echo "usage: $0 [--build]" >&2; exit 64 ;;
esac
here="$(cd "$(dirname "$0")" && pwd)"
framebind="$(cd "$here/../../../../.." && pwd)"
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode-beta.app/Contents/Developer}"
export CARGO_INCREMENTAL=0 IPHONEOS_DEPLOYMENT_TARGET=16.0
cd "$framebind"

log="$(mktemp)"
trap 'rm -f "$log"' EXIT
if ! cargo test --target aarch64-apple-ios-macabi -p framebind-plugin-file-picker-apple \
  --test catalyst --no-run 2>"$log"; then
  command cat "$log" >&2
  exit 1
fi
binary="$(sed -n 's/^ *Executable .*(\(.*\))$/\1/p' "$log")"
if [ -z "$binary" ]; then echo "$0: cargo names no executable" >&2; exit 1; fi

app="$framebind/target/apple/file-picker-check/File Picker Check.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cp "$here/Info.plist" "$app/Contents/Info.plist"
cp "$binary" "$app/Contents/MacOS/FilePickerCheck"
plutil -lint -s "$app/Contents/Info.plist"
codesign --force --sign - "$app" 2>"$log" || { command cat "$log" >&2; exit 1; }
codesign --verify --strict "$app"
# LC_BUILD_VERSION: 6 is Mac Catalyst.
if ! otool -l "$app/Contents/MacOS/FilePickerCheck" | awk '$1 == "platform" { found = $2 } END { exit found != 6 }'; then
  echo "$0: the program is not a Catalyst one" >&2
  exit 1
fi
echo "bundle: ${app#"$framebind"/}"
if [ "${1:-}" = --build ]; then exit 0; fi
"$app/Contents/MacOS/FilePickerCheck"
