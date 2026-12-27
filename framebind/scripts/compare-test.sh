#!/usr/bin/env bash
# Tests compare.sh against output recorded on the test phone (scripts/fixtures/compare/) and
# hand-made edge cases. Needs no device: `adb`, `sleep` and the script's clock (`now_s`) are
# replaced by shell functions before compare.sh is sourced, so no call can reach a phone.
# The recorded gfxinfo-twin.txt is trimmed (the frame-time lines and the counters only), so its lack
# of GPU lines tells nothing about the phone; handmade-gfxinfo-gpu-twin.txt adds them from the
# line format, from memory of the Android source.
# Fixtures named handmade-* were written by hand (edge cases with no recording); the others
# are recorded output with vendor names, tokens and the panel id replaced by placeholders.
# window-list-<app>.txt is one 30 s List window: the baseline poll, 61 --latency polls, the ten
# input records, /proc at both ends and the clock readings, one "### <name>" section each.
# Usage: scripts/compare-test.sh (exits non-zero when a case fails)
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fx="$here/fixtures/compare"
work="$(mktemp -d "${TMPDIR:-/tmp}/compare-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT

# The lines of section $1 of file $2 (between "### $1" and the next "### ").
section() {
  awk -v s="### $1" '$0 == s { p = 1; next } /^### / { p = 0 } p' "$2"
}

# --- The fake device -------------------------------------------------------------------------
# Every call is logged. Unknown calls fail and are recorded as unexpected. State lives in files:
# adb is called inside command substitutions.
: >"$work/log"
: >"$work/unexpected"
FAKE_FOCUS="app"        # app | dialog | shade | anr | crash | lock
FAKE_REMOTE=""          # "lost": the phone's own check in the input command finds another window
FAKE_LATENCY="latency-3.txt"   # served by --latency outside a recorded window
FAKE_WINDOW=""          # a window-list-<app>.txt served from the next /proc read on
FAKE_DUMP="$fx/handmade-ui-dump-gallery.xml"
FAKE_DUMP_SEQ=""        # space-separated dump files served one per `uiautomator dump` (the last repeats)
FAKE_THERMAL="$fx/thermalservice.txt"
FAKE_BATTERY="$fx/battery.txt"
FAKE_LOW_POWER=0
FAKE_SERVICES="activity"   # what `dumpsys -l` lists
FAKE_STATS_BEFORE="$fx/batterystats-gallery.txt"   # the first batterystats read, then:
FAKE_STATS_AFTER="$fx/batterystats-gallery.txt"
FAKE_FONT="1.0"
FAKE_FINGERPRINT="Xiaomi/phone/phone:16/BP2A/1:user/release-keys"
FAKE_WM_SIZE=$'Physical size: 1268x2756\r'
FAKE_TIMESTATS="$fx/timestats-list-gallery.txt"
FAKE_LAYERS="$fx/layers-gallery.txt"
FAKE_LOGCAT="$fx/host-log-gallery.txt"   # the gallery's Framebind log lines
FAKE_TWIN_LOGCAT="$fx/handmade-twin-log-images-compose.txt"   # the Compose twin's images= lines
FAKE_GFXINFO="$fx/gfxinfo-twin.txt"
# The return start (return:list): the output of `cat /proc/uptime; am start -W ...; cat /proc/uptime`
# and the --latency poll that every poll after it gets ($work/returned marks that it ran).
FAKE_RETURN="$fx/handmade-return-start-hot.txt"
FAKE_RETURN_LATENCY="$fx/handmade-latency-return.txt"
FAKE_LAYERS_RETURN=""   # the --list after the return, when the new surface has another layer id
# The phone's debug.framebind.renderer lives in $work/renderer (adb runs in subshells).
fake_set_renderer() {
  if [ "$1" = "''" ]; then : >"$work/renderer"; else printf '%s\n' "$1" >"$work/renderer"; fi
}
# The phone's debug.framebind.frame_stats lives in $work/frame_stats.
fake_set_frame_stats() {
  if [ "$1" = "''" ]; then : >"$work/frame_stats"; else printf '%s\n' "$1" >"$work/frame_stats"; fi
}
setn() { echo "$2" >"$work/$1.tmp" && mv "$work/$1.tmp" "$work/$1"; }
getn() { command cat "$work/$1" 2>/dev/null || echo 0; }
reset_fake() {
  rm -f "$work/returned"
  : >"$work/log"
  : >"$work/tlog"
  setn latency 0
  setn wpoll 0
  setn winput 0
  setn wproc 0
  setn clock 0
  setn win 0
  setn dumpn 0
}
reset_fake
# The UI dump the phone's file holds: FAKE_DUMP, or the next of FAKE_DUMP_SEQ (a dialog is another
# window: its dump comes after the tap that opens it).
fake_dump() {
  local n files
  if [ -z "$FAKE_DUMP_SEQ" ]; then command cat "$FAKE_DUMP"; return 0; fi
  n="$(getn dumpn)"
  setn dumpn $((n + 1))
  # shellcheck disable=SC2206
  files=($FAKE_DUMP_SEQ)
  if [ "$n" -ge "${#files[@]}" ]; then n=$((${#files[@]} - 1)); fi
  command cat "${files[$n]}"
}
fake_window() {
  case "$FAKE_FOCUS" in
    app) printf '  mCurrentFocus=Window{a1 u0 %s/%s.MainActivity}\r\n' "$pkg" "$pkg" ;;
    dialog) printf '  mCurrentFocus=Window{a2 u0 %s}\r\n' "$pkg" ;;
    anr) printf '  mCurrentFocus=Window{a3 u0 Application Not Responding: %s}\r\n' "$pkg" ;;
    crash) printf '  mCurrentFocus=Window{a4 u0 Application Error: %s}\r\n' "$pkg" ;;
    lock) printf '  mCurrentFocus=Window{a5 u0 com.example.lock/com.example.lock.LockActivity}\r\n' ;;
    *) printf '  mCurrentFocus=Window{d4e5 u0 NotificationShade}\r\n' ;;
  esac
}
fake_remote() {
  if [ "$FAKE_REMOTE" = lost ]; then echo NOFOCUS; return 1; fi
  case "$FAKE_REMOTE $CMD" in "lost-keys "*keyevent*) echo NOFOCUS; return 1 ;; esac
  return 0
}
fake_latency() {
  local n
  if [ -e "$work/returned" ]; then
    command cat "$FAKE_RETURN_LATENCY"
    return 0
  fi
  if [ "$(getn win)" = 1 ]; then
    n="$(getn wpoll)"
    setn wpoll $((n + 1))
    if [ "$n" -eq 0 ]; then
      section base "$FAKE_WINDOW"
    else
      if [ "$n" -gt 61 ]; then n=61; fi
      section "poll $(printf '%03d' "$n")" "$FAKE_WINDOW"
    fi
    return 0
  fi
  local files f
  n="$(getn latency)"
  setn latency $((n + 1))
  # shellcheck disable=SC2206
  files=($FAKE_LATENCY)
  if [ "$n" -ge "${#files[@]}" ]; then n=$((${#files[@]} - 1)); fi
  f="${files[$n]}"
  command cat "$fx/$f"
}
fake_input() {
  local n
  if [ -n "$FAKE_WINDOW" ] && [ "$(getn win)" = 1 ]; then
    n="$(getn winput)"
    setn winput $((n + 1))
    section "input $(printf '%02d' "$n")" "$FAKE_WINDOW"
  else
    printf '601600.00 0\n601600.10 0\n  RecentQueue: length=2\n    MotionEvent(action=DOWN), age=60ms\n    MotionEvent(action=UP), age=20ms\n601600.12 0\n'
  fi
}
fake_proc() {
  local n
  if [ -n "$FAKE_WINDOW" ]; then
    n="$(getn wproc)"
    setn wproc $((n + 1))
    if [ "$n" -eq 0 ]; then
      setn win 1
      section proc0 "$FAKE_WINDOW"
      return 0
    elif [ "$n" -eq 1 ]; then
      setn win 0
      section proc1 "$FAKE_WINDOW"
      return 0
    fi
  fi
  printf '601600.00 0\n8424 (x) S 1 1 0 0 -1 0 0 0 0 0 100 50 0 0 10 -10\n'
}
fake_clock() {
  local n
  n="$(getn clock)"
  setn clock $((n + 1))
  if [ -n "$FAKE_WINDOW" ]; then
    if [ "$n" -eq 0 ]; then section clock-before "$FAKE_WINDOW"; else section clock-after "$FAKE_WINDOW"; fi
    return 0
  fi
  printf 'Applications Memory Usage (in Kilobytes):\nUptime: 311631603 Realtime: 601615205\n'
}
adb() {
  CMD="$*"
  printf '%s\n' "$*" >>"$work/log"
  printf '%s\t%s\n' "$BASH_SUBSHELL" "$*" >>"$work/tlog"
  case "$*" in
    "shell dumpsys window") fake_window ;;
    "shell cat /proc/uptime; dumpsys SurfaceFlinger --latency "*) fake_latency ;;
    "shell cat /proc/uptime; am start "*) : >"$work/returned"; command cat "$FAKE_RETURN" ;;
    "shell if "*"; then cat /proc/uptime; input "*) if fake_remote; then fake_input; fi ;;
    "shell if "*"; then input "*) fake_remote || true ;;
    "shell dumpsys SurfaceFlinger --timestats -clear" | "shell dumpsys SurfaceFlinger --timestats -enable" | "shell dumpsys SurfaceFlinger --timestats -disable") ;;
    "shell dumpsys SurfaceFlinger --timestats -dump") command cat "$FAKE_TIMESTATS" ;;
    "shell dumpsys SurfaceFlinger") command cat "$fx/sf-dump-gallery.txt" ;;
    "shell dumpsys SurfaceFlinger --list")
      if [ -e "$work/returned" ] && [ -n "$FAKE_LAYERS_RETURN" ]; then command cat "$FAKE_LAYERS_RETURN"; else command cat "$FAKE_LAYERS"; fi
      ;;
    "shell uiautomator dump "*) echo "UI hierchary dumped to: ${*##* }" ;;
    "shell cat $UI_DUMP_PATH") fake_dump ;;
    "shell rm -f $UI_DUMP_PATH") ;;
    "shell pidof "*) echo 8424 ;;
    "shell cat /proc/uptime /proc/8424/stat") fake_proc ;;
    "shell dumpsys meminfo 1 | head -n 2") fake_clock ;;
    "shell date '+%m-%d %H:%M:%S.000'") echo "11-16 02:11:34.000" ;;
    "logcat -d -T 11-16 02:11:34.000 -s Framebind:I") command cat "$FAKE_LOGCAT" ;;
    "logcat -d -T 11-16 02:11:34.000 -s ComposeTwin:I") command cat "$FAKE_TWIN_LOGCAT" ;;
    "shell dumpsys gfxinfo "*) command cat "$FAKE_GFXINFO" ;;
    "devices") printf 'List of devices attached\nA1\tdevice\n' ;;
    "shell getprop debug.framebind.renderer") command cat "$work/renderer" 2>/dev/null || true ;;
    "shell setprop debug.framebind.renderer "*) fake_set_renderer "${CMD##* }" ;;
    "shell getprop debug.framebind.frame_stats") command cat "$work/frame_stats" 2>/dev/null || true ;;
    "shell setprop debug.framebind.frame_stats "*) fake_set_frame_stats "${CMD##* }" ;;
    "shell getconf CLK_TCK") echo 100 ;;
    "shell pm path "*) ;;
    "install -r "* | "shell cmd package compile "*) ;;
    "shell am force-stop "*) ;;
    "shell am start -W -n "*) command cat "$fx/am-start-gallery.txt" ;;
    "shell dumpsys meminfo dev.framebind.gallery") command cat "$fx/meminfo-gallery.txt" ;;
    "shell dumpsys meminfo dev.framebind.nativetwin") printf 'No process found for: dev.framebind.nativetwin\n' ;;
    "shell dumpsys meminfo dev.framebind.composetwin") command cat "$fx/meminfo-twin.txt" ;;
    "shell dumpsys gpu --gpumem") command cat "$fx/gpumem-gallery.txt" ;;
    "shell dumpsys battery reset" | "shell dumpsys battery unplug") ;;
    "shell dumpsys batterystats --charged "*) fake_batterystats ;;
    "shell dumpsys -l") printf '%s\r\n' "$FAKE_SERVICES" ;;
    "shell dumpsys android.hardware.power.stats.IPowerStats/default") printf 'powerstats reading %s\n' "$(grep -c batterystats "$work/log")" ;;
    "shell dumpsys thermalservice") command cat "$FAKE_THERMAL" ;;
    "shell getprop ro.product.model") echo "Phone" ;;
    "shell getprop ro.build.version.release") echo "16" ;;
    "shell getprop ro.build.fingerprint") echo "$FAKE_FINGERPRINT" ;;
    "shell dumpsys package dexopt") command cat "$fx/dexopt.txt" ;;
    "shell dumpsys package "*) command cat "$fx/package-gallery.txt" ;;
    "shell dumpsys battery") command cat "$FAKE_BATTERY" ;;
    "shell settings get global low_power") echo "$FAKE_LOW_POWER" ;;
    "shell settings get system font_scale") echo "$FAKE_FONT" ;;
    "shell settings get system "*) echo 1 ;;
    "shell wm size") printf '%s\n' "$FAKE_WM_SIZE" ;;
    "shell wm density") printf 'Physical density: 520\r\n' ;;
    "shell cmd uimode night") echo "Night mode: yes" ;;
    "shell dumpsys accessibility") command cat "$fx/accessibility.txt" ;;
    *)
      printf '%s\n' "$*" >>"$work/unexpected"
      return 1
      ;;
  esac
}
# batterystats: the before reading on the first call of a run, the after reading later.
fake_batterystats() {
  if [ "$(grep -c '^shell dumpsys batterystats' "$work/log")" -le 1 ]; then command cat "$FAKE_STATS_BEFORE"; else command cat "$FAKE_STATS_AFTER"; fi
}
# Waits are real but short. SLEEP_LOG, when set, names a file that gets each wait's length.
SLEEP_LOG=""
sleep() {
  if [ -n "$SLEEP_LOG" ]; then printf 'sleep %s\n' "$1" >>"$SLEEP_LOG"; fi
  command sleep 0.01
}
# The script's clock: a quarter second per call from the main shell; the input subshell (a
# second level of subshell) only reads it, so its waits do not move time.
setn clock4 4000
now_s() {
  local q
  q="$(getn clock4)"
  if [ "$BASH_SUBSHELL" -le 1 ]; then setn clock4 $((q + 1)); fi
  echo $((q / 4))
}

COMPARE_SOURCE_ONLY=1 source "$here/compare.sh"
# compare.sh defines now_s; the fake replaces it again.
now_s() {
  local q
  q="$(getn clock4)"
  if [ "$BASH_SUBSHELL" -le 1 ]; then setn clock4 $((q + 1)); fi
  echo $((q / 4))
}

failed=0
check() {
  if [ "$2" = "$3" ]; then
    echo "ok   $1"
  else
    echo "FAIL $1: got '$2', want '$3'"
    failed=1
  fi
}
status() {
  if ("$@"); then echo yes; else echo no; fi
}
# Fields $2.. of the "k=v" line $1, as "k=v k=v".
pick() {
  local line="$1" k out=""
  shift
  for k in "$@"; do out="$out${out:+ }$k=$(kv "$k" <<<"$line")"; done
  printf '%s' "$out"
}
# Inputs sent without a focus check just before them in the same shell (the input subshell of a
# window runs beside the polls, so its calls are told apart by their subshell level).
unchecked_inputs() {
  awk -F '\t' '$2 ~ /input (tap|swipe|keyevent|text) / && prev[$1] != "shell dumpsys window" { n++ } { prev[$1] = $2 } END { print n + 0 }' "$work/tlog"
}
# The number of inputs sent, in the main log.
inputs_sent() { grep -cE 'input (tap|swipe|keyevent|text) ' "$work/log" || true; }
# Lines of the recorder's misc.txt that answer command $1 ("$ <command>" then its output).
section_misc() {
  awk -v c="\$ $1" '$0 == c { p = 1; next } /^\$ / { p = 0 } p && NF'
}

check source-sends-nothing "$(wc -l <"$work/log" | tr -d ' ')" 0

# --- Layer picker (recorded --list of both apps) ----------------------------------------------
check layers-gallery "$(parse_layers dev.framebind.gallery <"$fx/layers-gallery.txt")" \
  "dev.framebind.gallery/dev.framebind.gallery.MainActivity#130608"
# The twin's list holds a stale ActivityRecord and a hex-prefixed container from a previous
# launch; neither starts with the package.
check layers-twin "$(parse_layers dev.framebind.nativetwin <"$fx/layers-twin.txt")" \
  "dev.framebind.nativetwin/dev.framebind.nativetwin.MainActivity#130622"
check layers-twin-absent "$(parse_layers dev.framebind.nativetwin <"$fx/layers-gallery.txt")" ""
check layers-probe "$(parse_layers dev.framebind.gallery <"$fx/layers-probe-gallery.txt")" \
  "dev.framebind.gallery/dev.framebind.gallery.MainActivity#129864"
check pick-one "$(pick_layer dev.framebind.gallery <"$fx/layers-gallery.txt" 2>/dev/null)" \
  "dev.framebind.gallery/dev.framebind.gallery.MainActivity#130608"
check pick-none "$(status pick_layer dev.framebind.nativetwin <"$fx/layers-gallery.txt" 2>/dev/null)" no
two_layers="$(command cat "$fx/layers-gallery.txt"; echo 'RequestedLayerState{dev.framebind.gallery/dev.framebind.gallery.MainActivity#129999 parentId=129998}')"
check pick-two "$(status pick_layer dev.framebind.gallery <<<"$two_layers" 2>/dev/null)" no
check pick-two-lists "$(pick_layer dev.framebind.gallery <<<"$two_layers" 2>&1 >/dev/null | grep -c 'MainActivity#')" 2
check plain-list-format "$(parse_layers dev.framebind.gallery <<<$'dev.framebind.gallery/dev.framebind.gallery.MainActivity#5\r\nfdb39ef dev.framebind.gallery/dev.framebind.gallery.MainActivity#4\r\n')" \
  "dev.framebind.gallery/dev.framebind.gallery.MainActivity#5"
LAYER_OVERRIDE_GALLERY="custom layer#1"
check layer-override "$(app_layer gallery)" "custom layer#1"
LAYER_OVERRIDE_GALLERY="it's"
check layer-quote-refused "$(status app_layer gallery 2>/dev/null)" no
LAYER_OVERRIDE_GALLERY=""

# --- UI dump bounds (recorded home and List screens; hand-made edge cases) -------------------
check bounds-home-gallery "$(parse_bounds List <"$fx/ui-dump-home-gallery.xml")" "189 594"
# The redesigned Home (handmade, derived from the gallery's layout at the Poco's size by the test
# `list_row_centre_is_the_scripts_tap`, not recorded on the phone): the List row's centre.
# The redesign's rows are named by their title, subtitle and value joined with ", " (AccessKit's
# Android adapter reads a row's name from its children, as TalkBack reads a native list item):
# a label matches a whole name or its first part, recorded on the Poco on 2026-12-11.
check bounds-home-redesign "$(parse_bounds List <"$fx/ui-dump-home-redesign-gallery.xml")" "633 1804"
check bounds-row-redesign "$(parse_bounds 'Row 3' <"$fx/ui-dump-list-redesign-gallery.xml")" "633 1228"
check bounds-joined-not-prefix "$(parse_bounds 'Row 1' <"$fx/handmade-ui-dump-joined-labels.xml")" ""
check bounds-joined-not-word "$(parse_bounds List <"$fx/handmade-ui-dump-joined-labels.xml")" ""
check bounds-home-twin "$(parse_bounds List <"$fx/ui-dump-home-twin.xml")" "188 605"
# Two "Text" nodes on the home screen: the Pages card's button comes first.
check bounds-text-first "$(parse_bounds_all Text <"$fx/ui-dump-home-gallery.xml" | tr '\n' ';')" "948 594;652 1558;"
check bounds-text-first-twin "$(parse_bounds Text <"$fx/ui-dump-home-twin.xml")" "939 605"
check bounds-row-gallery "$(parse_bounds 'Row 3' <"$fx/ui-dump-list-gallery.xml")" "633 1020"
check bounds-row-twin "$(parse_bounds 'Row 4' <"$fx/ui-dump-list-twin.xml")" "634 1256"
check bounds-not-prefix "$(parse_bounds Lis <"$fx/handmade-ui-dump-gallery.xml")" ""
check bounds-listen "$(parse_bounds List <"$fx/handmade-ui-dump-gallery.xml")" "148 572"
check bounds-text-attr "$(parse_bounds List <"$fx/handmade-ui-dump-twin.xml")" "150 580"
check bounds-missing "$(parse_bounds Lists <"$fx/handmade-ui-dump-gallery.xml")" ""
check bounds-parens "$(parse_bounds 'Slow (5 s)' <"$fx/handmade-ui-dump-gallery.xml")" "500 572"
check bounds-escaped "$(parse_bounds 'Fish & chips' <"$fx/handmade-ui-dump-twin.xml")" "50 750"
check bounds-hint "$(parse_bounds Email <"$fx/handmade-ui-dump-twin.xml")" "500 950"
check bounds-second "$(parse_bounds Delete 2 <"$fx/handmade-ui-dump-gallery.xml")" "900 1672"
check bounds-all "$(parse_bounds_all Delete <"$fx/handmade-ui-dump-gallery.xml" | tr '\n' ',')" "172 1072,900 1672,"
# "hint:<label>" matches the hint only. On the Fields page (recorded 2026-11-19, release builds)
# the Note card's title comes before the Note field in both apps, so a plain "Note" finds the
# title; the field is the only node whose hint is "Note".
check bounds-fields-title-gallery "$(parse_bounds Note <"$fx/ui-dump-fields-gallery.xml")" "162 2464"
check bounds-fields-title-twin "$(parse_bounds Note <"$fx/ui-dump-fields-twin.xml")" "161 2471"
check bounds-fields-note-gallery "$(parse_bounds "$FIELDS_NOTE" <"$fx/ui-dump-fields-gallery.xml")" "633 2607"
check bounds-fields-note-twin "$(parse_bounds "$FIELDS_NOTE" <"$fx/ui-dump-fields-twin.xml")" "634 2611"
check bounds-fields-name-gallery "$(parse_bounds "$FIELDS_NAME" <"$fx/ui-dump-fields-gallery.xml")" "633 637"
check bounds-fields-name-twin "$(parse_bounds "$FIELDS_NAME" <"$fx/ui-dump-fields-twin.xml")" "634 642"
check bounds-hint-only "$(parse_bounds hint:List <"$fx/handmade-ui-dump-gallery.xml")" ""
check bounds-hint-only-hit "$(parse_bounds hint:Email <"$fx/handmade-ui-dump-twin.xml")" "500 950"
check bounds-hint-all "$(parse_bounds_all hint:Note <"$fx/ui-dump-fields-twin.xml" | tr '\n' ',')" "634 2611,"

# --- SurfaceFlinger --latency: the probe polls -----------------------------------------------
lat1="$(command cat "$fx/latency-1.txt")"
lat2="$(command cat "$fx/latency-2.txt")"
lat3="$(command cat "$fx/latency-3.txt")"
check period-fling "$(parse_latency_period <<<"$lat1")" 8333333
check period-rest "$(parse_latency_period <<<"$lat3")" 16666667
check rows-lat1 "$(parse_latency <<<"$lat1" | wc -l | tr -d ' ')" 86
check rows-lat2 "$(parse_latency <<<"$lat2" | wc -l | tr -d ' ')" 126
check rows-lat3 "$(parse_latency <<<"$lat3" | wc -l | tr -d ' ')" 127
check rows-no-pending "$(parse_latency <<<"$lat1" | grep -c 9223372036854775807 || true)" 0
# lat1 and lat2 share 56 presented frames; the 57th common row is lat1's last frame, pending in
# lat1 (INT64_MAX) and presented in lat2. It is counted once.
check join-1-2 "$(join_latency <<<"$lat1"$'\n'"$lat2" | wc -l | tr -d ' ')" 156
check join-2-3 "$(join_latency <<<"$lat2"$'\n'"$lat3" | wc -l | tr -d ' ')" 172
check join-all "$(join_latency <<<"$lat1"$'\n'"$lat2"$'\n'"$lat3" | wc -l | tr -d ' ')" 202
check join-pending-once "$(join_latency <<<"$lat1"$'\n'"$lat2" | grep -c '^307531540982330 ')" 1
check join-sorted "$(join_latency <<<"$lat3"$'\n'"$lat1" | sort -n -c && echo sorted)" sorted
check join-after-baseline "$(join_latency 307531532771176 <<<"$lat2"$'\n'"$lat3" | wc -l | tr -d ' ')" 116
check join-window-edges "$(join_latency "" 307531100000000 307531200000000 <<<"$lat2" | wc -l | tr -d ' ')" 12
check join-empty-poll "$(join_latency <<<$'16666667\n0\t0\t0\n0\t0\t0\n' | wc -l | tr -d ' ')" 0
# Each frame carries the period of the first poll that saw it presented: lat3 says 16.67 ms but
# its frames shared with lat2 were first seen at 8.33 ms.
check join-period-first-poll "$(join_latency <<<"$lat2"$'\n'"$lat3" | awk '$2 == 16666667' | wc -l | tr -d ' ')" 46
check join-period-shared "$(join_latency <<<"$lat2"$'\n'"$lat3" | grep -c '^307531540982330 8333333$')" 1
check periods "$(latency_periods <<<"$lat1"$'\n'"$lat2"$'\n'"$lat3" | tr '\n' ' ')" "8333333 16666667 "
check suspect-overlapping "$(latency_suspect <<<"$lat1"$'\n'"$lat2"$'\n'"$lat3")" 0
# A poll of $2 presented frames from $1 on, and $3 unused rows (zeros, up to Android 16; Android 17
# prints no row for an unused place).
ring() { awk -v t="$1" -v n="$2" -v z="$3" 'BEGIN { print 8333333; for (i = 0; i < n; i++) printf "%d\t%d\t%d\n", t + i, t + i, t + i; for (i = 0; i < z; i++) print "0\t0\t0" }'; }
full_a="$(ring 1000 127 0)"$'\n'
full_b="$(ring 3000 127 0)"
part_b="$(ring 3000 126 1)"
check suspect-gap "$(latency_suspect <<<"$full_a$full_b")" 1
check suspect-not-full "$(latency_suspect <<<"$full_a$part_b")" 0
# Android 17 after a pause: 101 frames since the last poll and no zeros, so nothing was overwritten.
check suspect-no-zeros-not-full "$(latency_suspect <<<"$full_a$(ring 3000 101 0)")" 0
# A full ring there showed 122 to 127 rows (2026-12-26).
check suspect-no-zeros-full "$(latency_suspect <<<"$full_a$(ring 3000 122 0)")" 1
# Polls carry /proc/uptime before and after: the next poll starts 0.5 s after this one started.
check poll-sleep "$(poll_sleep <<<$'601615.00 1\n8333333\n601615.08 1\n')" 0.42
check poll-sleep-late "$(poll_sleep <<<$'601615.00 1\n8333333\n601615.70 1\n')" 0
check poll-sleep-unknown "$(poll_sleep <<<"$lat3")" 0.5

