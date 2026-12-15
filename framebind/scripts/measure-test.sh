#!/usr/bin/env bash
# Tests the parsers of measure.sh against sample dumpsys output. Needs no device and no adb.
# Usage: scripts/measure-test.sh (exits non-zero when a case fails)
set -euo pipefail

MEASURE_SOURCE_ONLY=1 source "$(dirname "${BASH_SOURCE[0]}")/measure.sh"

failed=0
check() {
  if [ "$2" = "$3" ]; then
    echo "ok   $1"
  else
    echo "FAIL $1: got '$2', want '$3'"
    failed=1
  fi
}
# Runs a status check: "yes" when the command succeeds, "no" when it fails.
status() {
  if "$@"; then echo yes; else echo no; fi
}

meminfo=$'Applications Memory Usage (in Kilobytes):\r
                   Pss  Private  Private  SwapPss      Rss     Heap     Heap     Heap\r
                 Total    Dirty    Clean    Dirty    Total     Size    Alloc     Free\r
  Native Heap    12000    11900        0        0    13000    20000    15000     5000\r
   EGL mtrack     9324     9324        0        0     9324        0        0        0\r
    GL mtrack    41216    41216        0        0    41216        0        0        0\r
        TOTAL   104512    90000     5000        0   150000    20000    15000     5000\r
'
gpumem=$'Memory snapshot for GPU 0:\r
Global total: 312000000\r
Proc 4321 total: 85983232\r
Proc 999 total: 1000\r
'
window_app=$'WINDOW MANAGER WINDOWS (dumpsys window windows)\r
  mCurrentFocus=Window{a1b2c3 u0 dev.framebind.gallery/dev.framebind.gallery.MainActivity}\r
  mFocusedApp=ActivityRecord{x}\r
'
window_shade=$'  mCurrentFocus=Window{d4e5 u0 NotificationShade}\r\n'
window_null=$'  mCurrentFocus=null\r\n'
focus_line="mCurrentFocus=Window{a1b2c3 u0 dev.framebind.gallery/dev.framebind.gallery.MainActivity}"

check pss "$(parse_pss <<<"$meminfo")" 104512
check egl-mtrack "$(parse_mtrack "EGL mtrack" <<<"$meminfo")" 9324
check gl-mtrack "$(parse_mtrack "GL mtrack" <<<"$meminfo")" 41216
check mtrack-missing "$(parse_mtrack "GL mtrack" <<<"TOTAL 1")" 0
check gpu "$(parse_gpu_mem 4321 <<<"$gpumem")" 85983232
check gpu-other-pid "$(parse_gpu_mem 999 <<<"$gpumem")" 1000
check gpu-missing "$(parse_gpu_mem 1 <<<"$gpumem")" ""
check gpu-pid-prefix "$(parse_gpu_mem 43 <<<"$gpumem")" ""
check mib "$(to_mib <<<"85983232")" 82.0
check mib-empty "$(to_mib <<<"")" ""
check focus-line "$(parse_focus <<<"$window_app")" "$focus_line"
check focus-app "$(status focus_is dev.framebind.gallery <<<"$window_app")" yes
check focus-shade "$(status focus_is dev.framebind.gallery <<<"$window_shade")" no
check focus-null "$(status focus_is dev.framebind.gallery <<<"$window_null")" no
check focus-package-prefix "$(status focus_is dev.framebind.gall <<<"$window_app")" no
check size "$(parse_size <<<$'Physical size: 1080x2400\r\nOverride size: 720x1600\r\n')" "720 1600"
check list-tab-stops "$LIST_TAB_STOPS" 5
check list-keys "$(list_keys)" "KEYCODE_TAB KEYCODE_TAB KEYCODE_TAB KEYCODE_TAB KEYCODE_TAB KEYCODE_ENTER"
check frames "$(count_frames <<<$'x frames=120 ui\ny\nz frames=3\n')" 2
# The settled reading (back on the gallery's Home page): its SUMMARY fields.
check settled-fields "$(settled_fields "$meminfo" 85983232)" \
  "pss_settled_kb=104512 gpu_settled_bytes=85983232 gpu_settled_mib=82.0"
check settled-fields-no-gpu "$(settled_fields "$meminfo" "")" \
  "pss_settled_kb=104512 gpu_settled_bytes=none gpu_settled_mib=none"

