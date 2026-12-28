#!/usr/bin/env bash
# Builds the notifications check app for the Mac and starts it, for a person: it asks to post
# notifications, posts a few, prints what to look for and asks what they saw. With no terminal it
# asks nothing.
# Usage: run.sh --build | --calls | --after | --behind | --taps | --tap | --tapped | --schedule |
#               --leave | --clean | --lock | --delegate | --both | --off | --quit
#   --calls: shows, a silent one, a hidden one, a remove and clears, with the app in front.
#   --after: a show right after a clear, and one in the place of a scheduled one at its time.
#   --behind: the first case with another app in front.
#   --taps: taps while the app runs.
#   --tap: posts one and ends, for a tap that starts the app; --tapped: whether that tap was told.
#   --schedule: scheduled ones, and clears before and at their time.
#   --leave: the app ends with one on screen and two to come; --clean: the run after it, a clear.
#   --lock: a hidden and a shown one, to look at the lock screen.
#   --delegate: an app whose own delegate lets every notification through.
#   --both: the Live Updates plugin in the same app.
#   --off: notifications turned off in the settings and on again.
#   --quit: a post, a clear and a quit, with no wait between them.
#   --build: the bundle only; nothing is started.
# The bundle is target/apple/notes-check/Notes Check.app under framebind/, signed ad hoc.
# Exit 0 passed, 1 a check failed, 2 the app may not post, 64 bad arguments.
set -euo pipefail

case "${1:-}" in
  --build | --calls | --behind | --taps | --tap | --tapped | --schedule) ;;
  --leave | --clean | --lock | --delegate | --both | --off | --after | --quit) ;;
  *)
    sed -n 's/^# \{0,1\}//; 5,6p' "$0" >&2
    exit 64
    ;;
esac
here="$(cd "$(dirname "$0")" && pwd)"
framebind="$(cd "$here/../../../../.." && pwd)"
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode-beta.app/Contents/Developer}"
export CARGO_INCREMENTAL=0
cd "$framebind"

log="$(mktemp)"
trap 'rm -f "$log"' EXIT
if ! cargo test -p framebind-plugin-notifications-apple --test notices --no-run 2>"$log"; then
  command cat "$log" >&2
  exit 1
fi
binary="$(sed -n 's/^ *Executable .*(\(.*\))$/\1/p' "$log")"
if [ -z "$binary" ]; then echo "$0: cargo names no executable" >&2; exit 1; fi

app="$framebind/target/apple/notes-check/Notes Check.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cp "$here/Info.plist" "$app/Contents/Info.plist"
cp "$binary" "$app/Contents/MacOS/NotesCheck"
plutil -lint -s "$app/Contents/Info.plist"
codesign --force --sign - "$app" 2>"$log" || { command cat "$log" >&2; exit 1; }
codesign --verify --strict "$app"
echo "bundle: ${app#"$framebind"/}"
if [ "$1" = --build ]; then exit 0; fi
"$app/Contents/MacOS/NotesCheck" "$1"