# --- Frame statistics: bursts, rest gaps, stalls, input-paced intervals (rulings C1, 2) -------
P=8333333
G=250000000
# $3 frames $2 ns apart from $1 ns, each with period $4 (default: $2).
frames_at() { awk -v t="$1" -v n="$3" -v s="$2" -v p="${4:-$2}" 'BEGIN { for (i = 0; i < n; i++) printf "%.0f %d\n", t + i * s, p }'; }
three="$( (frames_at 1000000000 $P 100; frames_at 3325000000 $P 100; frames_at 5650000000 $P 100) | sort -n)"
inputs3="990000000:1090000000 3000000000:3100000000 5300000000:5400000000"
stats3="$(present_stats "$inputs3" <<<"$three")"
check bursts-three "$(pick "$stats3" frames intervals avg_ms missed rest_gaps bursts stalls)" \
  "frames=300 intervals=297 avg_ms=8.33 missed=0 rest_gaps=2 bursts=3 stalls=0"
check bursts-rest-ms "$(pick "$stats3" rest_ms_total rest_ms_max)" "rest_ms_total=3000.00 rest_ms_max=1500.00"
stall100="$( (frames_at 1000000000 $P 50; frames_at $((1000000000 + 49 * P + 100000000)) $P 50) | sort -n)"
check stall-100ms "$(pick "$(present_stats "990000000:1000000000" <<<"$stall100")" missed missed_vsyncs stalls max_ms rest_gaps)" \
  "missed=1 missed_vsyncs=11 stalls=0 max_ms=100.00 rest_gaps=0"
stall400="$( (frames_at 1000000000 $P 50; frames_at $((1000000000 + 49 * P + 400000000)) $P 50) | sort -n)"
check stall-400ms "$(pick "$(present_stats "990000000:1000000000" <<<"$stall400")" stalls rest_gaps missed bursts max_ms)" \
  "stalls=1 rest_gaps=0 missed=1 bursts=2 max_ms=8.33"
rest200="$( (frames_at 1000000000 $P 50; frames_at $((1000000000 + 49 * P + 200000000)) $P 50) | sort -n)"
check rest-200ms-input "$(pick "$(present_stats "990000000:1000000000 1500000000:1510000000" <<<"$rest200")" rest_gaps missed stalls bursts)" \
  "rest_gaps=1 missed=0 stalls=0 bursts=2"
atg="$( (frames_at 1000000000 $P 50; frames_at $((1000000000 + 49 * P + G)) $P 50) | sort -n)"
check exactly-g "$(pick "$(present_stats "990000000:1000000000" <<<"$atg")" stalls missed bursts max_ms)" \
  "stalls=0 missed=1 bursts=1 max_ms=250.00"
mixed="$( (frames_at 1000000000 $P 60; frames_at $((1000000000 + 59 * P + 16666667)) 16666667 30) | sort -n)"
check sixty-hz-own-period "$(pick "$(present_stats "990000000:1000000000" <<<"$mixed")" missed render_hz)" \
  "missed=0 render_hz=120.0"
# A drag: one frame per MOVE (16.7 ms) between DOWN and UP + 100 ms is input paced.
paced="$( (frames_at 1000000000 16666667 6 $P; frames_at $((1000000000 + 5 * 16666667 + P)) $P 50) | sort -n)"
check input-paced "$(pick "$(present_stats "990000000:1080000000" <<<"$paced")" input_paced missed intervals)" \
  "input_paced=5 missed=0 intervals=50"
check input-paced-after-up "$(pick "$(present_stats "800000000:810000000" <<<"$paced")" input_paced missed)" \
  "input_paced=0 missed=5"
check probe-window "$(pick "$(join_latency 307531532771176 <<<"$lat2"$'\n'"$lat3" | present_stats "")" frames intervals avg_ms p99_ms max_ms missed)" \
  "frames=116 intervals=115 avg_ms=8.29 p99_ms=8.42 max_ms=8.44 missed=0"
check fling-probe "$(pick "$(join_latency <<<"$lat3" | present_stats "")" frames intervals avg_ms p99_ms max_ms missed)" \
  "frames=127 intervals=126 avg_ms=8.29 p99_ms=8.44 max_ms=8.46 missed=0"
check no-frames "$(pick "$(present_stats "" </dev/null)" frames intervals avg_ms bursts)" "frames=0 intervals=0 avg_ms=NA bursts=0"
times100="$(awk 'BEGIN { t = 1000000000; print t, 8333333; for (i = 1; i <= 100; i++) { t += i * 1000000; print t, 1000000000 } }')"
check p99-100 "$(pick "$(present_stats "" <<<"$times100")" intervals avg_ms p99_ms max_ms)" \
  "intervals=100 avg_ms=50.50 p99_ms=99.00 max_ms=100.00"
check missed-boundary "$(pick "$(present_stats "" <<<$'0 10000000\n15000000 10000000\n30000001 10000000\n')" missed)" "missed=1"
# Without the input clock: gaps over G are rest gaps, checked against the bursts declared.
check fallback-declared "$(pick "$(present_stats "" 3 <<<"$three")" rest_gaps gaps_unexplained)" "rest_gaps=2 gaps_unexplained=0"
check fallback-unexplained "$(pick "$(present_stats "" 2 <<<"$three")" gaps_unexplained)" "gaps_unexplained=1"
check clock-mode-no-unexplained "$(pick "$stats3" gaps_unexplained)" "gaps_unexplained=NA"
# A burst after a rest of 1 s or more whose first intervals are slow: still misses, also counted
# on their own row; after a shorter rest they are not.
slow_after() { (frames_at 1000000000 $P 20; awk -v t="$((1000000000 + 19 * P + $1))" 'BEGIN { printf "%.0f 8333333\n", t; printf "%.0f 8333333\n", t + 16666667 }'; frames_at $((1000000000 + 19 * P + $1 + 16666667 + P)) $P 20) | sort -n; }
check slow-at-start "$(pick "$(present_stats "990000000:1000000000 1300000000:1310000000 $((1000000000 + 19 * P + 1100000000)):$((1000000000 + 19 * P + 1100000000))" <<<"$(slow_after 1200000000)")" missed slow_at_burst_start rest_gaps)" \
  "missed=1 slow_at_burst_start=1 rest_gaps=1"
check slow-after-short-rest "$(pick "$(present_stats "990000000:1000000000 $((1000000000 + 19 * P + 200000000)):$((1000000000 + 19 * P + 200000000))" <<<"$(slow_after 300000000)")" missed slow_at_burst_start)" \
  "missed=1 slow_at_burst_start=0"

# --- The frames of each burst, push or pop, and their summary (page:transition, 2026-12-08) ----
# present_stats writes one row per presented frame to a sixth argument's file, with the label of
# its burst from a seventh ("push pop", alternating), and burst_summary reads that file. The
# fixtures are written by hand: handmade-bursts-120hz.txt is six bursts 2.1 s apart at a period of
# 8333333 ns (the polls' 120 Hz), with skipped refreshes (a 16666666 ns interval) at known places;
# handmade-bursts-60hz.txt has a 60 Hz push (period 16666667, no interval over it) and a pop whose
# first three frames carry the 60 Hz period and whose last three the 120 Hz one, with one
# 16666666 ns interval under each. The *-frames.tsv files are the rows they must give.
bf120="$fx/handmade-bursts-120hz.txt"
bf60="$fx/handmade-bursts-60hz.txt"
bfile="$work/burst-frames.tsv"
present_stats "" 6 0 0 "" "$bfile" "push pop" <"$bf120" >/dev/null
check burst-frames-120hz "$(command cat "$bfile")" "$(command cat "$fx/handmade-bursts-120hz-frames.tsv")"
# One skipped 120 Hz refresh counts, in each burst it falls in: pushes 1 and 5, pops 2 and 4 (twice);
# each is among a burst's first 8 intervals after a rest of 2 s, so it is also a slow start.
# The first interval is the one between a burst's first two frames: 8.33, 8.33 and 16.67 ms for
# the pushes, 16.67, 16.67 and 8.33 ms for the pops (nearest rank: the median is the 2nd of 3,
# the 90th percentile the 3rd).
check burst-summary-120hz "$(burst_summary "$bfile" push pop)" \
  "push_bursts=3 push_first_interval_p50_ms=8.33 push_first_interval_p90_ms=16.67 push_long_intervals=2 push_slow_at_burst_start=2 pop_bursts=3 pop_first_interval_p50_ms=16.67 pop_first_interval_p90_ms=16.67 pop_long_intervals=3 pop_slow_at_burst_start=3"
# The two phases' slow_at_burst_start add up to the statistics line's own count (no stall here).
check burst-slow-sums "$(( $(kv push_slow_at_burst_start <<<"$(burst_summary "$bfile" push pop)") + $(kv pop_slow_at_burst_start <<<"$(burst_summary "$bfile" push pop)") ))" "$(kv slow_at_burst_start <<<"$(present_stats "" 6 <"$bf120")")"
# The same file when the clock places the inputs (a tap or a key 10 ms before each burst's first frame).
present_stats "3090000000:3090000000:key 5190000000:5190000000:tap 7290000000:7290000000:key 9390000000:9390000000:tap 11490000000:11490000000:key" 6 1 0 "" "$bfile" "push pop" <"$bf120" >/dev/null
check burst-frames-120hz-clock "$(command cat "$bfile")" "$(command cat "$fx/handmade-bursts-120hz-frames.tsv")"
# 60 Hz: intervals of one period are not long; the same interval under the 120 Hz period is.
present_stats "" 2 0 0 "" "$bfile" "push pop" <"$bf60" >/dev/null
check burst-frames-60hz "$(command cat "$bfile")" "$(command cat "$fx/handmade-bursts-60hz-frames.tsv")"
check burst-summary-60hz "$(burst_summary "$bfile" push pop)" \
  "push_bursts=1 push_first_interval_p50_ms=16.67 push_first_interval_p90_ms=16.67 push_long_intervals=0 push_slow_at_burst_start=0 pop_bursts=1 pop_first_interval_p50_ms=16.67 pop_first_interval_p90_ms=16.67 pop_long_intervals=1 pop_slow_at_burst_start=1"
# The statistics line is the same with and without the file, and no file is written without it.
rm -f "$bfile"
check burst-stats-line-unchanged "$(present_stats "" 6 0 0 "" "" "" <"$bf120" | cksum) $([ ! -e "$bfile" ] && echo nofile)" \
  "$(present_stats "" 6 <"$bf120" | cksum) nofile"
check burst-stats-line-with-file "$(present_stats "" 6 0 0 "" "$bfile" "push pop" <"$bf120" | cksum)" \
  "$(present_stats "" 6 <"$bf120" | cksum)"
# A stall inside a burst (no input explains it) stays in that burst and counts as long; only a rest starts the next one.
stall_in_burst="$( (frames_at 1000000000 $P 3; frames_at $((1000000000 + 2 * P + 300000000)) $P 2; frames_at 3100000000 $P 3) | sort -n)"
check burst-stall-stats "$(pick "$(present_stats "3090000000:3090000000:key" 2 1 0 "" "$bfile" "push pop" <<<"$stall_in_burst")" stalls rest_gaps)" "stalls=1 rest_gaps=1"
check burst-stall-summary "$(burst_summary "$bfile" push pop)" \
  "push_bursts=1 push_first_interval_p50_ms=8.33 push_first_interval_p90_ms=8.33 push_long_intervals=1 push_slow_at_burst_start=0 pop_bursts=1 pop_first_interval_p50_ms=8.33 pop_first_interval_p90_ms=8.33 pop_long_intervals=0 pop_slow_at_burst_start=0"
# No frames: a header, and a summary with no numbers.
present_stats "" 0 0 0 "" "$bfile" "push pop" </dev/null >/dev/null
check burst-no-frames "$(command cat "$bfile")|$(burst_summary "$bfile" push pop)" \
  "burst	phase	frame	present_ns	interval_ns	period_ns	long	slow_start|push_bursts=0 push_first_interval_p50_ms=NA push_first_interval_p90_ms=NA push_long_intervals=0 push_slow_at_burst_start=0 pop_bursts=0 pop_first_interval_p50_ms=NA pop_first_interval_p90_ms=NA pop_long_intervals=0 pop_slow_at_burst_start=0"
rm -f "$bfile"

# --- The input clock (recorded) ---------------------------------------------------------------
wg="$fx/window-list-gallery.txt"
wt="$fx/window-list-twin.txt"
check clock-offset "$(parse_clock_offset < <(section clock-before "$wg"))" 289983602
check clock-offset-after "$(parse_clock_offset < <(section clock-after "$wt"))" 289983602
check clock-offset-missing "$(parse_clock_offset <<<$'Applications Memory Usage (in Kilobytes):\nNo process found for: 18129\n')" ""
inputs_g="$(awk '/^### input/ { print "### input"; p = 1; next } /^### / { p = 0 } p' "$wg" | parse_input_times 289983602)"
check input-records "$(grep -c . <<<"$inputs_g")" 10
check input-first "$(awk 'NR == 1 { printf "%.0f %.0f", $1 / 1e6, $2 / 1e6 }' <<<"$inputs_g")" "311631930 311632033"
check input-old-events-skipped "$(parse_input_times 289983602 <<<$'### input tap 0\n601615.50 1\n601615.65 1\n  RecentQueue: length=2\n    MotionEvent(action=DOWN), age=5436ms\n    MotionEvent(action=UP), age=5436ms\n601615.69 1\n')" "NA tap"

# --- The recorded List windows (one per app): the numbers of the controller's analysis -------
load_window() {
  A_BASE="$(section base "$1")"
  A_POLLS="$(awk '/^### poll/ { p = 1; next } /^### / { p = 0 } p' "$1")"
  A_INPUTS="$(awk '/^### input/ { print "### input"; p = 1; next } /^### / { p = 0 } p' "$1")"
  A_PROC0="$(section proc0 "$1")"
  A_PROC1="$(section proc1 "$1")"
  A_OFFSET="$(parse_clock_offset < <(section clock-before "$1"))"
  A_DECLARED=10
}
load_window "$wg"
analyse_window
check gallery-frames "$(pick "$W_FRAMES" frames bursts rest_gaps stalls input_paced missed missed_vsyncs)" \
  "frames=2023 bursts=10 rest_gaps=9 stalls=0 input_paced=46 missed=0 missed_vsyncs=0"
check gallery-bursts "$(kv burst_frames <<<"$W_FRAMES")" "202,202,202,202,202,202,203,203,203,202"
check gallery-rest-range "$(awk -v a="$(kv rest_ms_min <<<"$W_FRAMES")" -v b="$(kv rest_ms_max <<<"$W_FRAMES")" 'BEGIN { print (int(a + 0.5) == 1251 && int(b + 0.5) == 1334) ? "yes" : a " " b }')" yes
check gallery-render "$(pick "$W_FRAMES" render_hz median_ms)" "render_hz=120.7 median_ms=8.285"
check gallery-cpu "$W_TICKS $W_ELAPSED_CS $W_SUSPECT $W_PERIOD_MIN $W_PERIOD_MAX" "1217 3034 0 8333333 8333333"
check gallery-clock "$(kv input_clock <<<"$W_FRAMES")" 1
load_window "$wt"
analyse_window
check twin-frames "$(pick "$W_FRAMES" frames bursts rest_gaps stalls input_paced missed missed_vsyncs)" \
  "frames=3234 bursts=10 rest_gaps=9 stalls=0 input_paced=48 missed=0 missed_vsyncs=0"
check twin-bursts "$(kv burst_frames <<<"$W_FRAMES")" "323,323,323,323,323,323,323,324,325,324"
check twin-rest-range "$(awk -v a="$(kv rest_ms_min <<<"$W_FRAMES")" -v b="$(kv rest_ms_max <<<"$W_FRAMES")" 'BEGIN { print (int(a + 0.5) == 257 && int(b + 0.5) == 331) ? "yes" : a " " b }')" yes
check twin-render "$(pick "$W_FRAMES" render_hz median_ms)" "render_hz=120.7 median_ms=8.286"
check twin-cpu "$W_TICKS $W_ELAPSED_CS $W_SUSPECT" "2611 3033 0"
# The threshold alone would split the twin's 257-331 ms rests by chance; without the clock the
# declared bursts guard them.
A_OFFSET=""
analyse_window
check twin-no-clock "$(pick "$W_FRAMES" input_clock rest_gaps gaps_unexplained input_paced)" \
  "input_clock=0 rest_gaps=9 gaps_unexplained=0 input_paced=0"
check twin-no-clock-misses "$(kv missed <<<"$W_FRAMES")" 48
# The Motion window: taps, the panel resting at 60 Hz between bursts (ruling: slow intervals
# at the start of a burst stay misses, counted again on their own row).
wm="$fx/window-motion-gallery.txt"
load_window "$wm"
analyse_window
check motion-frames "$(pick "$W_FRAMES" frames bursts rest_gaps stalls input_paced missed missed_vsyncs slow_at_burst_start)" \
  "frames=1009 bursts=10 rest_gaps=9 stalls=0 input_paced=0 missed=8 missed_vsyncs=8 slow_at_burst_start=8"
check motion-bursts "$(kv burst_frames <<<"$W_FRAMES")" "92,94,94,93,94,108,109,109,108,108"
check motion-rest-range "$(awk -v a="$(kv rest_ms_min <<<"$W_FRAMES")" -v b="$(kv rest_ms_max <<<"$W_FRAMES")" 'BEGIN { print (int(a + 0.5) == 1094 && int(b + 0.5) == 1243) ? "yes" : a " " b }')" yes
check motion-median "$(kv median_ms <<<"$W_FRAMES")" 8.286
check motion-periods "$W_PERIOD_MIN $W_PERIOD_MAX" "8333333 16666667"
check motion-no-slow-period "$(join_latency <<<"$A_POLLS" | awk '$2 == 16666667' | wc -l | tr -d ' ')" 0
check motion-timestats "$(parse_timestats 'dev.framebind.gallery/dev.framebind.gallery.MainActivity#131081' <"$fx/timestats-motion-gallery.txt" | cut -d' ' -f1-4)" \
  "total=1006 dropped=0 records=2 rates=120/120,60/60"
check motion-mismatch "$(frames_mismatch 1009 1006)" 0

# --- Timestats (recorded; every record of the layer is summed) ------------------------------
check timestats-gallery-list "$(parse_timestats 'dev.framebind.gallery/dev.framebind.gallery.MainActivity#130608' <"$fx/timestats-list-gallery.txt" | cut -d' ' -f1-4)" \
  "total=2021 dropped=0 records=1 rates=120/120"
check timestats-twin-list "$(kv total < <(parse_timestats 'dev.framebind.nativetwin/dev.framebind.nativetwin.MainActivity#130622' <"$fx/timestats-list-twin.txt"))" 3238
check timestats-probe "$(parse_timestats 'dev.framebind.gallery/dev.framebind.gallery.MainActivity#129864' <"$fx/timestats.txt")" \
  "total=218 dropped=0 records=1 rates=120/120 average_fps=122.197 vote_hz=0.00 hist=8:213,16:5 p99_ms=16"
check timestats-missing "$(parse_timestats 'dev.framebind.gallery/dev.framebind.gallery.MainActivity#1' <"$fx/timestats.txt")" ""
check timestats-global-not-taken "$(kv total < <(parse_timestats none <"$fx/timestats.txt"))" 0
two_records="$(printf '%s\n' 'displayRefreshRate = 60 fps' 'renderRate = 60 fps' 'layerName = L#1' 'totalFrames = 40' 'droppedFrames = 1' 'present2present histogram is as below:' '8ms=0 16ms=40' 'displayRefreshRate = 120 fps' 'renderRate = 120 fps' 'layerName = L#1' 'totalFrames = 218' 'droppedFrames = 2' 'present2present histogram is as below:' '8ms=213 16ms=5' 'displayRefreshRate = 120 fps' 'renderRate = 120 fps' 'layerName = L#2' 'totalFrames = 7')"
check timestats-two-records "$(parse_timestats 'L#1' <<<"$two_records" | cut -d' ' -f1-4)" "total=258 dropped=3 records=2 rates=60/60,120/120"
check timestats-two-hist "$(pick "$(parse_timestats 'L#1' <<<"$two_records")" hist p99_ms)" "hist=8:213,16:45 p99_ms=16"
check frames-mismatch-ok "$(frames_mismatch 2023 2021)" 0
check frames-mismatch-3 "$(frames_mismatch 100 103)" 0
check frames-mismatch-4 "$(frames_mismatch 100 104)" 1
check frames-mismatch-pct "$(frames_mismatch 3234 3290)" 0
check frames-mismatch-big "$(frames_mismatch 3234 3400)" 1
check vote-gallery "$(parse_layer_vote 'dev.framebind.gallery/dev.framebind.gallery.MainActivity#130608' <"$fx/sf-dump-gallery.txt")" "0.00 Default NoPreference"
check vote-twin "$(parse_layer_vote 'dev.framebind.nativetwin/dev.framebind.nativetwin.MainActivity#130622' <"$fx/sf-dump-twin.txt")" "0.00 Default Normal"
check vote-30 "$(parse_layer_vote 'dev.framebind.gallery/dev.framebind.gallery.MainActivity#129915' <"$fx/sf-dump.txt")" "30.00 Default NoPreference"
check vote-none "$(parse_layer_vote 'dev.framebind.gallery/dev.framebind.gallery.MainActivity#129914' <"$fx/sf-dump.txt")" none
check active-hz "$(parse_active_hz <"$fx/sf-dump-gallery.txt")" 120.00

# --- CPU, start-up, memory, conditions (recorded unless stated) -----------------------------
check ticks "$(parse_ticks < <(section proc1 "$wg"))" 1369
check ticks-odd-name "$(parse_ticks <<<$'1.00 2\n25066 (framebind (ui)) S 1000 1000 0 0 -1 4194624 5000 0 10 0 1234 567 0 0')" 1801
check uptime-cs "$(parse_uptime_cs < <(section proc0 "$wg"))" 60161537
check am-start-gallery "$(parse_am_start <"$fx/am-start-gallery.txt")" "341 343"
check am-start-twin "$(parse_am_start <"$fx/am-start-twin.txt")" "487 490"
check am-start-missing "$(parse_am_start <<<"Status: ok")" ""
check thermal "$(parse_thermal <"$fx/thermalservice.txt")" 0
check compile-gallery "$(parse_compile_filter dev.framebind.gallery <"$fx/dexopt.txt")" run-from-apk
check compile-twin "$(parse_compile_filter dev.framebind.nativetwin <"$fx/dexopt.txt")" run-from-apk
check compile-prefix "$(parse_compile_filter dev.framebind <"$fx/dexopt.txt")" ""
check battery-mah "$(parse_battery_mah u0a539 <"$fx/batterystats-gallery.txt")" "3.29 3.29"
check battery-mah-twin "$(parse_battery_mah u0a542 <"$fx/batterystats-twin.txt")" "0.891 0.891"
check battery-mah-no-cpu "$(parse_battery_mah u0a1 <<<$'  UID u0a1: 1.5 fg: 1.5 (1s)\n      (on battery, screen on) cpu=0.004 (170ms)\n  UID u0a2: 2.0')" "1.5 NA"
check battery-mah-missing "$(parse_battery_mah u0a53 <"$fx/batterystats-gallery.txt")" ""
check uid-appid "$(parse_uid <"$fx/package-gallery.txt")" u0a539
check uid-twin "$(parse_uid <"$fx/package-twin.txt")" u0a542
check uid-userid "$(parse_uid <<<'    userId=10539')" u0a539
check version "$(parse_version_name <"$fx/package-gallery.txt")" 0.1.0
check battery-state "$(parse_battery_state <"$fx/battery.txt")" "level=77 powered=usb"
check a11y "$(parse_a11y <"$fx/accessibility.txt")" "touch=false bound=1"
check java-heap "$(parse_meminfo_row 'Java Heap' <"$fx/meminfo-gallery.txt")" 12436
check native-heap "$(parse_meminfo_row 'Native Heap' <"$fx/meminfo-twin.txt")" 13052
check meminfo-row-missing "$(parse_meminfo_row 'Nowhere' <"$fx/meminfo-gallery.txt")" ""
check meminfo-table "$(meminfo_table_kb 'GL mtrack' <"$fx/meminfo-gallery.txt") $(meminfo_table_kb 'EGL mtrack' <"$fx/meminfo-twin.txt")" "13072 23433"
check meminfo-table-missing "$(meminfo_table_kb 'Nowhere' <"$fx/meminfo-gallery.txt")" ""
check meminfo-process "$(status meminfo_has_process <"$fx/meminfo-gallery.txt") $(status meminfo_has_process <<<'No process found for: dev.framebind.gallery')" "yes no"
check gpu-recorded "$(parse_gpu_mem 8424 <"$fx/gpumem-gallery.txt") $(parse_gpu_mem 6894 <"$fx/gpumem-twin.txt")" "85372928 84750336"
check apk-one-abi "$(apk_one_abi_bytes 10242073 arm64-v8a <"$fx/unzip-gallery-release.txt")" \
  "total=4870481 lib=4780008 lib_uncompressed=4780008 dex=64100 res=1653"
check apk-no-lib "$(apk_one_abi_bytes 5000 arm64-v8a <<<$'  100  Defl:N  60  40% 01-01-1981 01:01 0  classes.dex\n')" \
  "total=5000 lib=0 lib_uncompressed=0 dex=60 res=0"
check host-stats "$(parse_host_stats <"$fx/host-log-gallery.txt")" \
  "lines=10 frames_min=120 ui_avg_us=882 ui_p99_us=2568 render_avg_us=343 render_p99_us=1563"
check host-stats-none "$(parse_host_stats <<<"x")" "lines=0"
check host-stats-short "$(parse_host_stats <<<$'a frames=120 ui_avg_us=1 ui_p99_us=5 render_avg_us=1 render_p99_us=5 atlas=1\nb frames=60 ui_avg_us=3 ui_p99_us=4 render_avg_us=3 render_p99_us=4 atlas=1')" \
  "lines=2 frames_min=60 ui_avg_us=2 ui_p99_us=5 render_avg_us=2 render_p99_us=5"
