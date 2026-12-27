#!/usr/bin/env bash
# Builds the Live Updates check app for the Mac and starts it, for a person: it asks to post
# notifications, posts a few and prints what to look for.
# Usage: run.sh [--build | --lock | --quit | --behind | --delegate | --alerts]
#   no argument: the calls one after the other, with the app in front.
#   --lock: a hidden and a shown live update stay for a minute, to look at the lock screen.
#   --quit: a normal quit with a live update on screen; the next run removes it.
#   --behind: the same calls with another app in front.
#   --delegate: an app whose own delegate lets every notification through.
#   --alerts: alerts that stay until closed, with Notification Center off for the app.
#   --build: the bundle only; nothing is started.
# The bundle is target/apple/live-update-check/Live Update Check.app under the repository's root, signed ad hoc.
# Exit 0 passed, 1 a check failed, 64 bad arguments.
set -euo pipefail

case "${1:-}" in
  '' | --build | --lock | --quit | --behind | --delegate | --alerts) ;;
  *) echo "usage: $0 [--build | --lock | --quit | --behind | --delegate | --alerts]" >&2; exit 64 ;;
esac
here="$(cd "$(dirname "$0")" && pwd)"
framebind="$(cd "$here/../../../../.." && pwd)"
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode-beta.app/Contents/Developer}"
export CARGO_INCREMENTAL=0
cd "$framebind"

log="$(mktemp)"
trap 'rm -f "$log"' EXIT
if ! cargo test -p framebind-plugin-live-update-apple --test notices --no-run 2>"$log"; then
  command cat "$log" >&2
  exit 1
fi
binary="$(sed -n 's/^ *Executable .*(\(.*\))$/\1/p' "$log")"
if [ -z "$binary" ]; then echo "$0: cargo names no executable" >&2; exit 1; fi

app="$framebind/target/apple/live-update-check/Live Update Check.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cp "$here/Info.plist" "$app/Contents/Info.plist"
cp "$binary" "$app/Contents/MacOS/LiveUpdateCheck"
plutil -lint -s "$app/Contents/Info.plist"
codesign --force --sign - "$app" 2>"$log" || { command cat "$log" >&2; exit 1; }
codesign --verify --strict "$app"
echo "bundle: ${app#"$framebind"/}"
if [ "${1:-}" = --build ]; then exit 0; fi
"$app/Contents/MacOS/LiveUpdateCheck" "$@"
