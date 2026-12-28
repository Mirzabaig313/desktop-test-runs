#!/usr/bin/env bash
# Runs the notifications half, and Live Updates' beside it, over the real notification center of
# this Mac or of an iPhone simulator, and checks the system's own lists after each step. Nobody has to
# look: the permission is the quiet one, so nothing pops up. No sound, no locked screen and no click
# is checked.
# Usage: run.sh mac|simulator|activity [<case>...]   all cases by default; `run.sh list` names them
# `mac` posts quiet notifications on this Mac, and takes them away again. `simulator` makes a
# simulator of its own and deletes it at the end; NOTES_SIMULATOR=<udid> uses that one, booted.
# `activity` is the same with an app that has Live Updates' widget extension.
# The app and the reports are in target/apple/notes-system-<mac or simulator>/ under framebind/,
# with the simulator's id behind it where one is named, so that two can run at once.
# Exit 0 passed, 1 a check failed, 2 a tool failed, 64 bad arguments.
set -euo pipefail

# A case is what the app is started with, one start after another, `+` between two starts.
all=("--calls" "--calls --behind" "--both" "--both --behind" "--delegate" "--delegate --behind"
  "--leave + --clean" "--quit + --sweep" "--live" "--live --behind" "--live-leave + --live-clean"
  "--live-quit + --live-sweep"
  "--lock --away" "--time --away" "--expiry --away"
  "--due" "--due --behind")
# The cases of an app with Live Updates' widget extension.
activity=("--activity --away" "--activity-expiry --away")
# Taken where it is named only.
named=("--due --behind --short" "--expiry-stops --away" "--expiry-own --away")
place="${1:-}"
if [ "$place" = list ]; then printf '%s\n' "${all[@]}" "${activity[@]}" "${named[@]}"; exit 0; fi
usage() { sed -n 's/^# \{0,1\}//; 6,9p' "$0" >&2; exit 64; }
case "$place" in
  mac | simulator) ;;
  activity) all=("${activity[@]}") ;;
  *) usage ;;