check gfxinfo "$(parse_gfxinfo <"$fx/gfxinfo-twin.txt")" "p50=6 p90=7 p99=9"
# GPU time per frame (2026-11-30). The twin's side: the "<N>th gpu percentile: <M>ms" lines of
# gfxinfo (handmade sample: the recorded one holds none; the frame-time reader is unchanged by them).
check gfxinfo-gpu "$(parse_gfxinfo_gpu <"$fx/handmade-gfxinfo-gpu-twin.txt")" "gpu_p50=2 gpu_p90=3 gpu_p99=6"
check gfxinfo-gpu-none "$(parse_gfxinfo_gpu <"$fx/gfxinfo-twin.txt")" ""
check gfxinfo-gpu-frame-times-unchanged "$(parse_gfxinfo <"$fx/handmade-gfxinfo-gpu-twin.txt")" "p50=6 p90=7 p99=9"
# GPU lines before the frame-time lines (CRLF too): each reader takes only its own lines, so a
# regex loosened to "<N>th .*percentile:" makes one of them read the other's number.
gpu_first=$'50th gpu percentile: 2ms\r\n90th gpu percentile: 3ms\r\n99th gpu percentile: 6ms\r\n50th percentile: 6ms\r\n90th percentile: 7ms\r\n95th percentile: 8ms\r\n99th percentile: 9ms\r\n'
frames_first=$'50th percentile: 6ms\r\n90th percentile: 7ms\r\n99th percentile: 9ms\r\n50th gpu percentile: 2ms\r\n90th gpu percentile: 3ms\r\n99th gpu percentile: 6ms\r\n'
check gfxinfo-gpu-lines-first "$(parse_gfxinfo <<<"$gpu_first") $(parse_gfxinfo_gpu <<<"$gpu_first")" "p50=6 p90=7 p99=9 gpu_p50=2 gpu_p90=3 gpu_p99=6"
check gfxinfo-gpu-lines-last "$(parse_gfxinfo <<<"$frames_first") $(parse_gfxinfo_gpu <<<"$frames_first")" "p50=6 p90=7 p99=9 gpu_p50=2 gpu_p90=3 gpu_p99=6"
check gfxinfo-gpu-crlf "$(parse_gfxinfo_gpu <<<$'50th gpu percentile: 12ms\r\n90th gpu percentile: 19ms\r\n99th gpu percentile: 30ms\r')" "gpu_p50=12 gpu_p90=19 gpu_p99=30"
# The gallery's side: the `report` lines (ten with a GPU time, two with gpu_ns=--, which are
# skipped); nearest-rank percentiles in ms.
check report-gpu "$(parse_report_gpu <"$fx/handmade-host-log-report-gallery.txt")" "samples=10 gpu_p50=1.1 gpu_p90=2.5 gpu_p99=3.1"
check report-gpu-none "$(parse_report_gpu <"$fx/host-log-gallery.txt")" "samples=0"
check report-gpu-all-unknown "$(parse_report_gpu <<<$'I Framebind: report ui_ns=1 render_ns=2 gpu_ns=-- replay_median_ns=--')" "samples=0"
check report-gpu-one "$(parse_report_gpu <<<$'I Framebind: report ui_ns=1 render_ns=2 gpu_ns=1500000 replay_median_ns=--')" "samples=1 gpu_p50=1.5 gpu_p90=1.5 gpu_p99=1.5"
# The gallery's images= lines (2026-12-20): the first line of the handmade log is the one the host
# test the_images_line_logs_with_frames printed (framebind-host); the others follow its format. A
# `retention images=` line between them is not read.
check images-stats "$(parse_images_stats <"$fx/handmade-host-log-images-gallery.txt")" \
  "lines=3 decodes=30 decode_p50_us=3900 decode_p95_us=9100 bytes_held_max=1048576 evictions=2"
check images-stats-none "$(parse_images_stats <"$fx/host-log-gallery.txt")" ""
check images-stats-retention-only "$(parse_images_stats <<<$'I Framebind: retention images=3 usage=31 kept=1 differing=0')" ""
check images-stats-crlf "$(parse_images_stats <<<$'images=2 decode_p50_us=5 decode_p95_us=7 bytes_held=64 evictions=1\r')" \
  "lines=1 decodes=2 decode_p50_us=5 decode_p95_us=7 bytes_held_max=64 evictions=1"
# The Compose twin's images= lines (2026-12-23, the images plan's twin page): its Images page logs
# the gallery's line field for field under the tag ComposeTwin (ImagesModel.kt), so the same
# reader takes them. The handmade log follows the line ImagesModelTest pins.
check images-stats-twin "$(parse_images_stats <"$fx/handmade-twin-log-images-compose.txt")" \
  "lines=3 decodes=40 decode_p50_us=4000 decode_p95_us=9500 bytes_held_max=6291456 evictions=3"
check host-stats-images-unchanged "$(parse_host_stats <"$fx/handmade-host-log-images-gallery.txt")" \
  "lines=3 frames_min=120 ui_avg_us=853 ui_p99_us=2429 render_avg_us=368 render_p99_us=1563"
misc="$(command cat "$fx/misc.txt")"
check display-default "$(display_state "$(section_misc 'wm size' <<<"$misc")" "$(section_misc 'wm density' <<<"$misc")")" "size=1268x2756 density=520 default=yes"
check display-override "$(display_state $'Physical size: 1268x2756\nOverride size: 1080x2348' 'Physical density: 520')" "size=1080x2348 density=520 default=no"
check font-recorded "$(section_misc 'settings get system font_scale' <<<"$misc")" 0.9

# --- Focus (ruling I3): only the app's own windows ---------------------------------------------
pkg="dev.framebind.nativetwin"
# Whether focus_ok accepts the fake window list whose focus is $1 (FAKE_FOCUS).
focus_with() {
  FAKE_FOCUS="$1"
  status focus_ok "$pkg" <<<"$(fake_window)"
}
check focus-app "$(focus_with app)" yes
check focus-own-dialog "$(focus_with dialog)" yes
check focus-anr "$(focus_with anr)" no
check focus-crash "$(focus_with crash)" no
check focus-lock-screen "$(focus_with lock)" no
check focus-shade "$(focus_with shade)" no
FAKE_FOCUS="app"
check focus-prefix "$(status focus_ok dev.framebind.native <<<"$(fake_window)")" no

# --- The verdict rule (spec 7.2) and the summary -----------------------------------------------
check level-in-spread "$(verdict 100 30 120 5 1)" level
check level-at-spread "$(verdict 100 20 120 5 1)" level
check level-in-floor "$(verdict 8.30 0 8.35 0 0.1)" level
check level-at-floor "$(verdict 8.30 0 8.40 0 0.1)" level
check ahead "$(verdict 100 5 80 3 1)" ahead
check behind "$(verdict 100 5 121 20.5 0)" behind
check floor-kb "$(floor_for pss_kb)" 1024
check floor-gpu "$(floor_for gpu_bytes)" 1048576
check floor-interval "$(floor_for present_p99_ms)" 0.1
check floor-missed "$(floor_for missed_refreshes)" 1
check floor-vsyncs "$(floor_for w2_missed_vsyncs)" 1
check floor-stalls "$(floor_for stalls)" 1
check floor-ticks "$(floor_for cpu_ticks)" 2
check floor-startup "$(floor_for startup_total_ms)" 5
check floor-battery "$(floor_for battery_mah)" 0.02
check floor-size "$(floor_for size_total_bytes)" 1024
check median-odd "$(median_range <<<$'5\n1\n3\n')" "3 4"
check median-even "$(median_range <<<$'4\n1\n3\n2\n')" "2.5 3"

hdr=$'date\tapp\tvariant\trun\tscenario\tmeasure\tvalue\tunit\tmodel\tandroid\tapp_version\tcommit\tcompile_filter\tthermal_before\tbattery\tbrightness\tfont_scale\tdisplay\ttheme\taccessibility\ttime\tinvocation'
# row app run scenario measure value [unit] [commit] [font] [invocation] [app version]
row() {
  printf '2026-11-16\t%s\trelease\t%s\t%s\t%s\t%s\t%s\tPhone\t16\t%s\t%s\tspeed\t0\tlevel=80 powered=usb\tx\t%s\tsize=1268x2756 density=520 default=yes\tNight mode: no\ttouch=false bound=1\t10:00\t%s\n' \
    "$1" "$2" "$3" "$4" "$5" "${6:-count}" "${10:-0.1.0}" "${7:-abc1234}" "${8:-1.0}" "${9:-inv1}"
}
# rows app scenario measure v1 v2 v3 ...: one row per run.
rows() {
  local app="$1" sc="$2" m="$3" i=1 v
  shift 3
  for v in "$@"; do row "$app" "$i" "$sc" "$m" "$v"; i=$((i + 1)); done
}
srow() { grep -F "| $1 |" <<<"$2" | head -n 1; }
raw="$(printf '%s\n' "$hdr"
  rows twin settled pss_kb 100000 101000 100500
  rows gallery settled pss_kb 90000 90500 91000
  rows twin settled java_heap_kb 9000 9000 9000
  rows gallery settled java_heap_kb 2000 2000 2000
  rows twin settled frames 300 300 300
  rows gallery settled frames 250 250 250
  rows twin settled layer_vote none none none
  rows gallery settled layer_vote "30.00 Default NoPreference" none none)"
summary="$(summarise <<<"$raw")"
check summary-row "$(srow pss_kb "$summary")" "| pss_kb | count | 100500 | 1000 | 90500 | 1000 | 3 / 3 | ahead; hardware acceleration differs |"
check summary-info-heap "$(srow java_heap_kb "$summary")" "| java_heap_kb | count | 9000 | 0 | 2000 | 0 | 3 / 3 | — |"
check summary-info "$(srow frames "$summary")" "| frames | count | 300 | 0 | 250 | 0 | 3 / 3 | — |"
check summary-text "$(srow layer_vote "$summary")" "| layer_vote | count | none | — | 30.00 Default NoPreference, none | — | 3 / 3 | — |"
check summary-heading "$(grep -c -F -x '### settled (release, commit abc1234, invocation inv1)' <<<"$summary")" 1
check summary-conditions "$(grep -c -F 'font scale 1.0' <<<"$summary")" 1
# Fewer than 3 runs a side, or unequal counts: no verdict.
few="$(printf '%s\n' "$hdr"; rows twin settled pss_kb 100000 101000; rows gallery settled pss_kb 90000 90500)"
check summary-few-runs "$(srow pss_kb "$(summarise <<<"$few")" | awk -F' [|] ' '{ print $8 }')" "— (fewer than 3 runs a side) |"
uneq="$(printf '%s\n' "$hdr"; rows twin settled pss_kb 100000 101000 100500 100700; rows gallery settled pss_kb 90000 90500 91000)"
check summary-unequal "$(srow pss_kb "$(summarise <<<"$uneq")" | awk -F' [|] ' '{ print $8 }')" "— (unequal runs) |"
# Two invocations (the same dirty commit and app version, as in this project) make two tables:
# they are never merged, and an invalid run of one does not touch the other.
two_inv="$(printf '%s\n' "$hdr"; rows twin settled pss_kb 1 2 3; rows gallery settled pss_kb 1 2 3; for i in 1 2 3; do row twin $i settled pss_kb 5 kb abc1234 1.0 inv2; row gallery $i settled pss_kb 5 kb abc1234 1.0 inv2; done; row gallery 3 settled invalid lost-frames text abc1234 1.0 inv2)"
s_inv="$(summarise <<<"$two_inv")"
check summary-invocations "$(grep -c '^### settled' <<<"$s_inv")" 2
check summary-invocation-own-invalid "$(grep -F '| pss_kb |' <<<"$s_inv" | awk -F' [|] ' '{ print $7 }' | tr '\n' ',')" "3 / 3,2 / 2,"
# A run marked invalid is left out entirely; a frames mismatch leaves out its frame rows.
inval="$(printf '%s\n' "$hdr"
  rows twin page:list present_avg_ms 8.3 8.3 8.3 8.3
  rows gallery page:list present_avg_ms 8.3 8.3 8.3 9.9
  rows twin page:list cpu_ticks 100 100 100 100
  rows gallery page:list cpu_ticks 100 100 100 900
  row gallery 4 page:list invalid lost-frames text
  row twin 4 page:list frames_mismatch 1)"
s_inval="$(summarise <<<"$inval")"
check summary-invalid-run "$(srow cpu_ticks "$s_inval" | awk -F' [|] ' '{ print $7 }')" "3 / 3"
check summary-mismatch-run "$(srow present_avg_ms "$s_inval" | awk -F' [|] ' '{ print $7 }')" "3 / 3"
check summary-left-out "$(grep -c 'Pairs left out (a run invalid): 1\.' <<<"$s_inval")" 1
# Rulings I1 and 3: different render rates and different frame counts.
rate="$(printf '%s\n' "$hdr"
  rows twin page:motion render_hz 60 60 60
  rows gallery page:motion render_hz 120 120 120
  rows twin page:motion present_avg_ms 16.6 16.6 16.6
  rows gallery page:motion present_avg_ms 8.3 8.3 8.3
  rows twin page:motion frames 1000 1000 1000
  rows gallery page:motion frames 2000 2000 2000
  rows twin page:motion cpu_pct 10 10 10
  rows gallery page:motion cpu_pct 15 15 15
  rows twin page:motion cpu_ms_per_frame 1.00 1.00 1.00
  rows gallery page:motion cpu_ms_per_frame 0.50 0.50 0.50
  rows twin page:motion cpu_tick_ms 10 10 10
  rows gallery page:motion cpu_tick_ms 10 10 10)"
s_rate="$(summarise <<<"$rate")"
check summary-rate-differs "$(srow present_avg_ms "$s_rate" | awk -F' [|] ' '{ print $8 }')" "design differs: refresh rate |"
check summary-frames-differ "$(srow cpu_pct "$s_rate" | awk -F' [|] ' '{ print $8 }')" "design differs: frames drawn |"
check summary-per-frame-rate "$(srow cpu_ms_per_frame "$s_rate" | awk -F' [|] ' '{ print $8 }')" "design differs: refresh rate |"
same_rate="$(printf '%s\n' "$hdr"
  rows twin page:list render_hz 120.7 120.7 120.7
  rows gallery page:list render_hz 120.7 120.7 120.7
  rows twin page:list frames 2000 2000 2000
  rows gallery page:list frames 2000 2000 2000
  rows twin page:list cpu_tick_ms 10 10 10
  rows gallery page:list cpu_tick_ms 10 10 10
  rows twin page:list cpu_ms_per_frame 1.000 1.000 1.000
  rows gallery page:list cpu_ms_per_frame 0.995 0.995 0.995
  rows twin page:list w2_cpu_ms_per_frame 1.000 1.000 1.000
  rows gallery page:list w2_cpu_ms_per_frame 0.980 0.980 0.980)"
s_same="$(summarise <<<"$same_rate")"
# Floor of cpu_ms_per_frame: 2 ticks of 10 ms over 2000 frames = 0.01 ms.
check summary-per-frame-floor "$(srow cpu_ms_per_frame "$s_same" | awk -F' [|] ' '{ print $8 }')" "level |"
check summary-per-frame-beyond "$(srow w2_cpu_ms_per_frame "$s_same" | awk -F' [|] ' '{ print $8 }')" "ahead; pressed state differs |"
# Ruling I4: the dialog layer; I6: frames judged at rest.
wid="$(printf '%s\n' "$hdr"; rows twin page:widgets present_avg_ms 8 8 8; rows gallery page:widgets present_avg_ms 9 9 9; rows twin rest frames 0 0 0; rows gallery rest frames 5 5 5)"
s_wid="$(summarise <<<"$wid")"
check summary-dialog-layer "$(srow present_avg_ms "$s_wid" | awk -F' [|] ' '{ print $8 }')" "design differs: dialog layer |"
# page:refresh: the gallery's stepped spinner against an indicator that draws every frame.
ref="$(printf '%s\n' "$hdr"
  rows compose page:refresh frames 1900 1900 1900; rows gallery page:refresh frames 700 700 700
  rows compose page:refresh present_avg_ms 8 8 8; rows gallery page:refresh present_avg_ms 30 30 30
  rows compose page:refresh missed_refreshes 0 0 0; rows gallery page:refresh missed_refreshes 90 90 90
  rows compose page:refresh cpu_ms_per_frame 3 3 3; rows gallery page:refresh cpu_ms_per_frame 4 4 4
  rows compose page:refresh cpu_ticks 500 500 500; rows gallery page:refresh cpu_ticks 200 200 200)"
s_ref="$(summarise <<<"$ref")"
for m in present_avg_ms missed_refreshes cpu_ms_per_frame; do
  check "summary-refresh-$m" "$(srow "$m" "$s_ref" | awk -F' [|] ' '{ print $8 }')" "design differs: stepped against every frame |"
done
check summary-refresh-cpu "$(srow cpu_ticks "$s_ref" | awk -F' [|] ' '{ print $8 }')" "design differs: frames drawn |"
ref_same="$(printf '%s\n' "$hdr"; rows compose page:refresh cpu_ticks 500 500 500; rows gallery page:refresh cpu_ticks 200 200 200)"
check summary-refresh-cpu-same-frames "$(srow cpu_ticks "$(summarise <<<"$ref_same")" | awk -F' [|] ' '{ print $8 }')" "ahead; design differs: stepped against every frame |"
check summary-mixed-judged "$(srow present_avg_ms "$(summarise <<<"${ref//page:refresh/page:mixed}")" | awk -F' [|] ' '{ print $8 }')" "behind |"
check summary-rest-frames "$(srow frames "$s_wid" | awk -F' [|] ' '{ print $8 }')" "behind |"
plug="$(printf '%s\n' "$hdr"; rows twin page:plugins cpu_ticks 10 10 10; rows gallery page:plugins cpu_ticks 50 50 50)"
check summary-plugins-note "$(srow cpu_ticks "$(summarise <<<"$plug")" | awk -F' [|] ' '{ print $8 }')" "behind; plugin channel against direct calls |"
# GPU time per frame (page:list-gpu): HWUI's number (swap call to GPU fence, 1 ms buckets) and the
# gallery's (GPU execution time between timestamps) measure different things, so every row reads
# "design differs: measured differently", whatever the medians, and both numbers are shown. The
# sample count and the frames are information. A side with no GPU rows (Flutter has no gfxinfo)
# gets no verdict.
gpu_raw="$(printf '%s\n' "$hdr"
  rows twin page:list-gpu gpu_p50_ms 4 4 4
  rows gallery page:list-gpu gpu_p50_ms 1.5 1.5 1.5
  rows twin page:list-gpu gpu_p90_ms 5 5 5
  rows gallery page:list-gpu gpu_p90_ms 4.6 4.6 4.6
  rows twin page:list-gpu gpu_p99_ms 3 3 3
  rows gallery page:list-gpu gpu_p99_ms 6 6 6
  rows gallery page:list-gpu gpu_samples 30 31 30
  rows gallery page:list-gpu frames 2000 2000 2000
  rows twin page:list-gpu frames 3000 3000 3000)"
s_gpu="$(summarise <<<"$gpu_raw")"
check summary-gpu-no-verdict "$(for m in gpu_p50_ms gpu_p90_ms gpu_p99_ms; do srow "$m" "$s_gpu" | awk -F' [|] ' '{ print $8 }'; done | tr '\n' ' ')" "design differs: measured differently | design differs: measured differently | design differs: measured differently | "
check summary-gpu-both-numbers "$(srow gpu_p50_ms "$s_gpu" | awk -F' [|] ' '{ print $3 "/" $5 }')" "4/1.5"
check summary-gpu-info "$(srow gpu_samples "$s_gpu" | awk -F' [|] ' '{ print $8 }') $(srow frames "$s_gpu" | awk -F' [|] ' '{ print $8 }')" "— | — |"
check summary-gpu-note "$(grep -c -F 'measured differently on the two sides, so it gets no verdict' <<<"$s_gpu")" 1
check summary-gpu-note-largest "$(grep -c -F 'p99 is the largest of them' <<<"$s_gpu")" 1
check summary-gpu-note-bias "$(grep -c -F 'The bias favours the gallery' <<<"$s_gpu")" 1
gpu_two_runs="$(printf '%s\n' "$hdr"; rows twin page:list-gpu gpu_p50_ms 4 4; rows gallery page:list-gpu gpu_p50_ms 1.5 1.5)"
check summary-gpu-few-runs "$(srow gpu_p50_ms "$(summarise <<<"$gpu_two_runs")" | awk -F' [|] ' '{ print $8 }')" "— (fewer than 3 runs a side) |"
check summary-gpu-note-only-here "$(grep -c -F 'measured differently on the two sides' <<<"$summary")" 0
gpu_one_side="$(printf '%s\n' "$hdr"; rows gallery page:list-gpu gpu_p50_ms 1.5 1.5 1.5)"
check summary-gpu-one-side "$(srow gpu_p50_ms "$(summarise <<<"$gpu_one_side")" | awk -F' [|] ' '{ print $8 }')" "— |"
# Font scale and display size are recorded; a set whose two apps ran with different ones gets
# no verdict, the same 0.9 on both is judged.
fonts_differ="$(printf '%s\n' "$hdr"; for i in 1 2 3; do row twin $i settled pss_kb 100000 kb abc1234 0.9; row gallery $i settled pss_kb 90000 kb abc1234 1.0; done)"
check summary-conditions-differ "$(srow pss_kb "$(summarise <<<"$fonts_differ")" | awk -F' [|] ' '{ print $8 }')" "— (conditions differ between apps) |"
fonts_same="$(printf '%s\n' "$hdr"; for i in 1 2 3; do row twin $i settled pss_kb 100000 kb abc1234 0.9; row gallery $i settled pss_kb 90000 kb abc1234 0.9; done)"
s_fs="$(summarise <<<"$fonts_same")"
check summary-conditions-same "$(srow pss_kb "$s_fs" | awk -F' [|] ' '{ print $8 }') $(grep -c -F 'font scale 0.9;' <<<"$s_fs")" "ahead; hardware acceleration differs | 1"
# The OS build: rows with an os_build column ($1 for the twin, $2 for the gallery, read from
# stdin in the 22-column form above). A set that ran on more than one OS build gets no verdict,
# so a run on another OS (GrapheneOS against stock) is never judged against it.
with_os() {
  awk -F '\t' -v OFS='\t' -v twin="$1" -v gallery="$2" '
    NR == 1 { $22 = "os_build\t" $22; print; next }
    { $22 = ($2 == "twin" ? twin : gallery) "\t" $22; print }'
}
os_differ="$(with_os "stock/a:16" "graphene/b:16" <<<"$fonts_same")"
check summary-os-differ "$(srow pss_kb "$(summarise <<<"$os_differ")" | awk -F' [|] ' '{ print $8 }')" "— (OS builds differ) |"
os_same="$(with_os "stock/a:16" "stock/a:16" <<<"$fonts_same")"
s_os="$(summarise <<<"$os_same")"
check summary-os-same "$(srow pss_kb "$s_os" | awk -F' [|] ' '{ print $8 }') $(grep -c -F 'OS build stock/a:16.' <<<"$s_os")" "ahead; hardware acceleration differs | 1"
os_mixed_runs="$(with_os "stock/a:16" "stock/a:16" <<<"$fonts_same" | awk -F '\t' -v OFS='\t' 'NR > 1 && $4 == 3 { $22 = "stock/c:16" } { print }')"
check summary-os-mixed-runs "$(srow pss_kb "$(summarise <<<"$os_mixed_runs")" | awk -F' [|] ' '{ print $8 }')" "— (OS builds differ) |"
# A raw file is appended to only when its header is the current one: rows of a newer script
# under an older header (no os_build column) would put each value under the wrong name.
printf 'date\tapp\tvariant\trun\tscenario\tmeasure\tvalue\tunit\t%s\n' "$COND_HEADER" >"$work/raw-current.tsv"
printf '%s\n' "$hdr" >"$work/raw-old.tsv"
: >"$work/raw-empty.tsv"
check raw-header-missing "$(status raw_header_ok "$work/raw-none.tsv")" yes
check raw-header-empty "$(status raw_header_ok "$work/raw-empty.tsv")" yes
check raw-header-current "$(status raw_header_ok "$work/raw-current.tsv")" yes
check raw-header-old "$(status raw_header_ok "$work/raw-old.tsv")" no

# --- Device paths, with the fake device -------------------------------------------------------
pkg="dev.framebind.gallery"
CUR_APP=gallery
CUR_LAYER="layer"
SCREEN_W=1268
SCREEN_H=2756
reset_fake
FAKE_DUMP="$fx/ui-dump-home-gallery.xml"
open_page List >/dev/null
check open-page-log "$(tr '\n' '|' <"$work/log" | cut -d'|' -f1-5)" \
  "shell dumpsys window|shell uiautomator dump $UI_DUMP_PATH|shell cat $UI_DUMP_PATH|shell rm -f $UI_DUMP_PATH|shell dumpsys window"
check open-page-tap "$(sed -n 6p "$work/log" | grep -oE 'then input tap [0-9]+ [0-9]+')" "then input tap 189 594"
check open-page-output-has-no-dump "$(open_page List 2>&1 | grep -c 'hierarchy' || true)" 0
reset_fake
check open-page-missing-label "$(status open_page Nowhere 2>/dev/null)" no
# A row below the fold is looked for again after one fling up, and a label that is not there then
# either is an error, with that one fling the only swipe sent.
check open-page-scrolls-once "$(grep -c 'input swipe' "$work/log" || true)" 1
check open-page-found-sends-no-swipe "$(reset_fake; open_page List >/dev/null; grep -c 'input swipe' "$work/log" || true)" 0
FAKE_FOCUS="lock"
reset_fake
check dump-needs-focus "$(status ui_dump 2>/dev/null) $(grep -c uiautomator "$work/log" || true)" "no 0"
FAKE_FOCUS="app"

reset_fake
do_tap 10 20
fling
fling_down
hold 100 200 1000
drag 100 200 400 500 300
swipe_right 1000
key_back
type_text 'abc%sdef'
key_enter
key_home
check focus-before-every-input "$(unchecked_inputs)" 0
check inputs-sent "$(inputs_sent)" 10
check input-guarded "$(grep -cE '^shell if dumpsys window \| grep -m 1 mCurrentFocus= \| grep -qE .*; then .*input .*; else echo NOFOCUS; fi$' "$work/log")" 10
check fling-geometry "$(grep -m1 -oE 'input swipe [0-9 ]+[0-9]' "$work/log")" "input swipe 634 2067 634 689 100"
check text-quoted "$(grep -m1 -oE "input text '[^']*'" "$work/log")" "input text 'abc%sdef'"
reset_fake
LBL_NAMES=()
LBL_XY=()
check tap-unresolved "$(status tap_label Nowhere 2>/dev/null) $(inputs_sent)" "no 0"

