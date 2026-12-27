#!/usr/bin/env bash
# Measures the glass weight of the cost model on a connected phone, in about three minutes, and prints the
# line for POCO_WEIGHTS in crates/framebind-gallery/src/tests/scene_set/weights.rs. The phone is awake and
# unlocked, and nobody touches it meanwhile. The gallery installed is the release build of the tree
# measured (scripts/build-android.sh release --allow-screenshots).
#
# Usage: glass-weight.sh [rounds]   (3 by default, 1 to 9)
#        KEEP_LOG=<file> glass-weight.sh   also keeps the log lines the weight is worked out from
#
# Each round starts the gallery twice on the calibration scene of the glass pass (open=glass_weight, 600
# frames, no input) with 32 replay passes a frame: once as replay always draws it, with the surface as its
# solid fallback, and once with glass=again, which draws the backdrop again in every frame and replays the
# surface as glass. Stages 1 and 2 are off in both, as when the other weights were measured. What the log
# lines give is worked out by scripts/glass-weight.ts.
#
# What it changes on the phone, and puts back on every exit: debug.framebind.renderer (it must be empty
# before) and debug.framebind.frame_stats. The gallery is stopped. The phone's log is read from the start of
# each run and never cleared.
#
# With more than one device attached, ANDROID_SERIAL=<serial> selects the phone.
# Tests: scripts/glass-weight-test.sh (a stub adb, no device) and scripts/glass-weight.test.ts.
set -euo pipefail

scripts_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
rounds="${1:-3}"
case "$#:$rounds" in
  [01]:[1-9]) ;;
  *)
    echo "usage: $0 [rounds, 1 to 9]" >&2
    exit 2
    ;;
esac

# measure.sh's helpers are reused (attached_devices, focus_is, the frame-stats property).
# shellcheck source=scripts/measure.sh
MEASURE_SOURCE_ONLY=1 source "$scripts_dir/measure.sh" release

GALLERY="dev.framebind.gallery"
RENDERER_PROP="debug.framebind.renderer"
SOLID="clamp=0,opaque=0,replay=32,open=glass_weight"
GLASS="$SOLID,glass=again"
# The replay lines a run waits for, a line for each 20 frames drawn. The scene asks for 600 frames, but with 32 passes
# a frame the renderer keeps up with about half of them (17 lines on the Poco, 2026-12-27), fewer with glass.
# glass-weight.ts wants more than 5.
WANTED_LINES=10
WAIT_S="${GLASS_WEIGHT_WAIT_S:-60}"

fail() {
  echo "error: $1" >&2
  exit 1
}

PROP_SET=0
work=""
# Runs however the script ends: puts the phone back and says what it could not.
cleanup() {
  local status=$?
  # Each step runs, whatever the one before it did.
  set +e
  trap '' INT TERM HUP
  if [ "$PROP_SET" = 1 ]; then
    adb shell am force-stop "$GALLERY" >/dev/null 2>&1 || true
    adb shell setprop "$RENDERER_PROP" "''" >/dev/null 2>&1 || true
    if [ "$(adb shell getprop "$RENDERER_PROP" 2>/dev/null | tr -d '\r' || echo unread)" != "" ]; then
      echo "warning: $RENDERER_PROP is still set ($(manual_setprop_command "$RENDERER_PROP" ""))" >&2
      status=1
    fi
  fi
  if [ "$FRAME_STATS_SET" = 1 ] && ! restore_frame_stats; then
    echo "run: $(manual_setprop_command "$FRAME_STATS_PROP" "$FRAME_STATS_BEFORE")" >&2
    status=1
  fi
  if [ -n "$work" ]; then rm -rf "$work"; fi
  exit "$status"
}

# The log of process $1 since phone time $2. By time alone it would hold the last lines of the start before,
# which is of the other arm: the phone's clock is read to the second.
log_of() {
  adb logcat -d --pid="$1" -T "$2" -s Framebind:I | tr -d '\r'
}

require_front() {
  local windows
  windows="$(adb shell dumpsys window)"
  if ! focus_is "$GALLERY" <<<"$windows"; then
    fail "the gallery is not in front: unlock the phone, leave it alone and start again"
  fi
}

# Starts the gallery with property $3 and adds its lines, under a line that names the arm $1 and the round
# $2, to $work/log.
run_arm() {
  local since pid waited
  adb shell am force-stop "$GALLERY"
  PROP_SET=1
  adb shell setprop "$RENDERER_PROP" "$3"
  since="$(adb shell "date '+%m-%d %H:%M:%S.000'" | tr -d '\r')"
  adb shell am start -W -n "$GALLERY/.MainActivity" >/dev/null
  require_front
  pid="$(adb shell pidof "$GALLERY" | tr -d '\r' | awk '{print $1}')"
  if [ -z "$pid" ]; then fail "round $2, $1: the gallery is not running"; fi
  for ((waited = 0; ; waited += 2)); do
    log_of "$pid" "$since" >"$work/arm"
    if [ "$(grep -c 'Framebind *: replay ' "$work/arm" || true)" -ge "$WANTED_LINES" ]; then break; fi
    if [ "$waited" -ge "$WAIT_S" ]; then
      fail "round $2, $1: fewer than $WANTED_LINES replay lines in $WAIT_S s (an old gallery, or one without the lab?)"
    fi
    sleep 2
  done
  require_front
  echo "arm=$1 round=$2" >>"$work/log"
  command cat "$work/arm" >>"$work/log"
  echo "round $2, $1: done" >&2
}

devices="$(attached_devices)"
if [ -z "$devices" ]; then fail "no device connected (adb devices lists none)"; fi
if [ -z "${ANDROID_SERIAL:-}" ] && [ "$(wc -l <<<"$devices" | tr -d ' ')" -gt 1 ]; then
  fail "more than one device attached; set ANDROID_SERIAL"
fi
if [ -z "$(adb shell pm path "$GALLERY" || true)" ]; then fail "$GALLERY is not installed"; fi
if [ -n "$(adb shell getprop "$RENDERER_PROP" | tr -d '\r')" ]; then
  fail "$RENDERER_PROP holds a value, left by an earlier session; clear it first ($(manual_setprop_command "$RENDERER_PROP" ""))"
fi

umask 077
work="$(mktemp -d "${TMPDIR:-/tmp}/glass-weight.XXXXXX")"
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP
enable_frame_stats
for ((round = 1; round <= rounds; round++)); do
  run_arm solid "$round" "$SOLID"
  run_arm glass "$round" "$GLASS"
done
if [ -n "${KEEP_LOG:-}" ]; then command cp "$work/log" "$KEEP_LOG"; fi
bun "$scripts_dir/glass-weight.ts" "$work/log"