esac
shift
# An iPhone app does not end itself. One that did right behind a clear left a scheduled one in the
# simulator, whose center answers slower than the half's close waits.
# Takes the cases out that the pattern $1 fits.
leaves_out() {
  local at
  # shellcheck disable=SC2053
  for at in "${!all[@]}"; do if [[ "${all[$at]}" = $1 ]]; then unset "all[$at]"; fi; done
}
if [ "$place" = mac ]; then leaves_out '*--away'; else leaves_out '*-quit*'; fi
cases=("$@")
if [ $# -eq 0 ]; then cases=("${all[@]}"); fi
for case in "${cases[@]}"; do
  if ! grep -qxF -- "$case" <<<"$(printf '%s\n' "${all[@]}" "${named[@]}")"; then usage; fi
done
here="$(cd "$(dirname "$0")" && pwd)"
framebind="$(cd "$here/../../../../.." && pwd)"
export CARGO_INCREMENTAL=0
cd "$framebind"
out="$framebind/target/apple/notes-system-$place${NOTES_SIMULATOR:+-$NOTES_SIMULATOR}"
app="$out/NotesSystem.app"
id="dev.framebind.notes-system"
# What the app's Rust side says of a call that failed.
errors="$out/errors.txt"
rm -rf "$out"
sources=("$here/App.swift")
frameworks=(-framework UserNotifications)
if [ "$place" = mac ]; then
  target=aarch64-apple-darwin triple=arm64-apple-macos14.0 sdk_name=macosx
  program="$app/Contents/MacOS/NotesSystem" plist="$app/Contents/Info.plist"
  frameworks+=(-framework AppKit)
else
  export IPHONEOS_DEPLOYMENT_TARGET=16.0
  target=aarch64-apple-ios-sim triple=arm64-apple-ios16.0-simulator sdk_name=iphonesimulator
  program="$app/NotesSystem" plist="$app/Info.plist"
  # Live Updates' Swift side, as an iPhone app links it. The app declares Live Activities and has no
  # widget extension to draw them, so its live updates are notifications.
  sources+=(plugins/live-update/apple/swift/*.swift)
  frameworks+=(-framework UIKit -I plugins/live-update/apple/include
    -Xlinker -weak_framework -Xlinker ActivityKit)
fi
mkdir -p "$(dirname "$program")"

# Live Updates' widget extension, built into the app as every app's build script does.
add_extension() {
  # The sourced functions use these four.
  # shellcheck disable=SC2034,SC2329
  framebind_dir="$framebind" out_dir="$out"
  # shellcheck disable=SC2329
  run_tool() {
    local log="$out/$1.log"
    shift
    "$@" >"$log" 2>&1 || { command cat "$log" >&2; exit 2; }
  }
  # shellcheck disable=SC2329
  check_failed() { echo "$1" >&2; exit 2; }
  # shellcheck source=../../../../live-update/apple/swift/build-live-activity.sh disable=SC1091
  . "$framebind/plugins/live-update/apple/swift/build-live-activity.sh"
  plutil -replace CFBundleDisplayName -string "Notes System" "$plist"
  add_live_activity_extension "$app" iphonesimulator "$sdk"
}

cargo rustc -p framebind-plugin-notifications-apple --example system --target "$target" \
  --crate-type staticlib >"$out/cargo.log" 2>&1 || { command cat "$out/cargo.log" >&2; exit 2; }
sdk="$(xcrun --sdk "$sdk_name" --show-sdk-path)"
SDKROOT="$sdk" xcrun swiftc -parse-as-library -target "$triple" -sdk "$sdk" "${sources[@]}" \
  "target/$target/debug/examples/libsystem.a" "${frameworks[@]}" -o "$program" \
  >"$out/swiftc.log" 2>&1 || { command cat "$out/swiftc.log" >&2; exit 2; }
cp "$here/Info.plist" "$plist"
if [ "$place" = activity ]; then add_extension; fi
codesign --force --sign - "$app" 2>/dev/null

if [ "$place" != mac ]; then
  device="${NOTES_SIMULATOR:-}"
  if [ -z "$device" ]; then
    runtime="$(xcrun simctl list runtimes -j | plutil -extract runtimes.0.identifier raw -o - -)"
    device="$(xcrun simctl create framebind-notes 'iPhone 17' "$runtime")"
    trap 'xcrun simctl delete "$device"' EXIT
    xcrun simctl boot "$device"
    xcrun simctl bootstatus "$device" >/dev/null
  fi
  xcrun simctl install "$device" "$app"
  report="$(xcrun simctl get_app_container "$device" "$id" data)/Documents/report.txt"
  running="$device/.*/NotesSystem.app/NotesSystem"
else
  report="$out/report.txt"
  running="$program"
fi

# Notes in $out/processes.txt which process the app is, and whether it sleeps (T).
seen() { echo "$(date +%T) $1: $(pgrep -f "$running" | xargs -I{} ps -o pid=,stat=,etime= -p {})" >>"$out/processes.txt"; }

# Starts the app with these words, and has another one in front of it where it belongs behind.
launch() {
  local other="" away=0 left=0 word
  for word in "$@"; do
    if [ "$word" = --behind ]; then other=1; elif [ "$word" = --away ]; then away=1; fi
  done
  if [[ "$1" = *expiry* ]]; then away=2; fi
  if [ "$place" = mac ]; then
    open -n --stderr "$errors" "$app" --args "$@"
    if [ -n "$other" ]; then sleep 3; open -a Finder; fi
    return
  fi
  xcrun simctl terminate "$device" "$id" 2>/dev/null || true
  xcrun simctl launch --stderr="$errors" "$device" "$id" "$@" >/dev/null
  if [ -n "$other" ]; then
    sleep 3
    xcrun simctl launch "$device" com.apple.Preferences >/dev/null
  fi
  while [ "$away" -gt 0 ]; do
    away=$((away - 1))
    left=$((left + 1))
    for _ in {1..120}; do
      if [ "$(command cat "$report" 2>/dev/null | grep -c 'ready$')" -ge "$left" ]; then break; fi
      sleep 1
    done
    seen "in front"
    xcrun simctl launch "$device" com.apple.Preferences >/dev/null
    sleep 12
    xcrun simctl io "$device" screenshot "$out/away$1.png" >/dev/null 2>&1 || true
    # The system gives about 30 seconds, and kills some 5 after them.
    sleep 33
    seen "before it comes back"
    xcrun simctl launch "$device" "$id" >/dev/null
    sleep 1
    seen "after"
    # The system killed it, so what was brought to the front is another process, which ends.
    if ! pgrep -f "$running" >/dev/null; then return; fi
  done
}

# Starts the app with the words $1, and waits for the end of its report.
start() {
  local words waited=0
  read -ra words <<<"$1"
  rm -f "$report" "$errors"
  launch "${words[@]}"
  until grep -q '^DONE' "$report" 2>/dev/null; do
    sleep 1
    waited=$((waited + 1))
    # It writes its last line before it ends.
    if [ "$waited" -gt 20 ] && ! pgrep -f "$running" >/dev/null && ! grep -q '^DONE' "$report"; then
      echo "WRONG the app ended with no end of its report"
      return
    fi
    if [ "$waited" -gt 3600 ]; then echo "WRONG no end after $waited s"; return; fi
  done
}

failed=0
for case in "${cases[@]}"; do
  echo "== $case"
  while IFS= read -r words; do
    start "$words"
    command cat "$report" "$errors" 2>/dev/null | tee -a "$out/all.txt"
    if ! grep -q '^DONE passed' "$report" 2>/dev/null; then failed=1; fi
    # What was scheduled in that run has the time to come.
    if [[ "$words" = --leave* || "$words" = --quit* ]]; then sleep 10; fi
  done <<<"${case// + /$'\n'}"
done
exit "$failed"