reset_fake
FAKE_FOCUS="anr"
check anr-stops "$(status do_tap 10 20 2>/dev/null)" no
check anr-no-input "$(inputs_sent)" 0
check anr-name-not-printed "$(status do_tap 10 20 2>&1 | grep -c 'Application' || true)" 0
FAKE_FOCUS="app"

# Quiet: no new and no pending frame for 2 s (four polls 0.5 s apart).
reset_fake
FAKE_LATENCY="latency-1.txt latency-2.txt latency-3.txt"
check quiet "$(status wait_quiet layer)" yes
check quiet-polls "$(grep -c -- '--latency' "$work/log")" 7
check quiet-quoted "$(grep -m1 -- '--latency' "$work/log")" "shell cat /proc/uptime; dumpsys SurfaceFlinger --latency 'layer'; cat /proc/uptime"
FAKE_LATENCY="latency-3.txt"

# A frame window through the fake device: the gallery's recorded List window, end to end.
gl="dev.framebind.gallery/dev.framebind.gallery.MainActivity#130608"
reset_fake
FAKE_WINDOW="$wg"
CLOCK_OFFSET=289983602
frame_window gallery "$gl" 40 input_list 10
check window-frames "$(pick "$W_FRAMES" frames bursts rest_gaps input_paced missed)" "frames=2023 bursts=10 rest_gaps=9 input_paced=46 missed=0"
check window-ticks "$W_TICKS $W_ELAPSED_CS $W_SUSPECT" "1217 3034 0"
check window-inputs "$(inputs_sent)" 10
check window-focus "$(unchecked_inputs)" 0
check window-timestats "$(pick "$W_TIMESTATS" total) $W_MISMATCH" "total=2021 0"
check window-host "$W_INTERNAL" "lines=10 frames_min=120 ui_avg_us=882 ui_p99_us=2568 render_avg_us=343 render_p99_us=1563"
check window-no-app-dumps "$(grep -c 'meminfo dev\|gfxinfo\|uiautomator' "$work/log" || true)" 0
check window-timestats-after-last-poll "$(awk '/--latency/ { last = NR } /timestats -dump/ { d = NR } END { print (d == last + 1) ? "yes" : "no" }' "$work/log")" yes
check window-baseline-after-proc0 "$(awk '/^shell cat \/proc\/uptime \/proc\// && !p { p = NR } /--latency/ && !l { l = NR } END { print (p < l) ? "yes" : "no" }' "$work/log")" yes
FAKE_WINDOW=""

# emit_window: the rows of that window.
RAW="$work/raw.tsv"
COND="conditions"
VARIANT="debug"
: >"$RAW"
CLK_TCK=100
emit_window gallery 1 page:list ""
check emit-rows "$(cut -f6,7 "$RAW" | awk -F '\t' '$1 ~ /^(frames|present_avg_ms|missed_refreshes|missed_vsyncs|stalls|rest_gaps|input_paced|motion_ms|render_hz|cpu_ticks|cpu_pct|cpu_ms_per_frame|cpu_tick_ms|ts_total_frames|frames_mismatch|window_cs)$/ { printf "%s=%s ", $1, $2 }')" \
  "frames=2023 present_avg_ms=8.29 missed_refreshes=0 missed_vsyncs=0 stalls=0 rest_gaps=9 input_paced=46 motion_ms=17058.94 render_hz=120.7 window_cs=3034 cpu_ticks=1217 cpu_tick_ms=10 cpu_pct=40.11 cpu_ms_per_frame=6.016 ts_total_frames=2021 frames_mismatch=0 "
check emit-no-invalid "$(grep -c 'invalid' "$RAW" || true)" 0
W_SUSPECT=1
: >"$RAW"
emit_window gallery 1 page:list ""
check emit-invalid "$(awk -F '\t' '$6 == "invalid" { print $7 }' "$RAW")" lost-frames

# Whole scenarios through the fake device.
RAW="$work/raw.tsv"
: >"$RAW"
reset_fake
FAKE_DUMP="$fx/ui-dump-home-gallery.xml"
use_app gallery
scenario_settled gallery 1
check settled-layer "$CUR_LAYER" "$gl"
check settled-inputs "$(inputs_sent)" 5
check settled-focus "$(unchecked_inputs)" 0
check settled-dumps-removed "$(grep -c '^shell uiautomator dump' "$work/log") $(grep -c "^shell rm -f $UI_DUMP_PATH" "$work/log")" "1 1"
check settled-rows "$(cut -f2,4,5,6,7 "$RAW" | tr '\t\n' ' ,')" \
  "gallery 1 settled pss_kb 100742,gallery 1 settled egl_mtrack_kb 23433,gallery 1 settled gl_mtrack_kb 13072,gallery 1 settled native_heap_kb 16835,gallery 1 settled java_heap_kb 12436,gallery 1 settled gpu_bytes 85372928,"
# The app gone: the run fails rather than recording zeros.
use_app twin
check memory-no-process "$(status read_memory twin 1 settled 2>/dev/null)" no
use_app gallery
: >"$RAW"
reset_fake
scenario_launch gallery 2
check launch-rows "$(cut -f6,7 "$RAW" | awk 'NR <= 3' | tr '\t\n' '=,')" "startup_total_ms=341,startup_wait_ms=343,pss_kb=100742,"
check launch-no-input "$(inputs_sent)" 0

# page:list end to end: the recorded window first, then a quiet second window.
: >"$RAW"
reset_fake
setn clock4 8000
FAKE_WINDOW="$wg"
FAKE_DUMP="$work/dump-home-list.xml"
command cat "$fx/ui-dump-home-gallery.xml" "$fx/ui-dump-list-gallery.xml" >"$FAKE_DUMP"
CLOCK_OFFSET=289983602
scenario_page gallery 1 list
check page-list-frames "$(awk -F '\t' '$6 == "frames" { print $7 }' "$RAW" | tr '\n' ' ')" "2023 "
check page-list-w2 "$(awk -F '\t' '$6 == "w2_frames" { print $7 }' "$RAW")" 0
check page-list-focus "$(unchecked_inputs)" 0
check page-list-rows "$(awk -F '\t' '$5 != "page:list" || $2 != "gallery"' "$RAW" | wc -l | tr -d ' ')" 0
check page-list-no-invalid "$(grep -c 'invalid' "$RAW" || true)" 0
FAKE_WINDOW=""

# page:list-gpu (2026-11-30): GPU time per frame on the List flings. The gallery runs with the
# frame report on (debug.framebind.renderer=report=1, set before its launch, cleared after the
# scenario); the twin's run is the same input and reads gfxinfo's GPU percentiles. Only GPU rows
# are recorded. Every other scenario of the gallery runs with the report off (report=0): the
# gallery app turns the report on itself and its GPU timestamps cost the twins nothing, so the
# CPU and frame rows of page:list are measured with it off.
gpu_saved_raw="$RAW"
RAW="$work/gpu.tsv"
gpu_rows() { awk -F '\t' '{ printf "%s=%s ", $6, $7 }' "$RAW"; }
: >"$RAW"
reset_fake
setn clock4 8000
: >"$work/renderer"
FAKE_WINDOW="$wg"
FAKE_DUMP="$work/dump-home-list.xml"
FAKE_LOGCAT="$fx/handmade-host-log-report-gallery.txt"
CLOCK_OFFSET=289983602
use_app gallery
run_scenario page:list-gpu gallery 1
check gpu-gallery-rows "$(gpu_rows)" "frames=2023 gpu_samples=10 gpu_p50_ms=1.1 gpu_p90_ms=2.5 gpu_p99_ms=3.1 "
check gpu-gallery-scenario-name "$(awk -F '\t' '$5 != "page:list-gpu"' "$RAW" | wc -l | tr -d ' ')" 0
check gpu-gallery-no-cpu-rows "$(grep -c 'cpu_\|present_' "$RAW" || true)" 0
# One tap to open the List page, then the ten flings; every one after a focus check.
check gpu-gallery-input "$(inputs_sent) $(unchecked_inputs)" "11 0"
# Set (report=1) before the launch, read after the window, cleared after it; each write read back.
check gpu-prop-order "$(awk '/^shell setprop debug.framebind.renderer report=1$/ { printf "set " } /^shell am start -W/ { printf "start " } /^logcat -d/ { printf "read " } /^shell setprop debug.framebind.renderer .{2}$/ { printf "clear " }' "$work/log")" "set start read clear "
check gpu-prop-read-back "$(grep -c '^shell getprop debug.framebind.renderer$' "$work/log")" 2
check gpu-prop-restored "$RENDERER_PROP_SET|$(command cat "$work/renderer")" "0|"
# No report line in the window (frame_stats off, or a device with no GPU time): no GPU rows, a
# warning, and the property is still cleared.
: >"$RAW"
reset_fake
setn clock4 8000
FAKE_WINDOW="$wg"
FAKE_LOGCAT="$fx/host-log-gallery.txt"
run_scenario page:list-gpu gallery 1 2>"$work/warn"
check gpu-gallery-no-report "$(gpu_rows) $(grep -c 'no report line with a GPU time' "$work/warn") $RENDERER_PROP_SET|$(command cat "$work/renderer")" "frames=2023 gpu_samples=0  1 0|"
# The twin: no property, the same input, gfxinfo's GPU percentiles.
: >"$RAW"
reset_fake
setn clock4 8000
FAKE_WINDOW="$wt"
FAKE_GFXINFO="$fx/handmade-gfxinfo-gpu-twin.txt"
LAYER_OVERRIDE_TWIN="twin layer#1"
CLOCK_OFFSET="$(parse_clock_offset < <(section clock-before "$wt"))"
use_app twin
run_scenario page:list-gpu twin 1
check gpu-twin-rows "$(gpu_rows)" "frames=3234 gpu_p50_ms=2 gpu_p90_ms=3 gpu_p99_ms=6 "
check gpu-twin-no-property "$(grep -c 'setprop\|getprop' "$work/log" || true)" 0
# A gfxinfo with no GPU lines (the recorded sample is trimmed): no GPU rows and a warning.
: >"$RAW"
reset_fake
setn clock4 8000
FAKE_GFXINFO="$fx/gfxinfo-twin.txt"
run_scenario page:list-gpu twin 1 2>"$work/warn"
check gpu-twin-no-gpu-lines "$(gpu_rows) $(grep -c 'no GPU percentile line' "$work/warn")" "frames=3234  1"
FAKE_WINDOW=""
# The frame report is off in every other scenario of the gallery (report=0, set before the launch,
# cleared after the scenario) and on only in page:list-gpu; the twin never gets the property.
check report-value "$(for s in launch settled rest background battery page:list page:gestures page:widgets-stepped page:list-gpu; do gallery_report_value "$s"; done | tr '\n' ' ')" \
  "report=0 report=0 report=0 report=0 report=0 report=0 report=0 report=0 report=1 "
use_app gallery
for s in launch settled; do
  : >"$RAW"
  reset_fake
  : >"$work/renderer"
  run_scenario "$s" gallery 1
  check "gallery-$s-report-off" "$(awk '/^shell setprop debug.framebind.renderer report=0$/ { printf "set " } /^shell am start -W/ { printf "start " } /^shell setprop debug.framebind.renderer .{2}$/ { printf "clear " }' "$work/log")" "set start clear "
  check "gallery-$s-never-report-on" "$(grep -c 'report=1' "$work/log" || true) $RENDERER_PROP_SET|$(command cat "$work/renderer")" "0 0|"
done
# A scenario that fails still clears the property, and its failure is the run's.
reset_fake
: >"$work/renderer"
fail_status=0
(dispatch_scenario() { return 1; }; run_scenario launch gallery 1) 2>/dev/null || fail_status=$?
check gallery-failed-scenario-clears "$fail_status|$(grep -c "setprop debug.framebind.renderer ''" "$work/log")|$(command cat "$work/renderer")" "1|1|"
# A property the phone does not take stops the scenario before the app starts.
reset_fake
check gallery-prop-not-taken "$( (adb() { printf '%s\n' "$*" >>"$work/log"; }; dispatch_scenario() { echo started >>"$work/log"; }; run_scenario launch gallery 1) 2>/dev/null; echo $?) $(grep -c started "$work/log" || true)" "1 0"
# The twin gets no property in any scenario.
reset_fake
use_app twin
run_scenario launch twin 1 2>/dev/null || true
check twin-no-property-launch "$(grep -c 'setprop\|getprop debug.framebind' "$work/log" || true)" 0
use_app gallery
: >"$work/renderer"
FAKE_GFXINFO="$fx/gfxinfo-twin.txt"
FAKE_LOGCAT="$fx/host-log-gallery.txt"
LAYER_OVERRIDE_TWIN=""
use_app gallery
RAW="$gpu_saved_raw"

# page:feed (2026-11-30): the card feed, the heavy-screen twin of page:list. The gallery opens on
# its feed (S2) through the lab property (report=0,open=s2, within the 91-byte limit); Compose and
# Flutter open on their Feed page through the intent extra `--es open feed`; the platform-views twin
# has no feed. Before the flings the UI dump must hold "Card 1" (not "Card 10"). The flings are
# battery-ab.sh's feed swipe: 60% to 40% of the height over 300 ms, up and down in turn.
check page-feed "$(page_attrs feed)" "Feed 40 input_feed 10 0 1"
check feed-report-value "$(gallery_report_value page:feed)" "report=0,open=s2"
feed_value="$(gallery_report_value page:feed)"
check feed-value-within-limit "$([ "${#feed_value}" -le "$MAX_RENDERER_PROP_BYTES" ] && echo yes || echo no) $MAX_RENDERER_PROP_BYTES" "yes 91"
reset_fake
check renderer-value-too-long "$(status set_renderer_report "$(printf 'a%.0s' $(seq 1 92))" 2>/dev/null) $(grep -c 'setprop' "$work/log" || true)" "no 0"
check feed-scenario "$(scenario_list page:feed) $(scenario_list all | grep -c 'page:feed' || true)" "page:feed 0"
# The platform-views twin has none of the heavy pages (feed, sheets, transition): one message.
check feed-apps "$(APPS="gallery twin" status check_heavy_page_apps page:feed 2>"$work/refused") $(grep -c 'platform-views twin has no feed, sheets or transition page' "$work/refused") $(APPS="gallery compose" status check_heavy_page_apps page:feed) $(APPS="gallery flutter" status check_heavy_page_apps page:feed) $(APPS="gallery twin" status check_heavy_page_apps page:list)" "no 1 yes yes yes"
check heavy-pages-views-twin "$(for s in page:sheets page:transition; do APPS="gallery twin" status check_heavy_page_apps "$s" 2>/dev/null; APPS="gallery compose" status check_heavy_page_apps "$s"; done | tr '\n' ' ')" "no yes no yes "
check feed-third-app "$(for s in page:feed page:sheets page:transition; do APPS="gallery compose" status check_third_app "$s"; APPS="gallery flutter" status check_third_app "$s"; done | tr '\n' ' ')" "yes yes yes yes yes yes "
check heavy-pages-scenarios "$(for s in page:sheets page:transition; do scenario_list "$s"; done | tr '\n' ' ') $(scenario_list all | grep -c 'sheets\|transition' || true)" "page:sheets page:transition  0"
check page-sheets "$(page_attrs sheets)" "Sheets 40 input_sheets 20 0 0"
check page-transition "$(page_attrs transition)" "Transition 40 input_transition 20 0 0"
check sheets-report-value "$(gallery_report_value page:sheets) $(gallery_report_value page:transition)" "report=0,open=s3 report=0,open=s7"
# page:sheets-island (2026-12-03): page:sheets with the island dialog. The gallery opens with
# open=s9, the Compose twin with `--es open sheets-island`; the platform-views twin and the Flutter
# twin have no such page; it is not part of `all`.
check sheets-island-attrs "$(page_attrs sheets-island)" "Sheets 40 input_sheets 20 0 0"
check sheets-island-report-value "$(gallery_report_value page:sheets-island) $(page_lab_key sheets-island) $(page_lab_key sheets)" "report=0,open=s9 s9 s3"
check sheets-island-scenario "$(scenario_list page:sheets-island) $(scenario_list all | grep -c 'island' || true)" "page:sheets-island 0"
check sheets-island-apps "$(APPS="gallery twin" status check_heavy_page_apps page:sheets-island 2>"$work/refused") $(grep -c 'platform-views twin has no feed, sheets or transition page' "$work/refused") $(APPS="gallery compose" status check_heavy_page_apps page:sheets-island) $(APPS="gallery compose" status check_third_app page:sheets-island) $(APPS="gallery flutter" status check_third_app page:sheets-island 2>"$work/refused") $(grep -c 'Flutter twin has no island dialog page' "$work/refused")" "no 1 yes yes no 1"
# The feed check: "Card 1" exactly, in the dump taken before the window.
FAKE_DUMP="$fx/handmade-ui-dump-feed-gallery.xml"
reset_fake
check feed-shown "$(status check_shown feed "Card 1")" yes
FAKE_DUMP="$fx/ui-dump-home-gallery.xml"
check feed-not-shown-home "$(status check_shown feed "Card 1" 2>"$work/refused") $(grep -c "the feed is not shown (no 'Card 1' in the UI dump)" "$work/refused")" "no 1"
FAKE_DUMP="$fx/handmade-ui-dump-feed-scrolled-gallery.xml"
check feed-not-shown-scrolled "$(status check_shown feed "Card 1" 2>/dev/null)" no
# The gallery: property, launch, feed check, ten flings, one window and nothing else.
RAW="$work/feed.tsv"
: >"$RAW"
reset_fake
setn clock4 8000
: >"$work/renderer"
FAKE_WINDOW="$wg"
FAKE_DUMP="$fx/handmade-ui-dump-feed-gallery.xml"
CLOCK_OFFSET=289983602
use_app gallery
run_scenario page:feed gallery 1
check feed-gallery-launch "$(awk '/^shell setprop debug.framebind.renderer report=0,open=s2$/ { printf "set " } /^shell am start -W/ { printf "start " } /^shell setprop debug.framebind.renderer .{2}$/ { printf "clear " }' "$work/log")" "set start clear "
check feed-gallery-no-extra "$(grep -c -- '--es open' "$work/log" || true) $RENDERER_PROP_SET|$(command cat "$work/renderer")" "0 0|"
check feed-gallery-rows "$(awk -F '\t' '$6 == "frames" { print $7 }' "$RAW") $(awk -F '\t' '$5 != "page:feed"' "$RAW" | wc -l | tr -d ' ') $(grep -c 'w2_' "$RAW" || true)" "2023 0 0"
check feed-gallery-no-tap "$(inputs_sent) $(grep -c 'input tap' "$work/log" || true) $(unchecked_inputs)" "10 0 0"
feed_flings=""
for _ in 1 2 3 4 5; do feed_flings="${feed_flings}input swipe 634 1653 634 1102 300,input swipe 634 1102 634 1653 300,"; done
check feed-flings "$(grep -oE 'input swipe [0-9 ]+[0-9]' "$work/log" | tr '\n' ',')" "$feed_flings"
# No feed on the screen: the run stops before any input, with the property cleared.
reset_fake
setn clock4 8000
FAKE_DUMP="$fx/ui-dump-home-gallery.xml"
check feed-missing-stops "$(status run_scenario page:feed gallery 1 2>/dev/null) $(grep -c 'input swipe' "$work/log" || true)|$(command cat "$work/renderer")" "no 0|"
# The twins: the intent extra, no property.
FAKE_DUMP="$fx/handmade-ui-dump-feed-gallery.xml"
FAKE_WINDOW="$wt"
CLOCK_OFFSET="$(parse_clock_offset < <(section clock-before "$wt"))"
LAYER_OVERRIDE_COMPOSE="compose layer#1"
LAYER_OVERRIDE_FLUTTER="flutter layer#1"
for t in compose flutter; do
  : >"$RAW"
  reset_fake
  setn clock4 8000
  use_app "$t"
  run_scenario page:feed "$t" 1
  check "feed-$t-launch" "$(grep -c "^shell am start -W -n $(app_pkg "$t")/.MainActivity --es open feed\$" "$work/log")" 1
  check "feed-$t-no-property" "$(grep -c 'setprop\|getprop debug.framebind' "$work/log" || true)" 0
  check "feed-$t-no-twin-log" "$(grep -c 'ComposeTwin' "$work/log" || true)" 0
  check "feed-$t-flings" "$(inputs_sent) $(grep -c 'input swipe [0-9 ]* 300;' "$work/log" || true)" "10 10"
  check "feed-$t-rows" "$(awk -F '\t' '$5 != "page:feed" || $2 != "'"$t"'"' "$RAW" | wc -l | tr -d ' ') $(grep -c 'w2_' "$RAW" || true)" "0 0"
done

# page:images (2026-12-19): the Images page. The gallery opens on it through open=images, the
# Compose twin through `--es open images`; the platform-views and Flutter twins have none. The dump
# must hold the hero's label; the window is ten of page:list's flings, forward and back in turn.
check page-images "$(page_attrs images)" "Images 40 input_images 10 0 1"
check images-report-value "$(gallery_report_value page:images) $(page_lab_key images)" "report=0,open=images images"
check images-scenario "$(scenario_list page:images) $(scenario_list all | grep -c 'images' || true) $(default_runs page:images)" "page:images 0 5"
check images-apps "$(APPS="gallery twin" status check_heavy_page_apps page:images 2>"$work/refused") $(grep -c 'platform-views twin has no Images page' "$work/refused") $(APPS="gallery compose" status check_heavy_page_apps page:images) $(APPS="gallery compose" status check_third_app page:images) $(APPS="gallery flutter" status check_third_app page:images 2>"$work/refused") $(grep -c 'Flutter twin has no Images page' "$work/refused")" "no 1 yes yes no 1"
FAKE_DUMP="$fx/handmade-ui-dump-images-gallery.xml"
reset_fake
check images-shown "$(status check_page_shown images)" yes
FAKE_DUMP="$fx/ui-dump-home-gallery.xml"
check images-not-shown-home "$(status check_page_shown images 2>"$work/refused") $(grep -c "the Images page is not shown (no 'Mountain by a lake' in the UI dump)" "$work/refused")" "no 1"
images_flings=""
for _ in 1 2 3 4 5; do images_flings="${images_flings}input swipe 634 2067 634 689 100,input swipe 634 689 634 2067 100,"; done
# The gallery: property, launch, page check, ten flings, one window.
RAW="$work/images.tsv"
: >"$RAW"
reset_fake
setn clock4 8000
: >"$work/renderer"
FAKE_WINDOW="$wg"
FAKE_DUMP="$fx/handmade-ui-dump-images-gallery.xml"
CLOCK_OFFSET=289983602
use_app gallery
run_scenario page:images gallery 1
check images-gallery-launch "$(awk '/^shell setprop debug.framebind.renderer report=0,open=images$/ { printf "set " } /^shell am start -W/ { printf "start " } /^shell setprop debug.framebind.renderer .{2}$/ { printf "clear " }' "$work/log")" "set start clear "
check images-gallery-rows "$(awk -F '\t' '$5 != "page:images"' "$RAW" | wc -l | tr -d ' ') $(grep -c 'w2_\|renderer_stage' "$RAW" || true) $(inputs_sent)" "0 0 10"
check images-gallery-flings "$(grep -oE 'input swipe [0-9 ]+[0-9]' "$work/log" | tr '\n' ',')" "$images_flings"
# No Images page on the screen: the run stops before any input, with the property cleared.
reset_fake
setn clock4 8000
FAKE_DUMP="$fx/ui-dump-home-gallery.xml"
check images-missing-stops "$(status run_scenario page:images gallery 1 2>/dev/null) $(grep -c 'input swipe' "$work/log" || true)|$(command cat "$work/renderer")" "no 0|"
# The Compose twin: the intent extra, no property.
FAKE_DUMP="$fx/handmade-ui-dump-images-gallery.xml"
FAKE_WINDOW="$wt"
CLOCK_OFFSET="$(parse_clock_offset < <(section clock-before "$wt"))"
LAYER_OVERRIDE_COMPOSE="compose layer#1"
: >"$RAW"
reset_fake
setn clock4 8000
use_app compose
run_scenario page:images compose 1
check images-compose-launch "$(grep -c "^shell am start -W -n $(app_pkg compose)/.MainActivity --es open images\$" "$work/log") $(grep -c 'setprop\|getprop debug.framebind' "$work/log" || true) $(inputs_sent)" "1 0 10"
check images-compose-log-read "$(grep -c '^logcat -d -T 11-16 02:11:34.000 -s ComposeTwin:I$' "$work/log") $(grep -c 'Framebind:I' "$work/log" || true)" "1 0"
check images-compose-rows "$(awk -F '\t' '$2 == "compose" && $6 ~ /^images_/ { printf "%s=%s ", $6, $7 }' "$RAW")" \
  "images_lines=3 images_decodes=40 images_evictions=3 images_decode_p50_us=4000 images_decode_p95_us=9500 images_bytes_held_max=6291456 "

# page:mixed, page:refresh, page:grid and page:sections (2026-12-26): the Lists page's screens. The
# gallery is opened by two labels, "Lists" on Home and the screen's row; the Compose twin through
# `--es open <name>`; the platform-views and Flutter twins have none. The dump must hold the first
# note, row, tile or header (for the grid also "Tile 9": the Lists page itself has a "Tile 1").
# Mixed, grid and sections get page:list's ten flings; refresh ten pulls
# from 30% to 70% of the height.
lists_pages="mixed refresh grid sections"
check lists-attrs "$(for p in $lists_pages; do page_attrs "$p"; done | tr '\n' ',')" \
  "Mixed 40 input_list 10 0 1,Refresh 40 input_refresh 10 1 0,Grid 40 input_list 10 0 1,Sections 40 input_list 10 0 1,"
check lists-row-labels "$(for p in $lists_pages list images; do lists_row_label "$p"; done | tr '\n' ',')" "Mixed heights,Pull to refresh,Grid,Sections,"
check lists-report-value "$(for p in $lists_pages; do gallery_report_value "page:$p"; page_lab_key "$p"; done | tr '\n' ' ')" "report=0 report=0 report=0 report=0 "
check lists-scenarios "$(for p in $lists_pages; do scenario_list "page:$p"; default_runs "page:$p"; done | tr '\n' ' ')" "page:mixed 5 page:refresh 5 page:grid 5 page:sections 5 "
check lists-not-in-all "$(scenario_list all | tr ' ' '\n' | grep -cE '^page:(mixed|refresh|grid|sections)$' || true)" 0
# What the run sends for each page: the drags of the window.
list_flings="$(for _ in 1 2 3 4 5 6 7 8 9 10; do printf 'input swipe 634 2067 634 689 100,'; done)"
refresh_pulls="$(for _ in 1 2 3 4 5 6 7 8 9 10; do printf 'input swipe 634 826 634 1929 400,'; done)"
d_home="$fx/handmade-ui-dump-home-lists-gallery.xml"
d_lists="$fx/handmade-ui-dump-lists-gallery.xml"
RAW="$work/lists.tsv"
for p in $lists_pages; do
  check "$p-apps" "$(APPS="gallery compose" status check_heavy_page_apps "page:$p") $(APPS="gallery compose" status check_third_app "page:$p")" "yes yes"
  check "$p-views-twin-refused" "$(APPS="gallery twin" status check_heavy_page_apps "page:$p" 2>"$work/refused") $(grep -c "platform-views twin has no Lists screens; page:$p runs against Compose" "$work/refused")" "no 1"
  check "$p-flutter-refused" "$(APPS="gallery flutter" status check_third_app "page:$p" 2>"$work/refused") $(grep -c "Flutter twin has no Lists screens; page:$p runs against Compose" "$work/refused")" "no 1"
  d_page="$fx/handmade-ui-dump-$p-gallery.xml"
  # The row's middle on the Lists page, and what the ten inputs are.
  case "$p" in mixed) row_y=534 ;; refresh) row_y=758 ;; grid) row_y=982 ;; sections) row_y=1206 ;; esac
  if [ "$p" = refresh ]; then want_moves="$refresh_pulls"; else want_moves="$list_flings"; fi
  # The gallery: no lab key, the two taps, the check, ten inputs, one window.
  : >"$RAW"
  reset_fake
  setn clock4 8000
  : >"$work/renderer"
  FAKE_WINDOW="$wg"
  FAKE_DUMP_SEQ="$d_home $d_lists $d_page"
  CLOCK_OFFSET=289983602
  use_app gallery
  run_scenario "page:$p" gallery 1
  check "$p-gallery-launch" "$(grep -c '^shell setprop debug.framebind.renderer report=0$' "$work/log") $(grep -c -- '--es open' "$work/log" || true) $RENDERER_PROP_SET|$(command cat "$work/renderer")" "1 0 0|"
  check "$p-gallery-taps" "$(grep -oE 'input tap [0-9]+ [0-9]+' "$work/log" | tr '\n' ',')" "input tap 633 2028,input tap 633 $row_y,"
  check "$p-gallery-moves" "$(grep -oE 'input swipe [0-9 ]+[0-9]' "$work/log" | tr '\n' ',') $(unchecked_inputs)" "$want_moves 0"
  check "$p-gallery-rows" "$(awk -F '\t' '$6 == "frames" { print $7 }' "$RAW") $(awk -F '\t' -v sc="page:$p" '$5 != sc' "$RAW" | wc -l | tr -d ' ') $(grep -c 'w2_' "$RAW" || true)" "2023 0 0"
  # The tap opened nothing: the run stops before any swipe, with the property cleared.
  reset_fake
  setn clock4 8000
  FAKE_DUMP_SEQ="$d_home $d_lists $d_lists"
  check "$p-missing-stops" "$(status run_scenario "page:$p" gallery 1 2>"$work/refused") $(grep -c 'screen is not shown' "$work/refused") $(grep -c 'input swipe' "$work/log" || true)|$(command cat "$work/renderer")" "no 1 0|"
  # The Compose twin: the intent extra, no property and no tap.
  : >"$RAW"
  reset_fake
  setn clock4 8000
  FAKE_WINDOW="$wt"
  FAKE_DUMP_SEQ="$d_page"
  CLOCK_OFFSET="$(parse_clock_offset < <(section clock-before "$wt"))"
  LAYER_OVERRIDE_COMPOSE="compose layer#1"
  use_app compose
  run_scenario "page:$p" compose 1
  check "$p-compose-launch" "$(grep -c "^shell am start -W -n $(app_pkg compose)/.MainActivity --es open $p\$" "$work/log") $(grep -c 'setprop\|getprop debug.framebind\|input tap' "$work/log" || true)" "1 0"
  check "$p-compose-moves" "$(grep -oE 'input swipe [0-9 ]+[0-9]' "$work/log" | tr '\n' ',')" "$want_moves"