# Large input after the match, fed through a pipe as dumpsys output is: a parser that stopped
# reading at its first match would SIGPIPE the writer, and pipefail would fail the pipeline.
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
check large-focus "$(piped "$window_app" parse_focus)" "$focus_line status=0"
check large-focus-is "$(status big_into "$window_app" focus_is dev.framebind.gallery)" yes
check large-mtrack "$(piped "$meminfo" parse_mtrack "GL mtrack")" "41216 status=0"
check large-gpu "$(piped "$gpumem" parse_gpu_mem 4321)" "85983232 status=0"

# The frame_stats property: measure.sh sets it to 1 so a release build logs its frames= lines,
# keeps the value it found, and puts it back when it ends (an empty value with `setprop NAME ''`;
# a bare "" passes no value at all). A fake adb keeps the phone's value in a file.
fs_dir="$(mktemp -d "${TMPDIR:-/tmp}/measure-test.XXXXXX")"
trap 'rm -rf "$fs_dir"' EXIT
adb() {
  local args="$*"
  printf '%s\n' "$args" >>"$fs_dir/log"
  case "$args" in
    "shell getprop debug.framebind.frame_stats") command cat "$fs_dir/prop" ;;
    "shell setprop debug.framebind.frame_stats "*)
      if [ "${args##* }" = "''" ]; then : >"$fs_dir/prop"; else printf '%s\n' "${args##* }" >"$fs_dir/prop"; fi
      ;;
    "shell am force-stop "*) ;;
    *) echo "unexpected: $args" >>"$fs_dir/unexpected"; return 1 ;;
  esac
}
fs_phone() { tr -d '\n' <"$fs_dir/prop"; }
fs_reset() { : >"$fs_dir/log"; FRAME_STATS_SET=0; FRAME_STATS_BEFORE=""; }
: >"$fs_dir/unexpected"

: >"$fs_dir/prop"
fs_reset
enable_frame_stats
check frame-stats-set "$FRAME_STATS_SET|$(fs_phone)" "1|1"
restore_frame_stats
check frame-stats-restored-empty "$FRAME_STATS_SET|$(fs_phone)|$(command grep -c "^shell setprop debug.framebind.frame_stats ''\$" "$fs_dir/log")" "0||1"
printf '0\n' >"$fs_dir/prop"
fs_reset
enable_frame_stats
restore_frame_stats
check frame-stats-restored-zero "$FRAME_STATS_SET|$(fs_phone)" "0|0"
# The exit handler restores it and stops the app; one that never set it leaves the property alone.
: >"$fs_dir/prop"
fs_reset
pkg="dev.framebind.gallery"
enable_frame_stats
measure_cleanup
check frame-stats-exit-restores "$(fs_phone)|$(awk '/frame_stats .{2}$/ { printf "restore " } /force-stop/ { printf "stop " }' "$fs_dir/log")" "|restore stop "
printf '1\n' >"$fs_dir/prop"
fs_reset
measure_cleanup
check frame-stats-exit-untouched "$(fs_phone)|$(command grep -c 'frame_stats' "$fs_dir/log" || true)" "1|0"
# A value the phone does not take back is reported with the command that sets it by hand.
: >"$fs_dir/prop"
fs_reset
enable_frame_stats
check frame-stats-exit-stuck "$( (adb() { if [ "$*" = "shell getprop debug.framebind.frame_stats" ]; then echo 1; fi; }; measure_cleanup 2>&1) | command grep -c 'NOT restored.*adb shell "setprop debug.framebind.frame_stats '"''"'"')" 1
check frame-stats-no-unexpected-calls "$(wc -l <"$fs_dir/unexpected" | tr -d ' ')" 0
# A phone on wireless debugging found by mDNS has a space in its serial; `adb devices` puts a tab
# before the state, so the serial is read up to the tab. An unauthorized or offline one is no device.
devices_out=$'List of devices attached\nadb-R5 (2)._adb-tls-connect._tcp\tdevice\nA1\tunauthorized\nB2\toffline\nC3\tdevice\n\n'
check attached-devices "$( (adb() { if [ "$*" = devices ]; then printf '%s' "$devices_out"; fi; }; attached_devices) | tr '\n' '|')" \
  "adb-R5 (2)._adb-tls-connect._tcp|C3|"

exit "$failed"
