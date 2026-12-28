#!/usr/bin/env bash
# Measures the glass weight of the renderer's cost model on a connected phone, in about three
# minutes, and prints the line for POCO_WEIGHTS in
# crates/framebind-gallery/src/tests/scene_set/weights.rs. Needs bun, the phone awake and unlocked,
# and the release gallery installed (scripts/build-android.sh release --allow-screenshots). With
# more than one device attached, ANDROID_SERIAL=<serial> selects the phone.
#
# Usage: glass-weight.sh [rounds]            3 by default, 1 to 9
#        KEEP_LOG=<file> glass-weight.sh    also keeps the log lines the weight comes from
#
# Each round starts the gallery twice on its glass calibration scene, with 32 replay passes a frame:
# once with the solid fallback in place of the glass, once with glass=again, which draws the
# backdrop in every frame. scripts/glass-weight.ts works out the weight from the log.
#
# On every exit it puts back debug.framebind.renderer, which must be empty at the start, and
# debug.framebind.frame_stats, and stops the gallery.
# Tests: scripts/glass-weight-test.sh and scripts/glass-weight.test.ts.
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

# shellcheck source=scripts/measure.sh
MEASURE_SOURCE_ONLY=1 source "$scripts_dir/measure.sh" release

GALLERY="dev.framebind.gallery"
RENDERER_PROP="debug.framebind.renderer"
SOLID="clamp=0,opaque=0,replay=32,open=glass_weight"
GLASS="$SOLID,glass=again"
# Replay lines a run waits for, one for each 20 frames. With 32 passes a frame the renderer drops
# many of the scene's 600 frames. glass-weight.ts needs more than 5 lines.
WANTED_LINES=10
WAIT_S="${GLASS_WEIGHT_WAIT_S:-60}"

fail() {
  echo "error: $1" >&2
  exit 1
}

PROP_SET=0
work=""
cleanup() {
  local status=$?
  # A step that fails must not keep the next one from running.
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

# The log of process $1 since phone time $2. The phone's clock is read to the second, so by time
# alone the log could hold lines of the run before.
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

# Starts the gallery with property $3 and adds its lines to $work/log, under a line that names the
# arm $1 and the round $2.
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