done
FAKE_DUMP_SEQ=""

# page:glass and page:glass-gpu (2026-12-26): the List page under a glass capsule bar. The gallery
# starts in the Soft look, so it is brought there as a user does it: the Lab tab, the Look control's
# "Glass", the Home tab, the List row. The Compose twin starts on its page through `--es open glass`;
# the platform-views and Flutter twins have none. "Earlier today" is a header of the Glass list alone,
# so the check also shows that the look was changed.
check glass-attrs "$(page_attrs glass)" "Glass 40 input_list 10 0 1"
check glass-report-values "$(gallery_report_value page:glass) $(gallery_report_value page:glass-gpu) [$(page_lab_key glass)]" "report=0 report=1 []"
check glass-scenarios "$(scenario_list page:glass) $(default_runs page:glass) $(scenario_list page:glass-gpu) $(scenario_list all | tr ' ' '\n' | grep -c '^page:glass' || true)" "page:glass 5 page:glass-gpu 0"
for sc in page:glass page:glass-gpu; do
  check "$sc-apps" "$(APPS="gallery compose" status check_heavy_page_apps "$sc") $(APPS="gallery compose" status check_third_app "$sc")" "yes yes"
  check "$sc-views-twin-refused" "$(APPS="gallery twin" status check_heavy_page_apps "$sc" 2>"$work/refused") $(grep -c "platform-views twin has no glass page; $sc runs against Compose" "$work/refused")" "no 1"
  check "$sc-flutter-refused" "$(APPS="gallery flutter" status check_third_app "$sc" 2>"$work/refused") $(grep -c "Flutter twin has no glass page; $sc runs against Compose" "$work/refused")" "no 1"
done
glass_log="$fx/handmade-host-log-report-glass-gallery.txt"
# A frame's GPU time is the frame's own pass and the glass pass together, so a line counts only when
# it holds both: 7 of the 12 lines. A log with no glass time (every other scenario) gives nothing.
check glass-gpu-parse "$(parse_report_glass_gpu <"$glass_log")" "samples=7 gpu_p50=1.6 gpu_p90=2.9 gpu_p99=2.9 glass_gpu_p50=0.4 glass_gpu_p90=0.9 glass_gpu_p99=0.9"
check glass-gpu-parse-none "$(parse_report_glass_gpu <"$fx/handmade-host-log-report-gallery.txt")" "samples=0"
check glass-gpu-leaves-list-gpu "$(parse_report_gpu <"$glass_log")" "$(parse_report_gpu <"$fx/handmade-host-log-report-gallery.txt")"
check glass-live "$(status glass_is_live <"$glass_log") $(status glass_is_live <"$fx/handmade-host-log-glass-off-gallery.txt")" "yes no"
d_glass="$fx/handmade-ui-dump-glass-gallery.xml"
glass_way="$fx/handmade-ui-dump-home-glass-gallery.xml $fx/handmade-ui-dump-lab-glass-gallery.xml $fx/handmade-ui-dump-lab-glass-gallery.xml $fx/handmade-ui-dump-home-glass-gallery.xml"
glass_gallery() { # the scenario and the page's dump
  : >"$RAW"
  reset_fake
  setn clock4 8000
  : >"$work/renderer"
  FAKE_WINDOW="$wg"
  FAKE_DUMP_SEQ="$glass_way $2"
  CLOCK_OFFSET=289983602
  use_app gallery
  run_scenario "$1" gallery 1
}
RAW="$work/glass.tsv"
FAKE_LOGCAT="$fx/host-log-gallery.txt"
glass_gallery page:glass "$d_glass"
check glass-gallery-taps "$(grep -oE 'input tap [0-9]+ [0-9]+' "$work/log" | tr '\n' ',')" "input tap 1060 2571,input tap 351 540,input tap 209 2571,input tap 634 1500,"
check glass-gallery-moves "$(grep -oE 'input swipe [0-9 ]+[0-9]' "$work/log" | tr '\n' ',') $(unchecked_inputs)" "$list_flings 0"
check glass-gallery-property "$(grep -c '^shell setprop debug.framebind.renderer report=0$' "$work/log") $RENDERER_PROP_SET|$(command cat "$work/renderer")" "1 0|"
check glass-gallery-rows "$(awk -F '\t' '$6 == "frames" { print $7 }' "$RAW") $(awk -F '\t' '$5 != "page:glass"' "$RAW" | wc -l | tr -d ' ') $(grep -c "$(printf '\tpss_kb\t')" "$RAW" || true) $(grep -c "$(printf '\tgpu_bytes\t')" "$RAW" || true)" "2023 0 1 1"
# The look did not change, or the page did not open: no swipe, and the property cleared.
# (Not through `status`: the fake clock stands still in a second subshell, so a run that reached its
# window would never end.)
glass_ran=no
if glass_gallery page:glass "$fx/ui-dump-list-redesign-gallery.xml" 2>"$work/refused"; then glass_ran=yes; fi
check glass-missing-stops "$glass_ran $(grep -c 'glass page is not shown' "$work/refused") $(grep -c 'input swipe' "$work/log" || true)|$(command cat "$work/renderer")" "no 1 0|"
# Glass that the renderer turned solid is not glass: the run records no row.
FAKE_LOGCAT="$fx/handmade-host-log-glass-off-gallery.txt"
glass_ran=no
if glass_gallery page:glass "$d_glass" 2>"$work/refused"; then glass_ran=yes; fi
check glass-solid-stops "$glass_ran $(grep -c 'drew its glass solid' "$work/refused") $(wc -l <"$RAW" | tr -d ' ')" "no 1 0"
FAKE_LOGCAT="$glass_log"
glass_gallery page:glass-gpu "$d_glass"
check glass-gpu-gallery-rows "$(awk -F '\t' '{ printf "%s=%s ", $6, $7 }' "$RAW")" "frames=2023 gpu_samples=7 gpu_p50_ms=1.6 gpu_p90_ms=2.9 gpu_p99_ms=2.9 glass_gpu_p50_ms=0.4 glass_gpu_p90_ms=0.9 glass_gpu_p99_ms=0.9 "
check glass-gpu-gallery-property "$(grep -c '^shell setprop debug.framebind.renderer report=1$' "$work/log")" 1
# The Compose twin: the extra, no tap, the same flings; gfxinfo's GPU percentiles in the GPU scenario.
glass_compose() {
  : >"$RAW"
  reset_fake
  setn clock4 8000
  FAKE_WINDOW="$wt"
  FAKE_DUMP_SEQ="$d_glass"
  CLOCK_OFFSET="$(parse_clock_offset < <(section clock-before "$wt"))"
  LAYER_OVERRIDE_COMPOSE="compose layer#1"
  use_app compose
  run_scenario "$1" compose 1
}
glass_compose page:glass
check glass-compose-launch "$(grep -c "^shell am start -W -n $(app_pkg compose)/.MainActivity --es open glass\$" "$work/log") $(grep -c 'setprop\|getprop debug.framebind\|input tap' "$work/log" || true)" "1 0"
check glass-compose-moves "$(grep -oE 'input swipe [0-9 ]+[0-9]' "$work/log" | tr '\n' ',')" "$list_flings"
check glass-compose-memory "$(grep -c "$(printf '\tpss_kb\t')" "$RAW" || true)" 1
glass_gfxinfo_before="$FAKE_GFXINFO"
FAKE_GFXINFO="$fx/handmade-gfxinfo-gpu-twin.txt"
glass_compose page:glass-gpu
check glass-gpu-compose-rows "$(awk -F '\t' '{ printf "%s=%s ", $6, $7 }' "$RAW")" "frames=3234 gpu_p50_ms=2 gpu_p90_ms=3 gpu_p99_ms=6 "
check glass-gpu-compose-launch "$(grep -c -- '--es open glass$' "$work/log")" 1
FAKE_GFXINFO="$glass_gfxinfo_before"
FAKE_LOGCAT="$fx/host-log-gallery.txt"
FAKE_DUMP_SEQ=""
# The summary: no verdict for GPU time, and the note names the glass pass.
s_glass_gpu="$(summarise <<<"$(printf '%s\n' "$hdr"
  rows compose page:glass-gpu gpu_p50_ms 4 4 4
  rows gallery page:glass-gpu gpu_p50_ms 1.5 1.5 1.5
  rows gallery page:glass-gpu glass_gpu_p50_ms 0.8 0.8 0.8)")"
check glass-gpu-summary "$(srow gpu_p50_ms "$s_glass_gpu" | awk -F' [|] ' '{ print $8 }') $(srow glass_gpu_p50_ms "$s_glass_gpu" | awk -F' [|] ' '{ print $5 "/" $8 }') $(grep -c -F 'measured differently on the two sides, so it gets no verdict' <<<"$s_glass_gpu") $(grep -c -F 'the glass pass included' <<<"$s_glass_gpu")" "design differs: measured differently | 0.8/— | 1 1"

# An A/B stage arm (2026-12-19), as battery-ab.sh's: `gallery:<key>=<value>` in --apps is the
# gallery with that renderer switch added to its value in every scenario; the app column stays
# `gallery`, each gallery run adds a renderer_stage row, and the raw file name ends in the switch.
check arm-parse "$(parse_apps gallery:picture_atlas=1,compose && echo "$APPS|$GALLERY_STAGE")" "gallery compose|picture_atlas=1"
check arm-parse-srgb "$(parse_apps compose,gallery:picture_srgb=1 && echo "$APPS|$GALLERY_STAGE")" "compose gallery|picture_srgb=1"
check arm-parse-plain "$(parse_apps gallery,twin && echo "$APPS|$GALLERY_STAGE")" "gallery twin|"
for bad in gallery:open=s2 gallery:report=1 gallery:Picture=1 gallery:picture_atlas gallery:picture_atlas= gallery:=1 'gallery:a=1=2' gallery:a-b=1; do
  check "arm-refused-$bad" "$(status parse_apps "$bad,compose" 2>"$work/refused") $(grep -c 'is not a gallery arm' "$work/refused")" "no 1"
done
check arm-two-galleries "$(status parse_apps gallery,gallery:picture_atlas=1 2>"$work/refused") $(grep -c 'name the gallery once' "$work/refused")" "no 1"
check arm-report-values "$(GALLERY_STAGE=picture_atlas=1; for s in page:images page:list page:list-gpu; do gallery_report_value "$s"; done | tr '\n' ' ')" "report=0,open=images,picture_atlas=1 report=0,picture_atlas=1 report=1,picture_atlas=1 "
check arm-raw-file "$(GALLERY_STAGE=picture_srgb=1 APPS="gallery compose" raw_file page:images)" \
  "$framebind_dir/benchmarks/results/android/raw/$(date +%F)-compose-page-images-picture_srgb-1.tsv"
check arm-fits "$(GALLERY_STAGE=picture_atlas=1 status check_stage_fits "page:images page:list") $(GALLERY_STAGE="a_$(printf 'b%.0s' $(seq 1 80))=1" status check_stage_fits page:images 2>"$work/refused") $(grep -c 'longer than 91 bytes' "$work/refused")" "yes no 1"
RAW="$work/images-arm.tsv"
: >"$RAW"
reset_fake
setn clock4 8000
: >"$work/renderer"
FAKE_WINDOW="$wg"
CLOCK_OFFSET=289983602
use_app gallery
GALLERY_STAGE=picture_atlas=1
run_scenario page:images gallery 1
GALLERY_STAGE=""
check arm-gallery-run "$(grep -c '^shell setprop debug.framebind.renderer report=0,open=images,picture_atlas=1$' "$work/log") $(awk -F '\t' '$6 == "renderer_stage" { print $2, $7 }' "$RAW")" "1 gallery picture_atlas=1"
# A switch the gallery ignored (it logs warning=RendererProp after its start): the arm stops
# before any input or row, with the property cleared.
: >"$RAW"
reset_fake
setn clock4 8000
: >"$work/renderer"
saved_logcat="$FAKE_LOGCAT"
FAKE_LOGCAT="$fx/handmade-host-log-ignored-gallery.txt"
GALLERY_STAGE=picture_atlas=1
check arm-ignored-stops "$(status run_scenario page:images gallery 1 2>"$work/refused") $(grep -c 'the gallery ignored its renderer switch picture_atlas=1' "$work/refused") $(grep -c 'input swipe' "$work/log" || true) $(wc -l <"$RAW" | tr -d ' ')|$(command cat "$work/renderer")" "no 1 0 0|"
# The same log with no switch: nothing is read at the start, and the run goes on.
GALLERY_STAGE=""
check arm-plain-not-checked "$(status check_stage_applied "11-16 02:11:34.000")" yes
FAKE_LOGCAT="$saved_logcat"

# page:sheets and page:transition (2026-11-30): the other two heavy screens. The gallery opens on
# them through the lab keys open=s3 and open=s7, the twins through `--es open sheets|transition`,
# each twin launch right after `am force-stop` (the extra is read once, at activity start).
# Sheets: "Done" must be on the screen; the dialog's "Close" is found in a second dump taken after
# the tap that opens it (the dialog is another window); the window is ten cycles of Done, 2 s,
# Close, 2 s. Transition: "Card 1" and an "Open" must show; a dry cycle (Open, Back) before the
# window checks that Back returns to the feed; the window is ten cycles of the first "Open", 2 s,
# Back, 2 s, and a dump after it checks the feed shows (no uiautomator runs inside the window).
tap_log() { grep -oE 'input (tap [0-9]+ [0-9]+|keyevent KEYCODE_BACK)' "$work/log" | tr '\n' ','; }
dumps_before_window() { awk '/timestats -clear/ { n = d } /uiautomator dump/ { d++ } END { print n + 0 }' "$work/log"; }
d_sheet="$fx/handmade-ui-dump-sheets-gallery.xml"
d_dialog="$fx/handmade-ui-dump-dialog-gallery.xml"
d_trans="$fx/handmade-ui-dump-transition-gallery.xml"
d_text="$fx/handmade-ui-dump-text-page-gallery.xml"
sheets_taps=""
trans_taps=""
for _ in $(seq 1 11); do
  sheets_taps="${sheets_taps}input tap 634 1972,input tap 1040 1572,"
  trans_taps="${trans_taps}input tap 1040 490,input keyevent KEYCODE_BACK,"
done
gallery_heavy() { # <scenario> <dump sequence>: a gallery run on the recorded List window's clock
  : >"$RAW"
  reset_fake
  setn clock4 8000
  : >"$work/renderer"
  FAKE_WINDOW="$wg"
  CLOCK_OFFSET=289983602
  FAKE_DUMP_SEQ="$2"
  use_app gallery
  run_scenario "$1" gallery 1
}
gallery_prop_order() { # <value>
  awk -v v="$1" '$0 == "shell setprop debug.framebind.renderer " v { printf "set " } /^shell am start -W/ { printf "start " } /^shell setprop debug.framebind.renderer .{2}$/ { printf "clear " }' "$work/log"
}
gallery_heavy page:sheets "$d_sheet $d_sheet $d_dialog"
check sheets-gallery-launch "$(gallery_prop_order report=0,open=s3)" "set start clear "
check sheets-gallery-taps "$(tap_log)" "$sheets_taps"
check sheets-gallery-dumps "$(grep -c '^shell uiautomator dump' "$work/log") $(dumps_before_window)" "3 3"
check sheets-gallery-rows "$(awk -F '\t' '$5 != "page:sheets"' "$RAW" | wc -l | tr -d ' ') $(grep -c 'w2_' "$RAW" || true) $(awk -F '\t' '$6 == "frames"' "$RAW" | wc -l | tr -d ' ')" "0 0 1"
check sheets-gallery-focus "$(unchecked_inputs)" 0
# Done missing: stop before any input; the property is cleared.
: >"$RAW"
reset_fake
FAKE_DUMP_SEQ=""
FAKE_DUMP="$fx/ui-dump-home-gallery.xml"
check sheets-not-shown "$(status run_scenario page:sheets gallery 1 2>"$work/refused") $(grep -c "the sheets page is not shown (no 'Done' in the UI dump)" "$work/refused") $(inputs_sent)|$(command cat "$work/renderer")" "no 1 0|"
# No Close in the dialog's dump: stop after the Done tap, before the window.
gallery_heavy page:sheets "$d_sheet $d_sheet $d_sheet" 2>"$work/refused" || true
check sheets-no-close "$(grep -c "the dialog's Close button was not found" "$work/refused") $(inputs_sent) $(grep -c 'timestats -clear' "$work/log" || true)|$(command cat "$work/renderer")" "1 1 0|"
gallery_heavy page:sheets-island "$d_sheet $d_sheet $d_dialog"
check sheets-island-gallery-launch "$(gallery_prop_order report=0,open=s9)" "set start clear "
check sheets-island-gallery-taps "$(tap_log)" "$sheets_taps"
check sheets-island-gallery-dumps "$(grep -c '^shell uiautomator dump' "$work/log") $(dumps_before_window)" "3 3"
check sheets-island-gallery-rows "$(awk -F '\t' '$5 != "page:sheets-island"' "$RAW" | wc -l | tr -d ' ') $(awk -F '\t' '$6 == "frames"' "$RAW" | wc -l | tr -d ' ')" "0 1"
check sheets-island-gallery-focus "$(unchecked_inputs)" 0
# Done missing: stop before any input. No Close in the dry cycle's dump: stop before the window.
: >"$RAW"
reset_fake
FAKE_DUMP_SEQ=""
FAKE_DUMP="$fx/ui-dump-home-gallery.xml"
check sheets-island-not-shown "$(status run_scenario page:sheets-island gallery 1 2>"$work/refused") $(grep -c "the island sheets page is not shown (no 'Done' in the UI dump)" "$work/refused") $(inputs_sent)|$(command cat "$work/renderer")" "no 1 0|"
gallery_heavy page:sheets-island "$d_sheet $d_sheet $d_sheet" 2>"$work/refused" || true
check sheets-island-no-close "$(grep -c "the dialog's Close button was not found" "$work/refused") $(inputs_sent) $(grep -c 'timestats -clear' "$work/log" || true)|$(command cat "$work/renderer")" "1 1 0|"
gallery_heavy page:transition "$d_trans $d_trans $d_trans $d_trans"
check transition-gallery-launch "$(gallery_prop_order report=0,open=s7)" "set start clear "
check transition-gallery-taps "$(tap_log)" "$trans_taps"
check transition-gallery-dumps "$(grep -c '^shell uiautomator dump' "$work/log") $(dumps_before_window)" "4 3"
check transition-gallery-rows "$(awk -F '\t' '$5 != "page:transition"' "$RAW" | wc -l | tr -d ' ') $(awk -F '\t' '$6 == "frames"' "$RAW" | wc -l | tr -d ' ')" "0 1"
# The window's frames and the summary line sit beside the raw file (the recorded List window has
# ten bursts, so five of them are labelled push and five pop).
trans_frames="${RAW%.tsv}-frames-gallery-run1.tsv"
check transition-frames-file "$(head -n 1 "$trans_frames" | tr '\t' ' ') $(awk -F '\t' 'NR > 1 && $3 == 1 { n[$2]++ } END { print n["push"], n["pop"] }' "$trans_frames") $(awk -F '\t' 'NR > 1' "$trans_frames" | wc -l | tr -d ' ')" \
  "burst phase frame present_ns interval_ns period_ns long slow_start 5 5 2023"
check transition-summary-line "$(sed 's/ push_first.*//' "${RAW%.tsv}-bursts.txt")|$(grep -c 'pop_long_intervals=' "${RAW%.tsv}-bursts.txt")" "gallery run 1 push_bursts=5|1"
rm -f "$trans_frames" "${RAW%.tsv}-bursts.txt"
# Two invocations that share a raw file keep their own frames and summary lines.
INVOCATION="20261208T100000-gallery:aaaaaaaaaaaa"
gallery_heavy page:transition "$d_trans $d_trans $d_trans $d_trans"
INVOCATION="20261208T110000-gallery:aaaaaaaaaaaa"
gallery_heavy page:transition "$d_trans $d_trans $d_trans $d_trans"
check transition-two-invocations "$(find "$(dirname "$RAW")" -name "$(basename "${RAW%.tsv}")-frames-*-gallery-run1.tsv" | sort | sed "s|.*-frames-||" | tr '\n' ' ')|$(sed 's/ push_bursts.*//' "${RAW%.tsv}-bursts.txt" | tr '\n' ',')" \
  "20261208T100000-gallery-run1.tsv 20261208T110000-gallery-run1.tsv |gallery run 1 invocation=20261208T100000,gallery run 1 invocation=20261208T110000,"
rm -f "${RAW%.tsv}"-frames-*-gallery-run1.tsv "${RAW%.tsv}-bursts.txt"
INVOCATION=""
# Back leaves the feed (the dry cycle's dump shows another page): stop before the window.
gallery_heavy page:transition "$d_trans $d_trans $d_text" 2>"$work/refused" || true
check transition-back-fails "$(grep -c 'the feed is not shown' "$work/refused") $(tap_log) $(grep -c 'timestats -clear' "$work/log" || true)|$(command cat "$work/renderer")" "1 input tap 1040 490,input keyevent KEYCODE_BACK, 0|"
# The last Back left the feed (the dump after the window): an error and no rows.
gallery_heavy page:transition "$d_trans $d_trans $d_trans $d_text" 2>"$work/refused" || true
check transition-final-back-fails "$(grep -c 'the feed is not shown' "$work/refused") $(wc -l <"$RAW" | tr -d ' ')|$(command cat "$work/renderer")" "1 0|"
# The run records no rows, so it keeps no frames file or summary line either.
check transition-final-back-no-files "$(find "$(dirname "$RAW")" \( -name "$(basename "${RAW%.tsv}")-frames-*" -o -name "$(basename "${RAW%.tsv}")-bursts.txt" \) | wc -l | tr -d ' ')" 0
# The twins: the extra after a force-stop, no property.
FAKE_WINDOW="$wt"
CLOCK_OFFSET="$(parse_clock_offset < <(section clock-before "$wt"))"
for t in compose flutter; do
  for p in sheets sheets-island transition; do
    # The Flutter twin has no island dialog page (check_third_app refuses it).
    if [ "$p" = sheets-island ] && [ "$t" = flutter ]; then continue; fi
    : >"$RAW"
    reset_fake
    setn clock4 8000
    if [ "$p" != transition ]; then FAKE_DUMP_SEQ="$d_sheet $d_sheet $d_dialog"; else FAKE_DUMP_SEQ="$d_trans $d_trans $d_trans $d_trans"; fi
    use_app "$t"
    run_scenario "page:$p" "$t" 1
    check "$p-$t-launch" "$(grep -c "^shell am start -W -n $(app_pkg "$t")/.MainActivity --es open $p\$" "$work/log")" 1
    check "$p-$t-force-stop-first" "$(awk -v f="shell am force-stop $(app_pkg "$t")" '/^shell am start -W/ { print (prev == f) ? "yes" : "no" } { prev = $0 }' "$work/log")" yes
    check "$p-$t-no-property" "$(grep -c 'setprop\|getprop debug.framebind' "$work/log" || true)" 0
    check "$p-$t-rows" "$(awk -F '\t' '$5 != "page:'"$p"'" || $2 != "'"$t"'"' "$RAW" | wc -l | tr -d ' ')" 0
  done
done
FAKE_DUMP_SEQ=""
LAYER_OVERRIDE_COMPOSE=""
LAYER_OVERRIDE_FLUTTER=""
FAKE_WINDOW=""
use_app gallery
RAW="$gpu_saved_raw"

# page:https (2026-12-12): the HTTPS plugin against the Compose twin's direct call. Both apps
# show the same run line; the gallery puts a text's words in its content description, Compose in
# its text.
d_https="$fx/handmade-ui-dump-https-gallery.xml"
d_https_done="$fx/handmade-ui-dump-https-done-gallery.xml"
d_https_twin="$fx/handmade-ui-dump-https-twin.xml"
d_https_failed="$fx/handmade-ui-dump-https-failed-twin.xml"
check https-line-gallery "$(parse_https_line 1mib <"$d_https_done")" \
  "https size=1mib requests=10 body_bytes=1048576 median_us=41000 min_us=38000 max_us=95000"
check https-line-gallery-large "$(parse_https_line 32mib <"$d_https_done")" \
  "https size=32mib requests=10 body_bytes=33554432 median_us=812000 min_us=790000 max_us=1100000"
check https-line-twin "$(parse_https_line 1mib <"$d_https_twin")" \
  "https size=1mib requests=10 body_bytes=1048576 median_us=40000 min_us=37000 max_us=90000"
check https-line-running "$(parse_https_line 32mib <"$d_https_twin")" "https size=32mib running"
check https-line-not-a-prefix "$(parse_https_line 1mi <"$d_https_done")|$(parse_https_line 32mib <"$fx/handmade-ui-dump-gallery.xml")" "|"
check https-line-final "$(status https_line_final 'https size=32mib running') $(status https_line_final 'https size=1mib not run') $(status https_line_final "$(parse_https_line 1mib <"$d_https_done")") $(status https_line_final 'https size=1mib failed=tls')" "no no yes yes"
check https-report-value "$(gallery_report_value page:https) $(page_lab_key https)" "report=0,open=https https"
check https-scenario "$(scenario_list page:https) $(scenario_list all | grep -c 'https' || true) $(default_runs page:https)" "page:https 0 10"
check https-apps "$(APPS="gallery twin" status check_heavy_page_apps page:https 2>"$work/refused") $(grep -c 'platform-views twin has no HTTPS page' "$work/refused") $(APPS="gallery compose" status check_heavy_page_apps page:https) $(APPS="gallery compose" status check_third_app page:https) $(APPS="gallery flutter" status check_third_app page:https 2>"$work/refused") $(grep -c 'Flutter twin has no HTTPS page' "$work/refused")" "no 1 yes yes no 1"
check https-judged "$(awk "$RULES_AWK"' BEGIN { print info("https_1mib_median_us"), info("https_1mib_pss_peak_kb"), info("https_32mib_min_us"), info("https_32mib_requests"), info("https_1mib_body_bytes") }') $(floor_for https_1mib_pss_peak_kb)" "0 0 1 1 1 1024"
# A gallery run: the lab start, both buttons tapped, the rows of each size and the settled memory.
# A finished run line wraps onto more lines and pushes the next button down (the gallery on the
# phone, 2026-12-12: 70 px to 210 px), as the done dump does, so each tap reads its button from a
# dump taken just before it.
: >"$RAW"
reset_fake
: >"$work/renderer"
FAKE_DUMP_SEQ="$d_https $d_https $d_https_done"
use_app gallery
SLEEP_LOG="$work/log"
check https-gallery-run "$(status run_scenario page:https gallery 1)" yes
SLEEP_LOG=""
check https-gallery-launch "$(gallery_prop_order report=0,open=https)" "set start clear "
check https-gallery-taps "$(tap_log)" "input tap 204 772,input tap 214 1212,"
check https-gallery-rows "$(awk -F '\t' '$5 == "page:https" && $6 ~ /^https_/ { printf "%s=%s %s,", $6, $7, $8 }' "$RAW")" \
  "https_1mib_median_us=41000 us,https_1mib_min_us=38000 us,https_1mib_max_us=95000 us,https_1mib_requests=10 count,https_1mib_body_bytes=1048576 bytes,https_1mib_pss_peak_kb=$(parse_pss <"$fx/meminfo-gallery.txt") kb,https_32mib_median_us=812000 us,https_32mib_min_us=790000 us,https_32mib_max_us=1100000 us,https_32mib_requests=10 count,https_32mib_body_bytes=33554432 bytes,https_32mib_pss_peak_kb=$(parse_pss <"$fx/meminfo-gallery.txt") kb,"
check https-gallery-settled "$(awk -F '\t' '$5 == "page:https" && $6 == "pss_kb"' "$RAW" | wc -l | tr -d ' ')" 1
check https-gallery-focus "$(unchecked_inputs)" 0
# PSS is sampled from right after the apps' own wait: after each tap the script waits that long,
# and its next phone call is a meminfo read.
check https-gallery-sample-after-wait "$(awk '/input tap / { t = 2; next } t { sub(/^shell dumpsys meminfo dev.framebind.gallery$/, "meminfo"); print; t-- }' "$work/log" | tr '\n' ',')" "sleep 1.5,meminfo,sleep 1.5,meminfo,"
# The wait is the one both apps make between a tap and the first timed request.
check https-start-wait "$(awk -v s="$HTTPS_START_WAIT_S" 'BEGIN { print s * 1000 }') $(sed -n 's/_//g; s/^pub(crate) const STARTWAITMS: u32 = \([0-9]*\);$/\1/p' "$here/../crates/framebind-gallery/src/plugins/https/lab.rs") $(sed -n 's/_//g; s/^ *const val STARTWAITMS = \([0-9]*\)L$/\1/p' "$here/../benchmarks/android-compose/app/src/main/java/dev/framebind/composetwin/HttpsModel.kt")" "1500 1500 1500"
# A dump only after every third read: one result per size, so three reads each; the dumps are the
# check of both labels before the first run, one before each tap and one result per size.
check https-gallery-samples "$(grep -c '^shell dumpsys meminfo dev.framebind.gallery$' "$work/log") $(grep -c '^shell uiautomator dump' "$work/log")" "7 5"
# The twin: the extra after a force-stop, no property; a failed run stops with its line and no rows.
: >"$RAW"
reset_fake
LAYER_OVERRIDE_COMPOSE="compose layer#1"
FAKE_DUMP_SEQ="$d_https_failed"
use_app compose
check https-twin-failed "$(status run_scenario page:https compose 1 2>"$work/refused") $(grep -c 'error: the 1mib run failed (https size=1mib failed=tls)' "$work/refused") $(wc -l <"$RAW" | tr -d ' ')" "no 1 0"
check https-twin-launch "$(grep -c '^shell am start -W -n dev.framebind.composetwin/.MainActivity --es open https$' "$work/log") $(grep -c 'setprop' "$work/log" || true)" "1 0"
# No result within the bound: the run stops.
: >"$RAW"
reset_fake
FAKE_DUMP_SEQ="$d_https_twin"
HTTPS_MAX_SAMPLES=6
check https-twin-no-result "$(status run_scenario page:https compose 1 2>"$work/refused") $(grep -c 'error: no result for the 32mib run after 6 samples' "$work/refused") $(grep -c '^shell dumpsys meminfo dev.framebind.composetwin$' "$work/log")" "no 1 9"
HTTPS_MAX_SAMPLES=540
FAKE_DUMP_SEQ=""
LAYER_OVERRIDE_COMPOSE=""
use_app gallery

# The renderer property starts empty (the script refuses to start otherwise) and is restored on
# every exit: a run cut off between the set and the clear is cleared by the exit clean-up.
check uses-renderer-prop "$(APPS="gallery twin" status uses_renderer_prop page:list-gpu) $(APPS="gallery twin" status uses_renderer_prop page:list) $(APPS="gallery twin" status uses_renderer_prop "$(scenario_list all)") $(APPS="twin" status uses_renderer_prop page:list-gpu) $(APPS="gallery twin" status uses_renderer_prop size)" "yes yes yes no no"
printf 'coordinates=1\n' >"$work/renderer"
reset_fake
check renderer-prop-refused "$(status check_renderer_prop_free 2>"$work/refused") $(grep -c 'debug.framebind.renderer holds a value' "$work/refused") $(grep -c 'setprop' "$work/log" || true)" "no 1 0"
check renderer-prop-kept "$(command cat "$work/renderer")" "coordinates=1"
: >"$work/renderer"
check renderer-prop-empty-ok "$(status check_renderer_prop_free)" yes
# The same refusal inside `run`, before anything on the phone is changed (fake APK files, so the
# run gets as far as the device checks).
fake_fb="$work/fb"
mkdir -p "$fake_fb/android/gallery/build/outputs/apk/release" "$fake_fb/benchmarks/android-views/app/build/outputs/apk/release"
: >"$fake_fb/android/gallery/build/outputs/apk/release/gallery-release.apk"
: >"$fake_fb/benchmarks/android-views/app/build/outputs/apk/release/app-release.apk"
printf 'coordinates=1\n' >"$work/renderer"
reset_fake
real_framebind_dir="$framebind_dir"
framebind_dir="$fake_fb"
refused_status=0
(cmd_run page:list-gpu --variant release) >/dev/null 2>"$work/refused" || refused_status=$?
framebind_dir="$real_framebind_dir"
check run-refuses-dirty-renderer "$refused_status $(grep -c 'debug.framebind.renderer holds a value' "$work/refused") $(grep -c 'setprop\|install\|force-stop' "$work/log" || true)" "1 1 0"
# The same for any other scenario of a run that includes the gallery (it sets report=0 in all).
reset_fake
framebind_dir="$fake_fb"
refused_status=0
(cmd_run launch --variant release) >/dev/null 2>"$work/refused" || refused_status=$?
framebind_dir="$real_framebind_dir"
check run-refuses-dirty-renderer-launch "$refused_status $(grep -c 'debug.framebind.renderer holds a value' "$work/refused") $(grep -c 'setprop\|install\|force-stop' "$work/log" || true)" "1 1 0"
# page:feed with the platform-views twin (no feed page): refused before the device is touched.
reset_fake
framebind_dir="$fake_fb"
refused_status=0
(cmd_run page:feed --variant release) >/dev/null 2>"$work/refused" || refused_status=$?
framebind_dir="$real_framebind_dir"
check run-refuses-feed-views-twin "$refused_status $(grep -c 'platform-views twin has no feed' "$work/refused") $(wc -l <"$work/log" | tr -d ' ')" "2 1 0"
: >"$work/renderer"
set_renderer_report report=0
check gpu-prop-set "$RENDERER_PROP_SET $(command cat "$work/renderer")" "1 report=0"
reset_fake
RUN_STARTED=1
TIMESTATS_ON=0
BATTERY_UNPLUGGED=0
cleanup 2>"$work/restored"
check gpu-cleanup-log "$(tr '\n' '|' <"$work/log")" \
  "shell rm -f $UI_DUMP_PATH|shell setprop debug.framebind.renderer ''|shell getprop debug.framebind.renderer|shell am force-stop dev.framebind.gallery|shell am force-stop dev.framebind.nativetwin|"
check gpu-cleanup-restored "$RENDERER_PROP_SET|$(command cat "$work/renderer")" "0|"
check gpu-cleanup-says "$(grep -c 'renderer property cleared' "$work/restored")" 1
# A property that will not clear is reported, with the command that clears it by hand.
RENDERER_PROP_SET=1
RUN_STARTED=1
check gpu-cleanup-stuck "$( (adb() { if [ "$*" = "shell getprop debug.framebind.renderer" ]; then echo report=1; fi; }; cleanup 2>&1 >/dev/null) | grep -c "renderer property NOT cleared.*setprop debug.framebind.renderer ''")" 1
RENDERER_PROP_SET=0
RUN_STARTED=0
: >"$work/renderer"

# The frame_stats property (debug.framebind.frame_stats): `run` sets it to 1 so a release build
# logs its frames= lines, records the value it found first, and restores that value on every
# exit, an empty one included (`setprop NAME ''`; a bare "" passes no value at all).
frame_stats_phone() { command cat "$work/frame_stats" 2>/dev/null | tr -d '\n'; }
: >"$work/frame_stats"
reset_fake
enable_frame_stats
check frame-stats-set "$FRAME_STATS_SET|$(frame_stats_phone)|$(grep -c '^shell setprop debug.framebind.frame_stats 1$' "$work/log")" "1|1|1"
check frame-stats-read-before-set "$(awk '/frame_stats/ { printf "%s ", ($0 ~ /^shell getprop/) ? "get" : "set" }' "$work/log")" "get set "
restore_frame_stats
check frame-stats-restored-empty "$FRAME_STATS_SET|$(frame_stats_phone)|$(grep -c "^shell setprop debug.framebind.frame_stats ''$" "$work/log")" "0||1"
printf '0\n' >"$work/frame_stats"
reset_fake
enable_frame_stats
restore_frame_stats
check frame-stats-restored-zero "$FRAME_STATS_SET|$(frame_stats_phone)|$(grep -c '^shell setprop debug.framebind.frame_stats 0$' "$work/log")" "0|0|1"
# A value the phone refuses to take back is reported, with the command that sets it by hand.
: >"$work/frame_stats"
reset_fake
enable_frame_stats
check frame-stats-stuck "$( (adb() { if [ "$*" = "shell getprop debug.framebind.frame_stats" ]; then echo 1; fi; }; restore_frame_stats 2>&1 >/dev/null) | grep -c 'still holds a value')" 1
FRAME_STATS_SET=0
# The exit clean-up restores it, and its "restored:" line names it.
: >"$work/frame_stats"
reset_fake
RUN_STARTED=1
TIMESTATS_ON=0
BATTERY_UNPLUGGED=0
enable_frame_stats
cleanup 2>"$work/restored"
check frame-stats-cleanup "$FRAME_STATS_SET|$(frame_stats_phone)|$(grep -c 'restored:.*frame_stats property restored' "$work/restored")" "0||1"
check frame-stats-cleanup-before-stop "$(awk '/^shell setprop debug.framebind.frame_stats .{2}$/ { printf "restore " } /force-stop/ { printf "stop " }' "$work/log")" "restore stop stop "
# A run that is not holding the property leaves it alone.
printf '1\n' >"$work/frame_stats"
reset_fake
RUN_STARTED=1
cleanup 2>/dev/null
check frame-stats-cleanup-untouched "$(frame_stats_phone)|$(grep -c 'frame_stats' "$work/log" || true)" "1|0"
# A property that does not come back is reported with the command that sets it by hand, typed on
# the host: an empty value goes inside the remote command (`adb shell "setprop NAME ''"`), since
# `adb shell setprop NAME ''` sends no value.
stuck_cleanup() { # <value found first> -> the "restored:" line of a clean-up the phone refuses
  FRAME_STATS_SET=1
  FRAME_STATS_BEFORE="$1"
  RUN_STARTED=1
  ( adb() { if [ "$*" = "shell getprop debug.framebind.frame_stats" ]; then echo 9; fi; }; { cleanup >/dev/null; } 2>&1 )
  FRAME_STATS_SET=0
  FRAME_STATS_BEFORE=""
}
check frame-stats-stuck-empty-command "$(stuck_cleanup "" | grep -c 'frame_stats property NOT restored (it was '"''"'; run: adb shell "setprop debug.framebind.frame_stats '"''"'")')" 1
check frame-stats-stuck-value-command "$(stuck_cleanup 0 | grep -c 'frame_stats property NOT restored (it was '"'0'"'; run: adb shell setprop debug.framebind.frame_stats 0)')" 1
RENDERER_PROP_SET=1
RUN_STARTED=1
renderer_stuck="$( (adb() { if [ "$*" = "shell getprop debug.framebind.renderer" ]; then echo report=1; fi; }; { cleanup >/dev/null; } 2>&1) )"
two_quotes="''"
check renderer-stuck-command "$(grep -cF -- "run: adb shell \"setprop debug.framebind.renderer $two_quotes\")" <<<"$renderer_stuck")" 1
RENDERER_PROP_SET=0
RUN_STARTED=0
printf 'coordinates=1\n' >"$work/renderer"
check renderer-refusal-command "$(check_renderer_prop_free 2>&1 | grep -c 'clear it first (adb shell "setprop debug.framebind.renderer '"''"'")')" 1
: >"$work/renderer"
# A run cut off after it set the property (here: in wait_cool, by exit) gives back what it found,
# whatever the phone held before: nothing, or a value of the operator's.
cut_run() { # <value the phone holds before>
  if [ -z "$1" ]; then : >"$work/frame_stats"; else printf '%s\n' "$1" >"$work/frame_stats"; fi
  : >"$work/renderer"
  reset_fake
  framebind_dir="$fake_fb"
  (APPS="gallery twin"; wait_cool() { exit 1; }; cmd_run launch --variant release --runs 1) >/dev/null 2>"$work/restored" || true
  framebind_dir="$real_framebind_dir"
}
cut_run ""
check frame-stats-cut-run-empty "$(frame_stats_phone)|$(grep -c '^shell setprop debug.framebind.frame_stats 1$' "$work/log")|$(grep -c 'restored:.*frame_stats property restored' "$work/restored")" "|1|1"
cut_run 0
check frame-stats-cut-run-zero "$(frame_stats_phone)|$(grep -c '^shell setprop debug.framebind.frame_stats 1$' "$work/log")|$(grep -c 'restored:.*frame_stats property restored' "$work/restored")" "0|1|1"
rm -rf "$fake_fb/benchmarks/results"
: >"$work/frame_stats"
: >"$work/renderer"
RUN_STARTED=0

# The conditions of every run (spec 6.6) and the refusals (ruling 7).
read_conditions
check conditions-fields "$(awk -F '\t' '{ print NF + 1 }' <<<"$COND")" "$(awk -F '\t' '{ print NF }' <<<"$COND_HEADER")"
check blank-cond-fields "$(awk -F '\t' '{ print NF + 1 }' <<<"$BLANK_COND")" "$(awk -F '\t' '{ print NF }' <<<"$COND_HEADER")"
check conditions-values "$(cut -f1,5,6,7,9,10 <<<"$COND" | tr '\t' '|')" \
  "Phone|run-from-apk|0|level=77 powered=usb|1.0|size=1268x2756 density=520 default=yes"
check conditions-ok "$(status check_conditions 2>/dev/null)" yes
# The OS build (ro.build.fingerprint) is recorded with every row (grapheneos-research C15).
check conditions-os-build "$(awk -F '\t' '{ print $NF }' <<<"$COND")" "$FAKE_FINGERPRINT"
# Font scale and display size never refuse a run (the test phone runs at 0.9); they are recorded.
FAKE_FONT="0.9"
FAKE_WM_SIZE=$'Physical size: 1268x2756\r\nOverride size: 1080x2348\r'
check font-display-recorded "$(status check_conditions 2>/dev/null)" yes
read_conditions
check conditions-recorded "$(cut -f9,10 <<<"$COND" | tr '\t' '|')" "0.9|size=1080x2348 density=520 default=no"
FAKE_FONT="1.0"
FAKE_WM_SIZE=$'Physical size: 1268x2756\r'
FAKE_BATTERY="$work/battery-low.txt"
sed 's/level: 77/level: 20/' "$fx/battery.txt" >"$FAKE_BATTERY"
check battery-refused "$(status check_conditions 2>/dev/null)" no
sed 's/level: 77/level: 21/' "$fx/battery.txt" >"$FAKE_BATTERY"
check battery-21-accepted "$(status check_conditions 2>/dev/null)" yes
FAKE_BATTERY="$fx/battery.txt"
FAKE_LOW_POWER=1
check battery-saver-refused "$(status check_conditions 2>/dev/null)" no
FAKE_LOW_POWER=null
check battery-saver-unreadable-refused "$(status check_conditions 2>/dev/null)" no
FAKE_LOW_POWER=0

# Thermal: status 0 starts at once; an unreadable status stops at once.
reset_fake
check cool "$(status wait_cool)" yes
FAKE_THERMAL=/dev/null
reset_fake
check thermal-unreadable "$(status wait_cool 2>/dev/null)" no
check thermal-unreadable-once "$(grep -c thermalservice "$work/log")" 1
FAKE_THERMAL="$fx/thermalservice.txt"

# Battery: never a batterystats reset; after minus before (2026-11-21).
check battery-diff "$(battery_mah_diff "1.29 0.79" "3.29 3.29")" "2 2.5"
check battery-diff-no-before "$(battery_mah_diff "" "3.29 3.29")" "3.29 3.29"
check battery-diff-cpu-na-before "$(battery_mah_diff "1 NA" "3 1")" "2 1"
check battery-diff-cpu-na-after "$(battery_mah_diff "1 0.5" "3 NA")" "2 NA"
check battery-diff-negative "$(status battery_mah_diff "3.29 3.29" "1.29 1.29" 2>/dev/null)" no
check battery-diff-negative-says "$(battery_mah_diff "3.29 3.29" "1.29 1.29" 2>&1 | grep -c 'reset in between')" 1
check battery-diff-no-after "$(status battery_mah_diff "1 1" "" 2>/dev/null)" no
check battery-flag-refused "$( (cmd_run battery --reset-battery-stats) 2>&1 | grep -c 'unknown option --reset-battery-stats')" 1
battery_run() {
  : >"$RAW"
  reset_fake
  setn clock4 8000
  FAKE_DUMP="$work/dump-home-list.xml"
  scenario_battery gallery 1
}
saved_raw="$RAW"
RAW="$work/battery.tsv"
FAKE_STATS_BEFORE="$work/stats-before.txt"
sed 's/u0a539: 3.29/u0a539: 1.29/; s/cpu=3.29 /cpu=0.79 /' "$fx/batterystats-gallery.txt" >"$FAKE_STATS_BEFORE"
use_app gallery
command cat "$fx/ui-dump-home-gallery.xml" "$fx/ui-dump-list-gallery.xml" >"$work/dump-home-list.xml"
battery_run
check battery-no-reset "$(grep -c 'batterystats --reset' "$work/log" || true)" 0
check battery-rows "$(cut -f5,6,7 "$RAW" | tr '\t\n' ' ,')" "battery battery_mah 2,battery battery_cpu_mah 2.5,"
check battery-order "$(grep -n 'battery unplug\|batterystats --charged\|am start\|battery reset' "$work/log" | cut -d: -f2 | awk '{ print $3 }' | tr '\n' ' ')" "battery batterystats start batterystats battery "
check battery-plugged-back "$BATTERY_UNPLUGGED" 0
check battery-no-powerstats "$(grep -c 'IPowerStats' "$work/log" || true) $(find "$work" -name '*powerstats*' | wc -l | tr -d ' ')" "0 0"
# A phone with power sensors: both dumps saved raw beside the raw file, no row from them.
FAKE_SERVICES=$'activity\r\n  android.hardware.power.stats.IPowerStats/default'
raw_out="$work/r-battery.tsv"
battery_run
check battery-powerstats-files "$(command cat "$work/r-battery-powerstats-gallery-run1-before.txt" "$work/r-battery-powerstats-gallery-run1-after.txt" | tr '\n' '|')" "powerstats reading 1|powerstats reading 2|"
check battery-powerstats-no-row "$(wc -l <"$RAW" | tr -d ' ')" 2
unset raw_out
FAKE_SERVICES="activity"
# The statistics reset in between (a full charge): an error and no row.
FAKE_STATS_AFTER="$FAKE_STATS_BEFORE"
FAKE_STATS_BEFORE="$fx/batterystats-gallery.txt"
# In the main shell: the fake clock moves only for now_s called at subshell depth 1 or less.
fell=yes
battery_run 2>"$work/fell.err" || fell=no
check battery-fell-refused "$fell $(wc -l <"$RAW" | tr -d ' ') $(grep -c 'reset in between' "$work/fell.err")" "no 0 1"
FAKE_STATS_BEFORE="$fx/batterystats-gallery.txt"
FAKE_STATS_AFTER="$fx/batterystats-gallery.txt"
RAW="$saved_raw"
BATTERY_UNPLUGGED=0

# Order alternates: A B, then B A.
APPS="gallery twin"
check order-odd "$(run_order 1)" "gallery twin"
check order-even "$(run_order 2)" "twin gallery"

# Clean-up on exit: what it restored, once; timestats left alone when it held data before.
reset_fake
RUN_STARTED=1
TIMESTATS_ON=1
TIMESTATS_WAS_OFF=1
BATTERY_UNPLUGGED=1
cleanup 2>"$work/restored"
restored="$(command cat "$work/restored")"
check cleanup-log "$(tr '\n' '|' <"$work/log")" \
  "shell rm -f $UI_DUMP_PATH|shell dumpsys SurfaceFlinger --timestats -disable|shell dumpsys battery reset|shell am force-stop dev.framebind.gallery|shell am force-stop dev.framebind.nativetwin|"
check cleanup-says "$(grep -c 'restored' <<<"$restored")" 1
reset_fake
cleanup 2>/dev/null
check cleanup-once "$(wc -l <"$work/log" | tr -d ' ')" 0
reset_fake
RUN_STARTED=1
TIMESTATS_ON=1
TIMESTATS_WAS_OFF=0
BATTERY_UNPLUGGED=0
cleanup 2>/dev/null
check cleanup-timestats-kept "$(grep -c 'timestats' "$work/log" || true)" 0
check timestats-was-off "$(timestats_off <<<'') $(timestats_off <<<'statsStart = 0') $(timestats_off <"$fx/timestats.txt")" "1 1 0"
TIMESTATS_ON=0
RUN_STARTED=0

# --- Fix round 2 -----------------------------------------------------------------------------
# K1: the input clock may be off by tens of ms. Each recorded window, with every input placed
# 40 ms earlier or later, keeps its rest gaps, no stall and its input-paced count.
for w in "$wg:46" "$wt:48" "$wm:0"; do
  f="${w%:*}"
  pc="${w##*:}"
  for sh in 40 -40; do
    load_window "$f"
    A_OFFSET=$((A_OFFSET + sh))
    analyse_window
    check "clock-shift$sh-$(basename "$f" .txt)" "$(pick "$W_FRAMES" rest_gaps stalls input_paced)" "rest_gaps=9 stalls=0 input_paced=$pc"
  done
done
load_window "$wg"
analyse_window
check clock-err-recorded "$(awk -v e="$W_CLOCK_ERR" 'BEGIN { print (e >= 10 && e <= 60) ? "yes" : e }')" yes
: >"$RAW"
W_CLOCK_ERR=70
W_SUSPECT=0
emit_window gallery 1 page:list ""
check clock-uncertain "$(awk -F '\t' '$6 == "invalid" { print $7 }' "$RAW") $(awk -F '\t' '$6 == "input_clock_err_ms" { print $7 }' "$RAW")" "clock-uncertain 70"

# I-2: a late frame right after a touch during motion is a miss, a long one a stall; never a rest.
t_last=$((1000000000 + 39 * P))
burst="$(frames_at 1000000000 $P 40)"
hitch="$(printf '%s\n' "$burst"; frames_at $((t_last + 40000000)) $P 20)"
check touch-hitch "$(pick "$(present_stats "$((t_last + 1000000)):$((t_last + 1000000)):tap" <<<"$hitch")" missed rest_gaps stalls)" "missed=1 rest_gaps=0 stalls=0"
freeze="$(printf '%s\n' "$burst"; frames_at $((t_last + 300000000)) $P 20)"
check touch-freeze-tap "$(pick "$(present_stats "$((t_last + 1000000)):$((t_last + 1000000)):tap" <<<"$freeze")" stalls rest_gaps)" "stalls=1 rest_gaps=0"
check touch-freeze-fling "$(pick "$(present_stats "$((t_last + 1000000)):$((t_last + 101000000)):move" <<<"$freeze")" stalls rest_gaps)" "stalls=1 rest_gaps=0"
# A hold's release ends a rest (nothing draws while the finger stays still).
held="$(printf '%s\n' "$burst"; frames_at $((t_last + 900000000)) $P 20)"
check hold-release-rest "$(pick "$(present_stats "$((t_last + 100000000)):$((t_last + 880000000)):hold" <<<"$held")" rest_gaps stalls)" "rest_gaps=1 stalls=0"

# I-3: input paced only for two-refresh intervals inside a moving gesture's span (+/- 60 ms).
hold6="$(frames_at 1000000000 16666667 6 $P)"
check hold-paces-nothing "$(pick "$(present_stats "990000000:2000000000:hold" <<<"$hold6")" input_paced missed hold_timed)" "input_paced=0 missed=0 hold_timed=5"
three_ref="$(frames_at 1000000000 25000000 6 $P)"
check paced-two-refreshes-only "$(pick "$(present_stats "990000000:1200000000:move" <<<"$three_ref")" input_paced missed)" "input_paced=0 missed=5"
two="$(printf '1000000000 %s\n1016666667 %s\n' $P $P)"
check paced-up-tolerance "$(pick "$(present_stats "850000000:921666667:move" <<<"$two")" input_paced missed)" "input_paced=1 missed=0"
# Ruling N2: the fling's first frames are judged: two refreshes ending 120 ms after the UP is a miss.
check paced-tail-ends "$(pick "$(present_stats "850000000:896666667:move" <<<"$two")" input_paced missed)" "input_paced=0 missed=1"
check paced-start-tolerance "$(pick "$(present_stats "1080000000:1200000000:move" <<<"$two")" input_paced missed)" "input_paced=0 missed=1"

# I-5: the first burst follows the quiet wait, so a slow start there counts; a 700 ms rest does not.
first_slow="$(printf '1000000000 %s\n1016666667 %s\n' $P $P; frames_at $((1016666667 + P)) $P 20)"
check slow-first-burst "$(pick "$(present_stats "990000000:990000000:tap" <<<"$first_slow")" missed slow_at_burst_start)" "missed=1 slow_at_burst_start=1"
check slow-after-700ms "$(pick "$(present_stats "990000000:1000000000 $((1000000000 + 19 * P + 600000000)):$((1000000000 + 19 * P + 600000000))" <<<"$(slow_after 700000000)")" missed slow_at_burst_start)" \
  "missed=1 slow_at_burst_start=0"

# I-1: records carry their kind and duration; a lost DOWN comes from the UP; text spans the
# command; a key reads KeyEvents; only the first RecentQueue block; 20 ms of slack before the
# first uptime line; an unplaceable record falls back alone.
check input-down-from-up "$(parse_input_times 289983602 <<<$'### input move 300\n601615.00 1\n601615.32 1\n  RecentQueue: length=10\n    MotionEvent(action=MOVE), age=60ms\n    MotionEvent(action=UP), age=40ms\n601615.34 1\n')" \
  "311631388000000 311631688000000 move 20"
check input-text-span "$(parse_input_times 289983602 <<<$'### input text 0\n601615.00 1\n601615.80 1\n')" "311631398000000 311632198000000 text 800"
check input-key "$(parse_input_times 289983602 <<<$'### input key 0\n601615.00 1\n601615.10 1\n  RecentQueue: length=3\n    MotionEvent(action=DOWN), age=30ms\n    KeyEvent(action=DOWN), age=50ms\n    KeyEvent(action=UP), age=45ms\n601615.12 1\n')" \
  "311631458000000 311631463000000 key 20"
check input-first-block "$(parse_input_times 289983602 <<<$'### input tap 0\n601615.00 1\n601615.10 1\n  RecentQueue: length=2\n    MotionEvent(action=DOWN), age=30ms\n    MotionEvent(action=UP), age=30ms\n--\n  RecentQueue: length=2\n    MotionEvent(action=DOWN), age=10ms\n    MotionEvent(action=UP), age=10ms\n601615.12 1\n')" \
  "311631478000000 311631478000000 tap 20"
check input-slack "$(parse_input_times 289983602 <<<$'### input tap 0\n601615.00 1\n601615.10 1\n  RecentQueue: length=2\n    MotionEvent(action=DOWN), age=125ms\n    MotionEvent(action=UP), age=125ms\n601615.12 1\n')" \
  "311631383000000 311631383000000 tap 20"
check input-unplaceable "$(parse_input_times 289983602 <<<$'### input hold 1000\n601615.00 1\n601616.00 1\n  RecentQueue: length=1\n    MotionEvent(action=MOVE), age=5ms\n601616.02 1\n')" "NA hold"
check fallback-per-record "$(pick "$(present_stats "990000000:1090000000" 0 1 1 <<<"$three")" rest_gaps stalls gaps_unexplained input_clock)" \
  "rest_gaps=1 stalls=1 gaps_unexplained=1 input_clock=0"
load_window "$wg"
A_INPUTS="$(awk '/^### input/ { print "### input"; p = 1; next } /^### / { p = 0 } p' "$wg" | awk 'NR == 1 { r = 0 } /^### input/ { r++ } r == 4 && /Event\(/ { next } { print }')"
analyse_window
check window-one-unplaced "$(pick "$W_FRAMES" rest_gaps stalls input_clock frames)" "rest_gaps=9 stalls=0 input_clock=0 frames=2023"
# The window's edges: frames before the first /proc read are not counted, even with no baseline.
load_window "$wg"
A_BASE=""
analyse_window
check window-edges "$(kv frames <<<"$W_FRAMES")" 2023

# The clock offset: within 2 ms is the same clock; more, or unreadable, is an invalid run.
: >"$RAW"
check_clock gallery 1 page:list 289983602 289983604
check clock-jitter "$(wc -l <"$RAW" | tr -d ' ')" 0
check_clock gallery 2 page:list 289983602 289983605
check_clock gallery 3 page:list "" 289983602
check_clock gallery 4 page:list 289983602 ""
check clock-invalid "$(awk -F '\t' '{ printf "%s:%s ", $4, $7 }' "$RAW")" "2:clock-changed 3:clock-unreadable 4:clock-unreadable "
printf 'abc' >"$work/abc"
check sha12 "$(file_sha12 "$work/abc")" ba7816bf8f01

# M5: the phone checks the focus itself in the input command.
reset_fake
FAKE_REMOTE=lost
check remote-focus-lost "$(status do_tap 10 20 2>/dev/null)" no
check remote-focus-message "$(status do_tap 10 20 2>&1 | grep -c 'another window took the focus')" 1
# M1: a step that fails stops the scenario: no memory read on the wrong page.
FAKE_REMOTE=lost-keys
: >"$RAW"
reset_fake
FAKE_DUMP="$fx/ui-dump-home-gallery.xml"
use_app gallery
check settled-stops-on-failed-back "$(status scenario_settled gallery 1 2>/dev/null) $(wc -l <"$RAW" | tr -d ' ')" "no 0"
FAKE_REMOTE=""

# Rulings 3 to 8 in summarise.
rv() { srow "$1" "$2" | awk -F' [|] ' '{ print $8 }'; }
selfp="$(printf '%s\n' "$hdr"
  rows twin page:plugins present_avg_ms 8 8 8; rows gallery page:plugins present_avg_ms 9 9 9
  rows twin page:plugins stalls 0 0 0; rows gallery page:plugins stalls 20 20 20
  rows twin page:plugins cpu_ticks 10 10 10; rows gallery page:plugins cpu_ticks 50 50 50
  rows twin page:plugins self_paced 1 1 1; rows gallery page:plugins self_paced 1 1 1)"
s_sp="$(summarise <<<"$selfp")"
check summary-self-paced "$(rv present_avg_ms "$s_sp") $(rv stalls "$s_sp")" "design differs: self-paced content | design differs: self-paced content |"
check summary-self-paced-cpu "$(rv cpu_ticks "$s_sp")" "behind; plugin channel against direct calls |"
clk="$(printf '%s\n' "$hdr"; rows twin page:list present_avg_ms 8 8 8; rows gallery page:list present_avg_ms 9 9 9; rows twin page:list input_clock 1 1 1; rows gallery page:list input_clock 1 0 1)"
check summary-clock-differs "$(rv present_avg_ms "$(summarise <<<"$clk")")" "design differs: clock differs |"
gaps="$(printf '%s\n' "$hdr"; rows twin page:list stalls 0 0 0; rows gallery page:list stalls 2 2 2; rows twin page:list input_clock 1 1 1; rows gallery page:list input_clock 1 1 1; rows gallery page:list gaps_unexplained 0 1 0)"
check summary-gaps-unexplained "$(rv stalls "$(summarise <<<"$gaps")")" "design differs: clock differs |"
restlen="$(printf '%s\n' "$hdr"; rows twin page:motion missed_refreshes 0 0 0; rows gallery page:motion missed_refreshes 8 8 8; rows twin page:motion slow_at_burst_start 0 0 0; rows gallery page:motion slow_at_burst_start 8 8 8)"
check summary-rest-length "$(rv missed_refreshes "$(summarise <<<"$restlen")")" "design differs: rest length |"
pacing="$(printf '%s\n' "$hdr"; rows twin page:list missed_refreshes 0 0 0; rows gallery page:list missed_refreshes 3 3 3; rows twin page:list input_paced 46 46 46; rows gallery page:list input_paced 60 60 60)"
check summary-input-pacing "$(rv missed_refreshes "$(summarise <<<"$pacing")")" "design differs: input pacing |"
pacing2="$(printf '%s\n' "$hdr"; rows twin page:list missed_refreshes 0 0 0; rows gallery page:list missed_refreshes 3 3 3; rows twin page:list input_paced 46 46 46; rows gallery page:list input_paced 48 48 48)"
check summary-input-pacing-close "$(rv missed_refreshes "$(summarise <<<"$pacing2")")" "behind |"
drawn="$(printf '%s\n' "$hdr"
  rows twin page:motion frames 2000 2000 2000; rows gallery page:motion frames 2100 2100 2100
  rows twin page:motion cpu_pct 10 10 10; rows gallery page:motion cpu_pct 20 20 20
  rows twin page:motion render_hz 120 120 120; rows gallery page:motion render_hz 120 120 120)"
check summary-frames-close "$(rv cpu_pct "$(summarise <<<"$drawn")")" "behind |"
drawn2="$(printf '%s\n' "$hdr"
  rows twin page:motion frames 2000 2000 2000; rows gallery page:motion frames 3000 3000 3000
  rows twin page:motion cpu_ticks 100 100 100; rows gallery page:motion cpu_ticks 200 200 200
  rows twin page:motion cpu_ms_per_frame 0.5 0.5 0.5; rows gallery page:motion cpu_ms_per_frame 0.7 0.7 0.7
  rows twin page:motion render_hz 120 120 120; rows gallery page:motion render_hz 120 120 120)"
s_d2="$(summarise <<<"$drawn2")"
check summary-frames-drawn-scope "$(rv cpu_ticks "$s_d2") $(rv cpu_ms_per_frame "$s_d2")" "design differs: frames drawn | behind |"
flingw="$(printf '%s\n' "$hdr"; rows twin page:list frames 2000 2000 2000; rows gallery page:list frames 2000 2000 2000; rows twin page:list cpu_pct 10 10 10; rows gallery page:list cpu_pct 20 20 20; rows twin page:list fling_window 1 1 1; rows gallery page:list fling_window 1 1 1)"
check summary-fling-window "$(rv cpu_pct "$(summarise <<<"$flingw")")" "design differs: frames drawn |"
mixed_v="$(printf '%s\n' "$hdr"; rows twin settled pss_kb 1 2 3; row gallery 1 settled pss_kb 1 kb abc1234 1.0 inv1 0.1.0; row gallery 2 settled pss_kb 1 kb abc1234 1.0 inv1 0.2.0; row gallery 3 settled pss_kb 1 kb abc1234 1.0 inv1 0.1.0)"
check summary-mixed-versions "$(rv pss_kb "$(summarise <<<"$mixed_v")")" "— (mixed app versions) |"
few2="$(printf '%s\n' "$hdr"; rows twin settled pss_kb 1 2; rows gallery settled pss_kb 1 2 3)"
check summary-few-one-side "$(rv pss_kb "$(summarise <<<"$few2")")" "— (fewer than 3 runs a side) |"
pct="$(printf '%s\n' "$hdr"; rows twin page:motion cpu_pct 40.00 40.00 40.00; rows gallery page:motion cpu_pct 40.05 40.05 40.05; rows twin page:motion cpu_tick_ms 10 10 10; rows gallery page:motion cpu_tick_ms 10 10 10; rows twin page:motion window_cs 3000 3000 3000; rows gallery page:motion window_cs 3000 3000 3000)"
check summary-cpu-pct-floor "$(rv cpu_pct "$(summarise <<<"$pct")")" "level |"
restw="$(printf '%s\n' "$hdr"; rows twin rest missed_vsyncs 0 0 0; rows gallery rest missed_vsyncs 1199 1199 1199; rows twin rest cpu_ms_per_frame 1 1 1; rows gallery rest cpu_ms_per_frame 9 9 9; rows twin rest cpu_ticks 10 10 10; rows gallery rest cpu_ticks 30 30 30)"
s_rw="$(summarise <<<"$restw")"
check summary-rest-info "$(rv missed_vsyncs "$s_rw") $(rv cpu_ms_per_frame "$s_rw") $(rv cpu_ticks "$s_rw")" "— | — | behind |"
press="$(printf '%s\n' "$hdr"; rows twin page:gestures cpu_ticks 10 10 10; rows gallery page:gestures cpu_ticks 10 10 10)"
check summary-pressed-state "$(rv cpu_ticks "$(summarise <<<"$press")")" "level; pressed state differs |"
order="$(printf '%s\n' "$hdr"; for i in 1 2 3; do f=1.0; g=0.9; if [ "$i" = 2 ]; then f=0.9; g=1.0; fi; row twin $i settled pss_kb 100 kb abc1234 $f; row gallery $i settled pss_kb 100 kb abc1234 $g; done)"
check summary-conditions-any-order "$(rv pss_kb "$(summarise <<<"$order")")" "level; hardware acceleration differs |"

# --- Fix round 3 -----------------------------------------------------------------------------
# N1: a 1 s hold rests at its DOWN and at its UP; between them the app's own timers draw (the
# press at about 130 ms, the long-press at 400 ms on the platform, 500 ms in the gallery). Those
# intervals are hold timed, not stalls or misses; two bursts declared plus the hold expect 2 rests.
H=3000000000
before="$(frames_at 1000000000 $P 20)"
after_rel="$(frames_at $((H + 1030000000)) $P 20)"
for lp in 400 500; do
  held_lp="$( (printf '%s\n' "$before"; printf '%d %d\n%d %d\n' $((H + 130000000)) $P $((H + lp * 1000000)) $P; printf '%s\n' "$after_rel") | sort -n)"
  check "hold-longpress-$lp" "$(pick "$(present_stats "990000000:1000000000:tap $H:$((H + 1000000000)):hold" 2 <<<"$held_lp")" stalls missed hold_timed rest_gaps gaps_unexplained)" \
    "stalls=0 missed=0 hold_timed=1 rest_gaps=2 gaps_unexplained=0"
done
# The hold is counted from the records when analyse_window passes it (an unplaced hold too).
check hold-count-arg "$(pick "$(present_stats "990000000:1000000000:tap" 2 1 2 1 <<<"$(printf '%s\n' "$before" "$(frames_at $((H + 130000000)) $P 1)" "$after_rel")")" rest_gaps gaps_unexplained)" \
  "rest_gaps=2 gaps_unexplained=0"
# Gestures declares 9 bursts: five taps, the hold (one burst, two rests) and three drags.
check page-gestures "$(page_attrs gestures)" "Gestures 20 input_gestures 9 0 0"
# Mutation "UP never marks": a hold's UP alone ends a rest (its DOWN is before the burst).
hold_up="$( (frames_at 1000000000 $P 20; frames_at 1600000000 $P 20) | sort -n)"
check hold-up-alone-rest "$(pick "$(present_stats "900000000:1500000000:hold" <<<"$hold_up")" rest_gaps stalls)" "rest_gaps=1 stalls=0"

# Minor a: merged bursts (fewer rests than declared) are unexplained too; in clock mode as well.
check merged-bursts "$(pick "$(present_stats "$inputs3" 4 <<<"$three")" rest_gaps gaps_unexplained)" "rest_gaps=2 gaps_unexplained=1"
check gaps-clock-mode "$(pick "$(present_stats "$inputs3" 2 <<<"$three")" rest_gaps gaps_unexplained input_clock)" "rest_gaps=2 gaps_unexplained=1 input_clock=1"
# Minor d: a record with no kind is an error and is not placed.
check input-no-kind "$(parse_input_times 289983602 2>/dev/null <<<$'### input\n601615.00 1\n601615.10 1\n  RecentQueue: length=2\n    MotionEvent(action=DOWN), age=30ms\n    MotionEvent(action=UP), age=30ms\n601615.12 1\n')" "NA unknown"
check input-no-kind-error "$(parse_input_times 289983602 2>&1 >/dev/null <<<$'### input\n601615.00 1\n601615.10 1\n601615.12 1\n' | grep -c 'without a kind')" 1
# Minor b: typed text is recorded with its span as uncertainty, apart from the gestures' limit.
A_OFFSET=289983602
A_BASE=""
A_POLLS="$lat3"
A_PROC0=$'601600.00 0\n8424 (x) S 1 1 0 0 -1 0 0 0 0 0 100 50 0 0'
A_PROC1="$A_PROC0"
A_DECLARED=0
A_INPUTS=$'### input text 0\n601615.00 1\n601615.80 1\n### input tap 0\n601616.00 1\n601616.10 1\n  RecentQueue: length=2\n    MotionEvent(action=DOWN), age=30ms\n    MotionEvent(action=UP), age=30ms\n601616.12 1\n'
analyse_window
check text-err-apart "$W_TEXT_ERR $W_CLOCK_ERR" "800 20"

# Mutation "text uses the queue": a text record never runs dumpsys input.
reset_fake
pkg="dev.framebind.gallery"
INPUT_LOG="$work/inputs.txt"
: >"$INPUT_LOG"
type_text 'abc'
do_tap 10 20
INPUT_LOG=""
check text-no-queue "$(grep -c 'input text' "$work/log") $(grep 'input text' "$work/log" | grep -c 'dumpsys input' || true)" "1 0"
check tap-reads-queue "$(grep 'input tap' "$work/log" | grep -c 'dumpsys input')" 1
check text-record-header "$(grep -c '^### input text 0$' "$work/inputs.txt") $(grep -c '^### input tap 0$' "$work/inputs.txt")" "1 1"

# Mutations "guard no end anchor" and "guard no escape": the phone-side check run locally.
guard_on() {
  local focus_line="$1"
  (
    # A false positive: the eval below runs focus_guard's phone-side text, which calls dumpsys.
    # shellcheck disable=SC2329
    dumpsys() { printf '%s\n' "$focus_line"; }
    eval "$(focus_guard)"
  ) && echo yes || echo no
}
pkg="dev.framebind.gallery"
check guard-app "$(guard_on '  mCurrentFocus=Window{a1 u0 dev.framebind.gallery/dev.framebind.gallery.MainActivity}')" yes
check guard-dialog "$(guard_on '  mCurrentFocus=Window{a2 u0 dev.framebind.gallery}')" yes
check guard-prefix "$(guard_on '  mCurrentFocus=Window{a1 u0 dev.framebind.galleryX/dev.framebind.galleryX.MainActivity}')" no
check guard-dot "$(guard_on '  mCurrentFocus=Window{a1 u0 devXframebind.gallery/x.MainActivity}')" no
check guard-anr "$(guard_on '  mCurrentFocus=Window{a3 u0 Application Not Responding: dev.framebind.gallery}')" no
check guard-lock "$(guard_on '  mCurrentFocus=Window{a5 u0 com.example.lock/com.example.lock.LockActivity}')" no

# Mutations on the self-paced attribute: read from the page table scenario_page uses.
check page-fields "$(page_attrs fields)" "Fields 25 input_fields 0 1 0"
check page-plugins "$(page_attrs plugins)" "Plugins 20 input_plugins 4 1 0"
check page-widgets-stepped "$(page_attrs widgets-stepped)" "Widgets 30 input_widgets 0 1 0"
check page-widgets "$(page_attrs widgets)" "Widgets 30 input_widgets 0 0 0"
# Ruling 5: the List window flings every 4 s, 10 flings in 40 s.
check page-list "$(page_attrs list)" "List 40 input_list 10 0 1"
check page-unknown "$(status page_attrs nowhere 2>/dev/null)" no

# --- The one-time Compose app (benchmarks/android-compose) -----------------------------------
# A third app, named on the command line only: never in the default APPS, measured against the
# gallery alone, in the scenarios of the release baselines, into raw files of its own.
check compose-pkg "$(app_pkg compose)" dev.framebind.composetwin
check compose-activity "$(app_activity compose)" .MainActivity
check compose-apk "$(app_apk compose release)" \
  "$framebind_dir/benchmarks/android-compose/app/build/outputs/apk/release/app-release.apk"
check compose-not-default "$APPS" "gallery twin"
LAYER_OVERRIDE_COMPOSE="compose layer#2"
check compose-layer-override "$(app_layer compose)" "compose layer#2"
# The twin's override never reaches the Compose app (the picker finds no Compose layer here).
LAYER_OVERRIDE_COMPOSE=""
LAYER_OVERRIDE_TWIN="twin layer#1"
reset_fake
check compose-layer-not-twin "$(status app_layer compose 2>/dev/null)" no
LAYER_OVERRIDE_TWIN=""
check compose-raw-file "$(APPS="gallery compose" raw_file page:list)" \
  "$framebind_dir/benchmarks/results/android/raw/$(date +%F)-compose-page-list.tsv"
check compose-raw-file-two-apps "$(raw_file page:list)" \
  "$framebind_dir/benchmarks/results/android/raw/$(date +%F)-page-list.tsv"
check compose-raw-file-given "$(APPS="gallery compose" raw_out=/tmp/x.tsv raw_file settled)" /tmp/x.tsv
for sc in launch settled rest background page:list battery size; do
  check "compose-scenario-$sc" "$(APPS="gallery compose" status check_third_app "$sc")" yes
done
check check-device-several "$( (adb() { if [ "$*" = devices ]; then printf 'List of devices attached\nA1\tdevice\nB2\tdevice\n'; fi; }; ANDROID_SERIAL="" check_device) 2>&1 | grep -c 'ANDROID_SERIAL is not set; with more than one device, ANDROID_SERIAL selects the phone')" 1
# A phone on wireless debugging found by mDNS has a space in its serial; `adb devices` puts a tab
# before the state, so the serial is read up to the tab. An unauthorized one is still no device.
check check-device-wireless "$( (adb() { if [ "$*" = devices ]; then printf 'List of devices attached\nadb-R5 (2)._adb-tls-connect._tcp\tdevice\n'; fi; }; ANDROID_SERIAL="" check_device) 2>&1; echo "exit=$?") $( (adb() { if [ "$*" = devices ]; then printf 'List of devices attached\nadb-R5 (2)._adb-tls-connect._tcp\tunauthorized\n'; fi; }; ANDROID_SERIAL="" check_device) 2>&1 | grep -c 'no device connected')" "exit=0 1"
check compose-scenario-gestures "$(APPS="gallery compose" status check_third_app page:gestures 2>/dev/null)" no
# The Compose twin is HWUI: it has the GPU percentiles of gfxinfo; Flutter has no gfxinfo rows.
check compose-scenario-list-gpu "$(APPS="gallery compose" status check_third_app page:list-gpu)" yes
check flutter-scenario-list-gpu "$(APPS="gallery flutter" status check_third_app page:list-gpu 2>"$work/refused") $(grep -c 'Flutter has no gfxinfo' "$work/refused")" "no 1"
check compose-scenario-all "$(APPS="gallery compose" status check_third_app "$(scenario_list all)" 2>/dev/null)" no
check compose-with-twin "$(APPS="gallery twin compose" status check_third_app settled 2>/dev/null)" no
check compose-alone "$(APPS="compose" status check_third_app settled)" yes
check two-apps-any-scenario "$(status check_third_app "$(scenario_list all)")" yes
# page:list-gpu is named on the command line; `all` does not include it (it changes a system
# property of the phone).
check list-gpu-scenario "$(scenario_list page:list-gpu) $(scenario_list all | grep -c 'list-gpu' || true)" "page:list-gpu 0"
# A refused run touches no phone.
reset_fake
check compose-run-refused "$(status cmd_run page:gestures --apps gallery,compose 2>"$work/refused") $(wc -l <"$work/log" | tr -d ' ')" "no 0"
check compose-run-refused-why "$(grep -c "has no 'page:gestures' scenario" "$work/refused")" 1
reset_fake
check compose-run-refused-twin "$(status cmd_run settled --apps gallery,twin,compose 2>"$work/refused") $(grep -c 'against the gallery alone' "$work/refused") $(wc -l <"$work/log" | tr -d ' ')" "no 1 0"
# Clean-up force-stops the Compose app only when it ran; the two-app clean-up is unchanged.
reset_fake
RUN_STARTED=1
TIMESTATS_ON=0
BATTERY_UNPLUGGED=0
APPS="gallery compose"
cleanup 2>"$work/restored"
check compose-cleanup-log "$(tr '\n' '|' <"$work/log")" \
  "shell rm -f $UI_DUMP_PATH|shell am force-stop dev.framebind.gallery|shell am force-stop dev.framebind.nativetwin|shell am force-stop dev.framebind.composetwin|"
check compose-cleanup-says "$(grep -c 'Compose twin force-stopped' "$work/restored")" 1
APPS="gallery twin"
RUN_STARTED=0
# The summary names the Compose app on the native side; a twin set still says "twin".
compose_raw="$(printf '%s\n' "$hdr"; rows compose settled pss_kb 100000 101000 100500; rows gallery settled pss_kb 90000 90500 91000)"
s_compose="$(summarise <<<"$compose_raw")"
check compose-summary-names "$(grep -c -F 'Gallery 0.1.0; Compose twin 0.1.0.' <<<"$s_compose")" 1
check compose-summary-row "$(srow pss_kb "$s_compose")" "| pss_kb | count | 100500 | 1000 | 90500 | 1000 | 3 / 3 | ahead; hardware acceleration differs |"
check twin-summary-names "$(grep -c -F 'Gallery 0.1.0; twin 0.1.0.' <<<"$summary")" 1

# --- The Flutter app (benchmarks/android-flutter) ---------------------------------------------
# A third app as the Compose one: on the command line only, against the gallery alone, in the
# same six scenarios, into raw files of its own. Its frames are on its SurfaceView's layer.
check flutter-pkg "$(app_pkg flutter)" dev.framebind.fluttertwin
check flutter-activity "$(app_activity flutter)" .MainActivity
check flutter-apk "$(app_apk flutter release)" \
  "$framebind_dir/benchmarks/android-flutter/build/app/outputs/flutter-apk/app-arm64-v8a-release.apk"
check flutter-surface-layer "$(parse_surface_layers dev.framebind.fluttertwin <"$fx/handmade-layers-flutter.txt")" \
  "SurfaceView[dev.framebind.fluttertwin/dev.framebind.fluttertwin.MainActivity]@0(BLAST)#130616"
# A Xiaomi phone on Android 16 names the buffer layer with a hex token first and no "@0".
check flutter-surface-layer-hex-prefix "$(printf '%s\n' \
  'RequestedLayerState{f4da2d7 SurfaceView[dev.framebind.fluttertwin/dev.framebind.fluttertwin.MainActivity](BLAST)#4909 parentId=4908}' \
  'RequestedLayerState{SurfaceView[dev.framebind.fluttertwin/dev.framebind.fluttertwin.MainActivity]#4908 parentId=4907}' \
  'RequestedLayerState{abc1234 SurfaceView[dev.framebind.other/x.MainActivity](BLAST)#5001 parentId=5000}' |
  parse_surface_layers dev.framebind.fluttertwin)" \
  'f4da2d7 SurfaceView[dev.framebind.fluttertwin/dev.framebind.fluttertwin.MainActivity](BLAST)#4909'
# Android 17 names the window's frame layer with a "VRI-" prefix.
check layers-android-17-vri "$(printf '%s\n' \
  'RequestedLayerState{VRI-dev.framebind.gallery/dev.framebind.gallery.MainActivity#240905 parentId=240904}' \
  'RequestedLayerState{9aa0de5 ActivityRecordInputSink dev.framebind.gallery/.MainActivity#240903 parentId=240897 z=-2147483648}' \
  'RequestedLayerState{ActivityRecord{29483194 u0 dev.framebind.gallery/.MainActivity t1922}#240897 parentId=240896}' \
  'RequestedLayerState{403f3b7 dev.framebind.gallery/dev.framebind.gallery.MainActivity#240904 parentId=240897}' \
  'RequestedLayerState{VRI-dev.framebind.other/x.MainActivity#5 parentId=4}' |
  parse_layers dev.framebind.gallery)" \
  'VRI-dev.framebind.gallery/dev.framebind.gallery.MainActivity#240905'
check flutter-surface-none-for-gallery "$(parse_surface_layers dev.framebind.gallery <"$fx/handmade-layers-flutter.txt")" ""
check flutter-pick-surface "$(pick_layer dev.framebind.fluttertwin surface <"$fx/handmade-layers-flutter.txt" 2>/dev/null)" \
  "SurfaceView[dev.framebind.fluttertwin/dev.framebind.fluttertwin.MainActivity]@0(BLAST)#130616"
# The window layer alone (the SurfaceView not yet there) is never picked for Flutter.
check flutter-pick-window-only "$(grep -v SurfaceView "$fx/handmade-layers-flutter.txt" | status pick_layer dev.framebind.fluttertwin surface 2>/dev/null)" no
check flutter-pick-window-default "$(pick_layer dev.framebind.fluttertwin <"$fx/handmade-layers-flutter.txt" 2>/dev/null)" \
  "dev.framebind.fluttertwin/dev.framebind.fluttertwin.MainActivity#130613"
reset_fake
FAKE_LAYERS="$fx/handmade-layers-flutter.txt"
check flutter-app-layer "$(app_layer flutter)" \
  "SurfaceView[dev.framebind.fluttertwin/dev.framebind.fluttertwin.MainActivity]@0(BLAST)#130616"
FAKE_LAYERS="$fx/layers-gallery.txt"
LAYER_OVERRIDE_FLUTTER="flutter layer#3"
check flutter-layer-override "$(app_layer flutter)" "flutter layer#3"
LAYER_OVERRIDE_FLUTTER=""
LAYER_OVERRIDE_COMPOSE="compose layer#2"
reset_fake
check flutter-layer-not-compose "$(status app_layer flutter 2>/dev/null)" no
LAYER_OVERRIDE_COMPOSE=""
check flutter-raw-file "$(APPS="gallery flutter" raw_file page:list)" \
  "$framebind_dir/benchmarks/results/android/raw/$(date +%F)-flutter-page-list.tsv"
check flutter-raw-file-given "$(APPS="gallery flutter" raw_out=/tmp/x.tsv raw_file settled)" /tmp/x.tsv
for sc in launch settled rest background page:list battery size; do
  check "flutter-scenario-$sc" "$(APPS="gallery flutter" status check_third_app "$sc")" yes
done
check flutter-scenario-gestures "$(APPS="gallery flutter" status check_third_app page:gestures 2>/dev/null)" no
check flutter-scenario-all "$(APPS="gallery flutter" status check_third_app "$(scenario_list all)" 2>/dev/null)" no
check flutter-with-twin "$(APPS="gallery twin flutter" status check_third_app settled 2>/dev/null)" no
check flutter-with-compose "$(APPS="gallery compose flutter" status check_third_app settled 2>/dev/null)" no
check flutter-alone "$(APPS="flutter" status check_third_app settled)" yes
reset_fake
check flutter-run-refused "$(status cmd_run page:fields --apps gallery,flutter 2>"$work/refused") $(wc -l <"$work/log" | tr -d ' ')" "no 0"
check flutter-run-refused-why "$(grep -c "Flutter app has no 'page:fields' scenario" "$work/refused")" 1
reset_fake
check flutter-run-refused-compose "$(status cmd_run settled --apps gallery,compose,flutter 2>"$work/refused") $(grep -c 'one of compose and flutter' "$work/refused") $(wc -l <"$work/log" | tr -d ' ')" "no 1 0"
reset_fake
RUN_STARTED=1
TIMESTATS_ON=0
BATTERY_UNPLUGGED=0
APPS="gallery flutter"
cleanup 2>"$work/restored"
check flutter-cleanup-log "$(tr '\n' '|' <"$work/log")" \
  "shell rm -f $UI_DUMP_PATH|shell am force-stop dev.framebind.gallery|shell am force-stop dev.framebind.nativetwin|shell am force-stop dev.framebind.fluttertwin|"
check flutter-cleanup-says "$(grep -c 'Flutter twin force-stopped' "$work/restored")" 1
APPS="gallery twin"
RUN_STARTED=0
flutter_raw="$(printf '%s\n' "$hdr"; rows flutter settled pss_kb 100000 101000 100500; rows gallery settled pss_kb 90000 90500 91000)"
check flutter-summary-names "$(summarise <<<"$flutter_raw" | grep -c -F 'Gallery 0.1.0; Flutter twin 0.1.0.')" 1
# HWUI draws none of Flutter's frames: no gfxinfo reset, read or gfx_* row for it.
check gfxinfo-apps "$(for a in gallery twin compose flutter; do status reads_gfxinfo "$a"; done | tr '\n' ' ')" "no yes yes no "
saved_raw="$RAW"
RAW="$work/gfx.tsv"
W_INTERNAL="p50=1 p90=2 p99=3"
: >"$RAW"
emit_window flutter 1 page:list "" 2>/dev/null
check flutter-no-gfx-rows "$(grep -c 'gfx_' "$RAW" || true)" 0
: >"$RAW"
emit_window twin 1 page:list "" 2>/dev/null
check twin-gfx-rows "$(grep -c 'gfx_' "$RAW" || true)" 3
RAW="$saved_raw"
W_INTERNAL=""

# Mutation "pacing rule without its 10%": 105 against 100 differs by 5 but under 10%: judged.
pac10="$(printf '%s\n' "$hdr"; rows twin page:list missed_refreshes 0 0 0; rows gallery page:list missed_refreshes 3 3 3; rows twin page:list input_paced 100 100 100; rows gallery page:list input_paced 105 105 105)"
check summary-input-pacing-under-10pct "$(rv missed_refreshes "$(summarise <<<"$pac10")")" "behind |"
# Mutation "mismatch per app": a timestats mismatch on one app drops the pair's frame rows only.
mism_pair="$(printf '%s\n' "$hdr"
  rows twin page:list present_avg_ms 8.3 8.3 8.3 8.3; rows gallery page:list present_avg_ms 8.3 8.3 8.3 9.9
  rows twin page:list cpu_ticks 100 100 100 100; rows gallery page:list cpu_ticks 100 100 100 100
  row twin 4 page:list frames_mismatch 1)"
s_mp="$(summarise <<<"$mism_pair")"
check summary-mismatch-pair "$(srow present_avg_ms "$s_mp" | awk -F' [|] ' '{ print $7 }') $(srow cpu_ticks "$s_mp" | awk -F' [|] ' '{ print $7 }')" "3 / 3 4 / 4"
# Minor c: every run of both sides on the fallback: no verdict on the interval rows.
fb_all="$(printf '%s\n' "$hdr"; rows twin page:list present_avg_ms 8 8 8; rows gallery page:list present_avg_ms 9 9 9; rows twin page:list input_clock 0 0 0; rows gallery page:list input_clock 0 0 0)"
check summary-fallback-everywhere "$(rv present_avg_ms "$(summarise <<<"$fb_all")")" "design differs: clock differs |"

# --- The first frame after a return (return:list; part S task 19, G1 and G5) -------------------
# The app is on a page, goes Home, waits, and comes back through one `am start -W -n` of its
# launcher activity (the task resumes). /proc/uptime is read on both sides of that one adb call,
# so the first reading, placed on SurfaceFlinger's clock, is the return's start; the first frame
# the app's layer presented at or after it is the measure. The layer is looked up again after
# the return: a new surface can have a new layer id.
# A --latency poll of $3 presented frames $2 ns apart from $1, with no unused row (a full ring).
ring_rows() { awk -v t="$1" -v s="$2" -v n="$3" 'BEGIN { print 8333333; for (i = 0; i < n; i++) printf "%.0f\t%.0f\t%.0f\n", t + i * s - 3000000, t + i * s, t + i * s - 1000000 }'; }
RET_T0=311616398000000
ret_poll="$fx/handmade-latency-return.txt"
check first-after-picks-first "$(first_frame_after "$RET_T0" <"$ret_poll")" \
  "first=311616493000000 oldest=311615910000000 rolled=0 frames=5"
check first-after-edge-included "$(first_frame_after 311616493000000 <"$ret_poll" | cut -d' ' -f1)" "first=311616493000000"
check first-after-none "$(first_frame_after 311616700000000 <"$ret_poll" | cut -d' ' -f1)" "first=NA"
check first-after-pending-only "$(first_frame_after 0 <<<$'8333333\n300\t9223372036854775807\t290\n0\t0\t0\n')" \
  "first=NA oldest=NA rolled=0 frames=0"
check first-after-crlf "$(first_frame_after "$RET_T0" < <(sed 's/$/\r/' "$ret_poll") | cut -d' ' -f1)" "first=311616493000000"
# A full ring whose frames are all at or after the start may have lost the first; one that still
# holds older frames, or has an unused row, has not.
check first-after-full-ring-rolled "$(first_frame_after "$RET_T0" < <(ring_rows 311616490000000 8333333 127) | cut -d' ' -f3)" "rolled=1"
check first-after-full-ring-older "$(first_frame_after "$RET_T0" < <(ring_rows 311616000000000 8333333 127) | cut -d' ' -f3)" "rolled=0"
check first-after-unused-row "$(first_frame_after 311615000000000 <"$ret_poll" | cut -d' ' -f3)" "rolled=0"
check uptime-last "$(uptime_ns_last 289983602 <"$fx/handmade-return-start-hot.txt")" 311616588000000
check uptime-first "$(uptime_ns 289983602 <"$fx/handmade-return-start-hot.txt")" 311616398000000
check launch-state "$(parse_launch_state <"$fx/handmade-return-start-hot.txt") $(parse_launch_state <"$fx/handmade-return-start-cold.txt") [$(parse_launch_state <<<'Status: ok')]" "HOT COLD []"
check return-ms "$(return_ms 311616493000000 "$RET_T0")" 95.0

# The scenario through the fake device, gallery and Compose, and the rows it writes.
rrows() { awk -F '\t' '{ printf "%s=%s ", $6, $7 }' "$RAW"; }
# The dumps the scenario reads: Home (to open List), then the List page (the check after).
ret_dumps="$fx/ui-dump-home-gallery.xml $fx/ui-dump-list-gallery.xml"
return_run() {
  local app="${1:-gallery}"
  RAW="$work/return.tsv"
  : >"$RAW"
  reset_fake
  setn clock4 8000
  : >"$work/renderer"
  FAKE_DUMP_SEQ="$ret_dumps"
  CLOCK_OFFSET=289983602
  use_app "$app"
  run_scenario return:list "$app" 1
}
# A run that must succeed: a failure is a FAIL line (not the end of the test) with the first errors.
return_ok() {
  return_run "$@" 2>"$work/ret-err" || {
    echo "FAIL return run $*: $(head -n 2 "$work/ret-err" | tr '\n' ' ')"
    failed=1
  }
}
# The fake's sleep logs its argument while SLEEP_LOG is set, so the wait between Home and the
# return can be read.
SLEEP_LOG="$work/log"
return_ok gallery
check return-rows "$(rrows)" \
  "return_first_frame_ms=95.0 return_total_ms=118 return_command_ms=190.0 return_launch_state=HOT "
check return-scenario-column "$(awk -F '\t' '$5 == "return:list" && $2 == "gallery"' "$RAW" | wc -l | tr -d ' ') $(awk -F '\t' '$5 != "return:list" || $2 != "gallery"' "$RAW" | wc -l | tr -d ' ')" "4 0"
check return-valid "$(grep -c 'invalid' "$RAW" || true)" 0
check return-order "$(awk '/KEYCODE_HOME/ { printf "home " } /^sleep 10$/ { printf "away " } /^shell cat \/proc\/uptime; am start -W/ { printf "return " }' "$work/log")" "home away return "
check return-start-command "$(grep -c -x 'shell cat /proc/uptime; am start -W -n dev.framebind.gallery/.MainActivity; cat /proc/uptime' "$work/log") $(grep -c 'am start -W' "$work/log")" "1 2"
# After the return nothing runs code in the app before the frames are read: the layer is looked up
# again, then --latency is polled.
check return-then-layer-and-poll "$(awk 'f && n < 2 { print; n++ } /^shell cat \/proc\/uptime; am start -W/ { f = 1 }' "$work/log" | cut -c1-58 | tr '\n' '|')" \
  "shell dumpsys SurfaceFlinger --list|shell cat /proc/uptime; dumpsys SurfaceFlinger --latency '|"
check return-focus "$(inputs_sent) $(unchecked_inputs)" "2 0"
check return-list-page-checked "$(grep -c '^shell uiautomator dump' "$work/log")" 2
check return-property "$(grep -c 'setprop debug.framebind.renderer report=0' "$work/log") $RENDERER_PROP_SET|$(command cat "$work/renderer")" "1 0|"
# A new surface after the return has a new layer id: the poll reads the new one.
sed 's/#130608/#130999/' "$fx/layers-gallery.txt" >"$work/layers-after-return.txt"
FAKE_LAYERS_RETURN="$work/layers-after-return.txt"
return_ok gallery
check return-new-layer "$(grep -m1 'dumpsys SurfaceFlinger --latency' "$work/log" | grep -c '#130608') $(grep 'dumpsys SurfaceFlinger --latency' "$work/log" | tail -n 1 | grep -c '#130999')" "1 1"
FAKE_LAYERS_RETURN=""
# The Compose twin takes the same path with its own package and no renderer property.
LAYER_OVERRIDE_COMPOSE="dev.framebind.composetwin/dev.framebind.composetwin.MainActivity#77"
return_ok compose
check return-compose "$(rrows | cut -d' ' -f1-2) $(grep -c -x 'shell cat /proc/uptime; am start -W -n dev.framebind.composetwin/.MainActivity; cat /proc/uptime' "$work/log") $(grep -c 'setprop' "$work/log" || true)" \
  "return_first_frame_ms=95.0 return_total_ms=118 1 0"
LAYER_OVERRIDE_COMPOSE=""
# A start that was not HOT (a cold start, a new instance) is not a return: the run is invalid.
FAKE_RETURN="$fx/handmade-return-start-cold.txt"
return_ok gallery
check return-cold-invalid "$(awk -F '\t' '$6 == "invalid" { print $7 }' "$RAW") $(awk -F '\t' '$6 == "return_launch_state" { print $7 }' "$RAW")" "return-not-hot COLD"
FAKE_RETURN="$fx/handmade-return-start-hot.txt"
# A full ring after the return: the first frame may be lost, so the run is invalid.
ring_rows 311616490000000 8333333 127 >"$work/ring-after-return.txt"
FAKE_RETURN_LATENCY="$work/ring-after-return.txt"
return_ok gallery
check return-ring-invalid "$(awk -F '\t' '$6 == "invalid" { print $7 }' "$RAW")" "return-ring-full"
# Only older frames: no frame after the return, so the run stops after RETURN_POLLS polls.
printf '8333333\n311615900000000\t311615910000000\t311615905000000\n0\t0\t0\n' >"$work/old-only.txt"
FAKE_RETURN_LATENCY="$work/old-only.txt"
check return-no-frame "$(status return_run gallery 2>"$work/ret-err") $(grep -c 'no frame was presented' "$work/ret-err") $(awk 'f && /dumpsys SurfaceFlinger --latency/ { n++ } /^shell cat \/proc\/uptime; am start -W/ { f = 1 } END { print n + 0 }' "$work/log")" "no 1 10"
FAKE_RETURN_LATENCY="$fx/handmade-latency-return.txt"
# No clock offset: the first frame cannot be placed, so no row for it (check_clock marks the run).
FAKE_DUMP_SEQ="$ret_dumps"
RAW="$work/return.tsv"
: >"$RAW"
reset_fake
setn clock4 8000
: >"$work/renderer"
CLOCK_OFFSET=""
use_app gallery
run_scenario return:list gallery 1 2>"$work/ret-err" || echo "FAIL return run without a clock failed"
check return-no-clock "$(rrows) $(grep -c 'no clock offset' "$work/ret-err")" "return_total_ms=118 return_launch_state=HOT  1"
CLOCK_OFFSET=289983602
# No TotalTime in the output: the run stops, it does not record a hole.
FAKE_RETURN="$fx/handmade-return-start-no-total.txt"
check return-no-total "$(status return_run gallery 2>"$work/ret-err") $(grep -c 'TotalTime' "$work/ret-err")" "no 1"
FAKE_RETURN="$fx/handmade-return-start-hot.txt"
# The page after the return is not List (a new instance on Home): the run stops.
ret_dumps="$fx/ui-dump-home-gallery.xml $fx/ui-dump-home-gallery.xml"
check return-wrong-page "$(status return_run gallery 2>"$work/ret-err") $(grep -c 'is not shown' "$work/ret-err")" "no 1"
ret_dumps="$fx/ui-dump-home-gallery.xml $fx/ui-dump-list-gallery.xml"
# Only the List page is a return page, and a bad page name touches no phone.
reset_fake
check return-only-list "$(status scenario_return gallery 1 fields 2>/dev/null) $(wc -l <"$work/log" | tr -d ' ')" "no 0"
SLEEP_LOG=""
FAKE_DUMP_SEQ=""
FAKE_RETURN_LATENCY="$fx/handmade-latency-return.txt"

# The scenario is on the command line only; `all` leaves it out; both twins may run it.
check return-scenario-list "$(scenario_list return:list) $(scenario_list all | grep -c 'return' || true) $(status scenario_list return:fields 2>/dev/null)" "return:list 0 no"
check return-default-runs "$(default_runs return:list) $(default_runs page:list)" "10 5"
check return-third-app "$(APPS="gallery compose" status check_third_app return:list) $(APPS="gallery flutter" status check_third_app return:list) $(APPS="gallery twin" status check_third_app return:list)" "yes yes yes"
check return-floors "$(floor_for return_first_frame_ms) $(floor_for return_total_ms) $(floor_for return_command_ms)" "10 5 5"

# The summary: the 10 ms floor of the first-frame measure (the clock steps by 10 ms), the 5 ms
# floor of TotalTime, the command's duration and the launch state shown and not judged.
ret_raw="$(printf '%s\n' "$hdr"
  rows twin return:list return_first_frame_ms 100 100 100; rows gallery return:list return_first_frame_ms 108 108 108
  rows twin return:list return_total_ms 100 100 100; rows gallery return:list return_total_ms 108 108 108
  rows twin return:list return_command_ms 200 200 200; rows gallery return:list return_command_ms 100 100 100
  rows twin return:list return_launch_state HOT HOT HOT; rows gallery return:list return_launch_state HOT HOT HOT)"
s_ret="$(summarise <<<"$ret_raw")"
check return-summary-heading "$(grep -c -F -x '### return:list (release, commit abc1234, invocation inv1)' <<<"$s_ret")" 1
check return-summary-first-frame "$(rv return_first_frame_ms "$s_ret")" "level |"
check return-summary-total "$(rv return_total_ms "$s_ret")" "behind |"
check return-summary-command-info "$(rv return_command_ms "$s_ret")" "— |"
check return-summary-state-text "$(srow return_launch_state "$s_ret")" "| return_launch_state | count | HOT | — | HOT | — | 3 / 3 | — |"
# A run marked invalid leaves its pair out, as in every other scenario.
ret_bad="$ret_raw"$'\n'"$(row gallery 3 return:list invalid return-not-hot text)"
s_retbad="$(summarise <<<"$ret_bad")"
check return-summary-invalid "$(srow return_total_ms "$s_retbad" | awk -F' [|] ' '{ print $7 }') $(grep -c 'Pairs left out (a run invalid): 1\.' <<<"$s_retbad")" "2 / 2 1"

# --- Large input through a pipe: no parser may stop early and SIGPIPE the writer --------------
filler="$(awk 'BEGIN { for (i = 0; i < 40000; i++) print "  filler line " i " xxxxxxxxxx" }')"
if [ "${#filler}" -lt 1048576 ]; then
  echo "FAIL filler is only ${#filler} bytes"
  failed=1
fi
big() { printf '%s\n%s\n' "$1" "$filler"; }
# Feeds big "$1" through a pipe into the command $2..; the pipeline's status is its status.
big_into() {
  local input="$1"
  shift
  big "$input" | "$@"
}
# Prints big_into's output and its exit status: "<output> status=<n>".
piped() {
  local out st=0
  out="$(big_into "$@")" || st=$?
  printf '%s status=%s' "$out" "$st"
}
# The first field of parse_timestats, inside the same pipe. A false positive: big_into calls it
# through "$@".
# shellcheck disable=SC2329
timestats_total() { parse_timestats "$1" | cut -d" " -f1; }
fixture() { command cat "$fx/$1"; }
check large-layers "$(piped "$(fixture layers-gallery.txt)" pick_layer dev.framebind.gallery)" "$gl status=0"
check large-bounds "$(piped "$(fixture ui-dump-home-gallery.xml)" parse_bounds List)" "189 594 status=0"
check large-period "$(piped "$lat1" parse_latency_period)" "8333333 status=0"
check large-timestats "$(piped "$(fixture timestats-list-gallery.txt)" timestats_total "$gl")" "total=2021 status=0"
check large-vote "$(piped "$(fixture sf-dump-gallery.txt)" parse_layer_vote "$gl")" "0.00 Default NoPreference status=0"
check large-active "$(piped "$(fixture sf-dump-gallery.txt)" parse_active_hz)" "120.00 status=0"
check large-compile "$(piped "$(fixture dexopt.txt)" parse_compile_filter dev.framebind.gallery)" "run-from-apk status=0"
check large-am-start "$(piped "$(fixture am-start-gallery.txt)" parse_am_start)" "341 343 status=0"
check large-launch-state "$(piped "$(fixture handmade-return-start-hot.txt)" parse_launch_state)" "HOT status=0"
check large-uptime-last "$(piped "$(fixture handmade-return-start-hot.txt)" uptime_ns_last 289983602)" "311616588000000 status=0"
check large-first-frame "$(piped "$(fixture handmade-latency-return.txt)" first_frame_after 311616398000000)" "first=311616493000000 oldest=311615910000000 rolled=0 frames=5 status=0"
check large-thermal "$(piped "$(fixture thermalservice.txt)" parse_thermal)" "0 status=0"
check large-uid "$(piped "$(fixture package-gallery.txt)" parse_uid)" "u0a539 status=0"
check large-clock "$(piped "$(section clock-before "$wg")" parse_clock_offset)" "289983602 status=0"
check large-focus "$(status big_into "$(fake_window)" focus_ok "$pkg")" yes
check large-meminfo "$(piped "$(fixture meminfo-gallery.txt)" meminfo_table_kb "GL mtrack")" "13072 status=0"

check no-unexpected-adb-calls "$(wc -l <"$work/unexpected" | tr -d ' ')" 0
if [ -s "$work/unexpected" ]; then sed 's/^/  unexpected: /' "$work/unexpected"; fi
exit "$failed"
