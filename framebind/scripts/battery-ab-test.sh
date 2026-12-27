#!/usr/bin/env bash
# Tests battery-ab.sh and battery-ab-device.sh on recorded and hand-made output. Needs no
# device: the host's `adb` is a shell function, and the phone is a folder ($work/phone, standing
# for /data/local/tmp) whose shell is ksh (the nearest shell to the phone's mksh on this Mac)
# with fake `dumpsys`, `input`, `am`, `pm`, `settings`, `getprop`, `setprop`, `uiautomator`,
# `wm`, `sleep` and `date` first on its PATH. Those fakes are this file, run with --fake: they
# log every call, serve the fixtures, and keep the phone's state in files.
# Fixtures: the recorded `dumpsys battery` and `dumpsys thermalservice` and the Home and List
# page dumps are compare.sh's (scripts/fixtures/compare/); handmade-windows.txt,
# handmade-power.txt and handmade-results.tsv (scripts/fixtures/battery-ab/) were written by hand:
# no run on battery power has been recorded. So are the dumps of the gallery's S6 and Lab pages
# there (handmade-ui-dump-s6-gallery.xml, handmade-ui-dump-lab-gallery.xml) and of S2's card feed
# (handmade-ui-dump-s2-gallery.xml): the Home and List dumps are recorded, the other three are
# made from the page code and not seen on the phone.
# Usage: scripts/battery-ab-test.sh (exits non-zero when a case fails); BATTERY_AB_TESTS="<name>
# ..." runs only the named cases.
# Each case, and the helpers it calls, runs through run_test "<name>", which ShellCheck does not
# follow.
# shellcheck disable=SC2329
set -euo pipefail

# --- The fake phone commands (run as their own processes) -------------------------------------
# State files in $FAKE_DIR: clock (s), app (the focused package), page (home or list), props,
# counters, and the triggers a case sets (lost_at, asleep_at, replug_at, low_at, saver_at,
# no_charge_at, setprop_noop, setprop_fail_from, getprop_fails, tap_missed, hold).
fget() { command cat "$FAKE_DIR/$1" 2>/dev/null || printf '%s' "${2:-}"; }
fput() { printf '%s' "$2" >"$FAKE_DIR/$1"; }
# Increments counter $1 and prints its new value.
fcount() {
  local n
  n=$(($(fget "$1" 0) + 1))
  fput "$1" "$n"
  echo "$n"
}
# Section $1 of fixture file $2.
fsection() { awk -v s="### $1" '$0 == s { p = 1; next } /^### / { p = 0 } p' "$2"; }
# Whether counter value $1 has reached the trigger in state file $2 (unset: never).
reached() {
  local at
  at="$(fget "$2")"
  [ -n "$at" ] && [ "$1" -ge "$at" ]
}
fake_dumpsys() {
  local n kind pkg level usb charge
  case "$1" in
    window)
      n="$(fcount window_n)"
      pkg="$(fget app)"
      kind=app
      if [ -z "$pkg" ]; then kind=launcher; fi
      if reached "$n" lost_at; then kind="$(fget lost_kind)"; fi
      fsection "$kind" "$FAKE_FX/handmade-windows.txt" | sed "s/PKG/$pkg/g"
      ;;
    power)
      # A system message on stderr: the run must keep it out of its log.
      echo "dumpsys power: note PRIVATE-NOISE com.example.notes" >&2
      n="$(fcount power_n)"
      kind=awake
      if reached "$n" asleep_at; then kind=asleep; fi
      fsection "$kind" "$FAKE_FX/handmade-power.txt"
      ;;
    battery)
      n="$(fcount battery_n)"
      # battery_cost: seconds each reading takes, so a check cycle runs longer than its sleep.
      fput clock $(($(fget clock 0) + $(fget battery_cost 0)))
      usb=false
      if [ "$n" -le "$(fget unplug_after 1)" ] || reached "$n" replug_at; then usb=true; fi
      level="$(fget level 77)"
      if reached "$n" low_at; then level=20; fi
      charge=$((4309000 - $(fget clock 0) * 50))
      if [ "$(fget no_charge 0)" = 1 ] || reached "$n" no_charge_at; then charge=""; fi
      sed -e "s/USB powered: .*/USB powered: $usb\r/" -e "s/^\( *\)level: .*/\1level: $level\r/" \
        -e "s/^\( *\)voltage: .*/\1voltage: $((4207 - $(fget clock 0) / 30))\r/" \
        -e "s/Charge counter: .*/Charge counter: $charge\r/" "$FAKE_FXC/battery.txt" |
        if [ -z "$charge" ]; then command grep -v 'Charge counter'; else command cat; fi
      ;;
    thermalservice) sed "s/^Thermal Status: 0/Thermal Status: $(fget thermal 0)/" "$FAKE_FXC/thermalservice.txt" ;;
    *) echo "dumpsys $*" >>"$FAKE_DIR/unexpected"; return 1 ;;
  esac
}
fake_settings() {
  local n
  case "$*" in
    "get global low_power")
      n="$(fcount saver_n)"
      if reached "$n" saver_at; then echo 1; else fget saver 0; echo; fi
      ;;
    "get system screen_off_timeout") fget timeout 1800000; echo ;;
    # The run raises the timeout of a rest workload; settings_put_fail_from makes that call, and
    # every later one, fail.
    "put system screen_off_timeout "*)
      if reached "$(fcount settings_put_n)" settings_put_fail_from; then return 1; fi
      fput timeout "$4"
      ;;
    "get system screen_brightness_mode") fget brightness_mode 0; echo ;;
    "get system screen_brightness") echo 128 ;;
    *) echo "settings $*" >>"$FAKE_DIR/unexpected"; return 1 ;;
  esac
}
fake_am() {
  case "$1" in
    force-stop) if [ "$(fget app)" = "$2" ]; then fput app ""; fi ;;
    # The gallery started with open=s6 or open=s2 in the lab property opens on that frame;
    # otherwise on its Home page.
    start)
      fput app "${4%%/*}"
      if command grep -q '^debug.framebind.renderer=.*open=s6' "$FAKE_DIR/props" 2>/dev/null; then
        fput page s6
      elif command grep -q '^debug.framebind.renderer=.*open=s2' "$FAKE_DIR/props" 2>/dev/null; then
        fput page s2
      else
        fput page home
      fi
      echo "Status: ok"
      ;;
    *) echo "am $*" >>"$FAKE_DIR/unexpected"; return 1 ;;
  esac
}
fake_sleep() {
  local s="${1%%.*}" i
  fput clock $(($(fget clock 0) + s))
  # The fling workload sleeps 3 s between flings; the rest workload sleeps 30 s between checks.
  if { [ "$s" = 3 ] || [ "$s" = 30 ]; } && [ -e "$FAKE_DIR/hold" ]; then
    : >"$FAKE_DIR/held"
    for ((i = 0; i < 800; i++)); do
      if [ ! -e "$FAKE_DIR/hold" ]; then break; fi
      /bin/sleep 0.025
    done
  fi
  # Waits for another process (start's wait for the pid, stop's wait) take real time. Not
  # `command sleep`: the phone's PATH finds this fake first.
  if [ "$s" = 1 ]; then /bin/sleep 0.05; fi
}
# The phone's `sh`: ksh running the script $0 with its arguments, its built-in sleep removed.
# The quotes keep $0 and $@ for ksh.
# shellcheck disable=SC2016
KSH_NO_BUILTIN_SLEEP='builtin -d sleep; . "$0" "$@"'
fake_main() {
  local name="$1"
  shift
  printf '%s %s\n' "$name" "$*" >>"$FAKE_DIR/calls"
  case "$name" in
    dumpsys) fake_dumpsys "$@" ;;
    settings) fake_settings "$@" ;;
    am) fake_am "$@" ;;
    pm)
      if command grep -qx "$2" "$FAKE_DIR/missing" 2>/dev/null; then return 1; fi
      echo "package:/data/app/~~x/$2/base.apk"
      ;;
    getprop)
      if [ -e "$FAKE_DIR/getprop_fails" ]; then return 1; fi
      sed -n "s/^$1=//p" "$FAKE_DIR/props" 2>/dev/null | head -n 1
      ;;
    setprop)
      # setprop_noop: the call succeeds and changes nothing; setprop_fail_from: from that call on,
      # it fails.
      if [ -e "$FAKE_DIR/setprop_noop" ]; then return 0; fi
      if reached "$(fcount setprop_n)" setprop_fail_from; then return 1; fi
      command grep -v "^$1=" "$FAKE_DIR/props" >"$FAKE_DIR/props.tmp" 2>/dev/null || true
      printf '%s=%s\n' "$1" "$2" >>"$FAKE_DIR/props.tmp"
      mv "$FAKE_DIR/props.tmp" "$FAKE_DIR/props"
      ;;
    input)
      if [ "$1" = tap ] && [ ! -e "$FAKE_DIR/tap_missed" ]; then fput page list; fi
      ;;
    sleep) fake_sleep "$@" ;;
    date) fget clock 0; echo ;;
    wm) printf 'Physical size: 1268x2756\r\n' ;;
    uiautomator)
      # dump_page makes a case show another page than the app's own (home, home-redesign, lab, s6
      # or s2); the s6, s2 and lab dumps are handmade, the others recorded.
      page="$(fget dump_page "$(fget page home)")"
      if [ "$(fget app)" != dev.framebind.gallery ]; then
        command cat "$FAKE_FXC/ui-dump-$page-twin.xml" >"$2"
      elif [ "$page" = s6 ] || [ "$page" = lab ] || [ "$page" = s2 ]; then
        command cat "$FAKE_FX/handmade-ui-dump-$page-gallery.xml" >"$2"
      else
        command cat "$FAKE_FXC/ui-dump-$page-gallery.xml" >"$2"
      fi
      echo "UI hierchary dumped to: $2"
      ;;
    # ksh93 has a built-in sleep, which would bypass the fake; the phone's mksh calls toybox's.
    sh) exec ksh -c "$KSH_NO_BUILTIN_SLEEP" "$@" ;;
    *) echo "$name $*" >>"$FAKE_DIR/unexpected"; return 1 ;;
  esac
}
if [ "${1:-}" = --fake ]; then
  shift
  fake_main "$@"
  exit $?
fi

# --- The test harness --------------------------------------------------------------------------
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
self="$here/$(basename "${BASH_SOURCE[0]}")"
work="$(mktemp -d "${TMPDIR:-/tmp}/battery-ab-test.XXXXXX")"
export FAKE_DIR="$work/fake" FAKE_FX="$here/fixtures/battery-ab" FAKE_FXC="$here/fixtures/compare"
PHONE_ROOT="$work/phone"
PHONE_PATH="$work/bin:/usr/bin:/bin"
RUN_DIR="$PHONE_ROOT/framebind-battery-ab"
DEVICE="$here/battery-ab-device.sh"
HOST="$here/battery-ab.sh"
PROP=debug.framebind.renderer
mkdir -p "$work/bin"
for name in dumpsys settings am pm getprop setprop input sleep date wm uiautomator sh; do
  printf '#!/bin/bash\nexec /bin/bash "%s" --fake %s "$@"\n' "$self" "$name" >"$work/bin/$name"
  chmod +x "$work/bin/$name"
done
# A phone command that must never run: adb on the phone's PATH. The fake's own $* and $FAKE_DIR.
# shellcheck disable=SC2016
printf '#!/bin/bash\necho "adb $*" >>"$FAKE_DIR/unexpected"\nexit 1\n' >"$work/bin/adb"
chmod +x "$work/bin/adb"

kill_runs() {
  local p
  rm -f "$FAKE_DIR/hold"
  if [ -s "$RUN_DIR/pid" ]; then
    p="$(command cat "$RUN_DIR/pid")"
    kill -9 "$p" 2>/dev/null || true
  fi
}
trap 'kill_runs; rm -rf "$work"' EXIT

# /data/local/tmp/ in a phone path or command becomes the phone folder.
map() { printf '%s' "${1//\/data\/local\/tmp\//$PHONE_ROOT/}"; }
# Runs command line $1 in the phone's shell.
phone() { env PATH="$PHONE_PATH" FAKE_DIR="$FAKE_DIR" FAKE_FX="$FAKE_FX" FAKE_FXC="$FAKE_FXC" ksh -c "$(map "$1")"; }
# The host's adb: every call logged; devices from $FAKE_DIR/devices.
adb() {
  printf 'adb %s\n' "$*" >>"$FAKE_DIR/calls"
  case "$1" in
    devices) printf 'List of devices attached\n'; command cat "$FAKE_DIR/devices" ;;
    push) sed "s#/data/local/tmp/#$PHONE_ROOT/#g" "$2" >"$(map "$3")" ;;
    pull) command cat "$(map "$2")" >"$3" ;;
    shell) shift; phone "$*" ;;
    *) echo "adb $*" >>"$FAKE_DIR/unexpected"; return 1 ;;
  esac
}
# A fresh phone: nothing pushed, every fake state at its default, one device attached.
fresh_phone() {
  kill_runs
  rm -rf "$PHONE_ROOT" "$FAKE_DIR"
  mkdir -p "$PHONE_ROOT" "$FAKE_DIR"
  printf 'SERIAL1\tdevice\n' >"$FAKE_DIR/devices"
  : >"$FAKE_DIR/calls"
  : >"$FAKE_DIR/props"
  unset ANDROID_SERIAL
}
push_device() {
  if [ ! -f "$DEVICE" ]; then echo "no $DEVICE"; return 1; fi
  adb push "$DEVICE" /data/local/tmp/framebind-battery-ab.sh
}
dev() { phone "sh /data/local/tmp/framebind-battery-ab.sh $*"; }
# The arguments of a one-minute, one-round run (A B B A): gallery with coords=1 against gallery
# with the property empty. Tap positions are the gallery's List control (compare's fixture).
ARGS_1="1 1 634 2067 689 dev.framebind.gallery 189 594 coords=1 dev.framebind.gallery 189 594 -"
# The arguments of a one-minute, one-round rest run: both arms the gallery with open=s6 as the
# last key, the taps placeholders (a rest arm sends none), the workload last.
ARGS_REST="1 1 634 2067 689 dev.framebind.gallery 1 1 coords=1,open=s6 dev.framebind.gallery 1 1 open=s6 rest"
# The arguments of a one-minute, one-round feed run: as ARGS_REST with open=s2 and the workload feed.
ARGS_FEED="1 1 634 1653 1102 dev.framebind.gallery 1 1 coords=1,open=s2 dev.framebind.gallery 1 1 open=s2 feed"
# The screen timeout a one-minute, one-round rest run asks for, in ms: the unplug wait (300 s),
# the settle (120 s), four arms of 60 s and a margin of 600 s.
REST_TIMEOUT_MS=1260000
# Waits (a hang guard of 10 s) until file $1 exists.
wait_file() {
  local i
  for ((i = 0; i < 400; i++)); do
    if [ -e "$1" ]; then return 0; fi
    command sleep 0.025
  done
  echo "timed out waiting for $1"
  return 1
}
# Waits until the run has released its lock (the worker ended), then prints its state.
wait_end() {
  local i
  for ((i = 0; i < 1200; i++)); do
    if [ ! -d "$RUN_DIR/lock" ] && [ ! -e "$RUN_DIR/pid" ]; then
      command cat "$RUN_DIR/state"
      return 0
    fi
    command sleep 0.025
  done
  echo "timed out waiting for the run to end"
  return 1
}
state() { command cat "$RUN_DIR/state"; }
# The names in folder $1, one line each (none when it is empty or missing).
names_in() {
  local f
  for f in "$1"/*; do
    if [ -e "$f" ]; then basename "$f"; fi
  done
}
prop_now() { sed -n "s/^$PROP=//p" "$FAKE_DIR/props"; }
# The call log's lines matching $1, counted.
calls_n() { command grep -cE "$1" "$FAKE_DIR/calls" || true; }

expect() {
  if [ "$2" = "$3" ]; then return 0; fi
  echo "  $1: got '$2', want '$3'"
  return 1
}
expect_match() {
  if printf '%s' "$2" | command grep -qE "$3"; then return 0; fi
  echo "  $1: '$2' does not match '$3'"
  return 1
}
# The exit status of a command, its output dropped.
status_of() {
  local st=0
  ("$@") >/dev/null 2>&1 || st=$?
  echo "$st"
}
failed=0
# Runs case $1 in a subshell on a fresh phone, when BATTERY_AB_TESTS is unset or names it.
run_test() {
  local st=0
  case " ${BATTERY_AB_TESTS:-$1} " in *" $1 "*) ;; *) return 0 ;; esac
  fresh_phone
  set +e
  (
    set -e
    "$1"
  )
  st=$?
  set -e
  if [ "$st" = 0 ]; then echo "ok   $1"; else echo "FAIL $1"; failed=1; fi
  if [ -s "$FAKE_DIR/unexpected" ]; then
    echo "FAIL $1: unexpected phone calls:"
    sed 's/^/  /' "$FAKE_DIR/unexpected"
    failed=1
  fi
}
# shellcheck source=battery-ab.sh
host() { BATTERY_AB_SOURCE_ONLY=1 source "$HOST"; }
dev_fn() { phone "AB_SOURCE_ONLY=1 . /data/local/tmp/framebind-battery-ab.sh; $1"; }

# --- The A/B measure -----------------------------------------------------------------------------
parses_the_charge_counter_in_microampere_hours() {
  push_device
  local rec="$FAKE_FXC/battery.txt"
  expect charge "$(dev_fn "parse_charge_uah <$rec")" 4309000
  expect level "$(dev_fn "parse_level <$rec")" 77
  expect voltage "$(dev_fn "parse_voltage_mv <$rec")" 4207
  expect powered-usb "$(dev_fn "parse_powered <$rec")" 1
  expect unplugged "$(sed 's/USB powered: true/USB powered: false/' "$rec" | phone "AB_SOURCE_ONLY=1 . /data/local/tmp/framebind-battery-ab.sh; parse_powered")" ""
  expect no-counter "$(command grep -v 'Charge counter' "$rec" | phone "AB_SOURCE_ONLY=1 . /data/local/tmp/framebind-battery-ab.sh; parse_charge_uah")" ""
  expect thermal "$(dev_fn "parse_thermal <$FAKE_FXC/thermalservice.txt")" 0
}
an_arm_is_mah_from_before_minus_after() {
  host
  local out
  out="$(cmd_report "$FAKE_FX/handmade-results.tsv")"
  expect_match arm-a "$out" 'arm A dev\.framebind\.gallery renderer=-: mAh 41\.0 41\.4 median 41\.2 spread 0\.4 \(2 valid of 2\)'
  expect_match arm-b "$out" 'arm B dev\.framebind\.gallery renderer=coords=1: mAh 39\.5 39\.3 median 39\.4 spread 0\.2 \(2 valid of 2\)'
  # Each row with its duration, flings, level, voltage and thermal status.
  expect_match row "$out" 'step 1 round 1 arm A: 41\.0 mAh, 600 s, 200 flings, level 77 to 76, 4207 to 4190 mV, thermal 0 to 0; valid'
}
the_spread_is_the_range_of_repeats_and_a_smaller_difference_is_no_verdict() {
  host
  local out wide one
  out="$(cmd_report "$FAKE_FX/handmade-results.tsv")"
  expect_match verdict "$out" 'B minus A: -1\.8 mAh; verdict: B lower'
  # Step 3's B arm used 43.0 mAh: B's spread (3.5) is above the difference (0.05).
  wide="$work/wide.tsv"
  awk -F '\t' -v OFS='\t' 'NR == 4 { $10 = 4185500 } { print }' "$FAKE_FX/handmade-results.tsv" >"$wide"
  out="$(cmd_report "$wide")"
  expect_match wide-spread "$out" 'arm B .* spread 3\.5 '
  expect_match no-verdict "$out" 'verdict: no verdict \(the difference is within the spread\)'
  one="$work/one.tsv"
  head -n 3 "$FAKE_FX/handmade-results.tsv" >"$one"
  expect_match one-repeat "$(cmd_report "$one")" 'verdict: no verdict \(fewer than two valid repeats of an arm\)'
}
a_thermal_status_above_zero_before_an_arm_marks_it_invalid() {
  host
  local hot out
  hot="$work/hot.tsv"
  # Step 1 hot before (and its brightness odd: an invalid row sets no baseline); step 2 hot after.
  awk -F '\t' -v OFS='\t' 'NR == 2 { $15 = 1; $18 = 100 } NR == 3 { $16 = 2 } { print }' "$FAKE_FX/handmade-results.tsv" >"$hot"
  out="$(cmd_report "$hot")"
  expect_match invalid "$out" 'step 1 round 1 arm A: .*; invalid: thermal'
  expect_match after-shown "$out" 'step 2 round 1 arm B: .*thermal 0 to 2; valid'
  expect_match a-one-valid "$out" 'arm A .*mAh 41\.4 .*\(1 valid of 2\)'
  expect_match b-valid "$out" 'arm B .*\(2 valid of 2\)'
  expect_match no-verdict "$out" 'verdict: no verdict \(fewer than two valid repeats of an arm\)'
  # On the phone: the arm's row carries the status read before it.
  push_device
  fput thermal 2
  dev start "$ARGS_1" >/dev/null
  wait_end >/dev/null
  expect row-thermal "$(awk -F '\t' 'NR == 2 { print $15 }' "$RUN_DIR/results.tsv")" 2
}
# Rows the report refuses to count: an unreadable counter, a counter that did not fall, an
# unknown or automatic brightness mode, a brightness that changed.
a_counter_that_is_unreadable_or_did_not_fall_marks_the_arm_invalid() {
  host
  local bad out
  bad="$work/bad.tsv"
  awk -F '\t' -v OFS='\t' 'NR == 2 { $10 = "" } NR == 3 { $10 = $9 } NR == 4 { $17 = "-" } { print }' \
    "$FAKE_FX/handmade-results.tsv" >"$bad"
  out="$(cmd_report "$bad")"
  expect_match unreadable "$out" 'step 1 round 1 arm A: -- mAh.*; invalid: charge_unreadable'
  expect_match unchanged "$out" 'step 2 round 1 arm B: .*; invalid: charge_unchanged'
  expect_match mode-unknown "$out" 'step 3 round 1 arm B: .*; invalid: brightness_mode_unknown'
  # The baseline is the first valid row's brightness (step 1's here).
  awk -F '\t' -v OFS='\t' 'NR == 5 { $18 = 90 } { print }' "$FAKE_FX/handmade-results.tsv" >"$bad"
  expect_match brightness-changed "$(cmd_report "$bad")" 'step 4 round 1 arm A: .*; invalid: brightness_changed'
  awk -F '\t' -v OFS='\t' 'NR == 2 { $10 = $9 + 1000 } { print }' "$FAKE_FX/handmade-results.tsv" >"$bad"
  expect_match rose "$(cmd_report "$bad")" 'step 1 round 1 arm A: .*; invalid: charge_rose'
  # On the phone: a counter that cannot be read after an arm stops the run, and no row is kept.
  push_device >/dev/null
  fput no_charge_at 11
  dev start "$ARGS_1" >/dev/null
  expect stopped "$(wait_end)" "state=stopped reason=no_charge_counter round=1/1 step=1/4 arm=A restored=prop:ok apps:stopped"
  expect rows "$(wc -l <"$RUN_DIR/results.tsv" | tr -d ' ')" 1
}
# A lost focus at the third fling's check, for every kind of window that can take it.
a_lost_focus_stops_the_arm_and_is_reported() {
  local kind
  for kind in shade lock call install playprotect screensaver anr crash prefix private null none launcher; do
    fresh_phone
    push_device >/dev/null
    fput lost_at 6
    fput lost_kind "$kind"
    dev start "$ARGS_1" >/dev/null
    expect "$kind-state" "$(wait_end)" "state=stopped reason=focus round=1/1 step=1/4 arm=A restored=prop:ok apps:stopped"
    # The tap and two flings; nothing after the check that found another window.
    expect "$kind-inputs" "$(calls_n '^input ')" 3
    expect "$kind-prop" "$(prop_now)" ""
    if command grep -rq 'PRIVATE' "$RUN_DIR"; then echo "  $kind: a window name was written on the phone"; return 1; fi
  done
  fresh_phone
  push_device >/dev/null
  fput asleep_at 4
  dev start "$ARGS_1" >/dev/null
  expect screen-off "$(wait_end)" "state=stopped reason=screen_off round=1/1 step=1/4 arm=A restored=prop:ok apps:stopped"
  expect screen-off-inputs "$(calls_n '^input ')" 2
}
the_list_page_is_checked_after_the_tap() {
  push_device >/dev/null
  : >"$FAKE_DIR/tap_missed"
  dev start "$ARGS_1" >/dev/null
  expect stopped "$(wait_end)" "state=stopped reason=list_not_shown round=1/1 step=1/4 arm=A restored=prop:ok apps:stopped"
  expect inputs "$(calls_n '^input ')" 1
  expect dump-removed "$([ -e "$RUN_DIR/ui.xml" ] && echo yes || echo no)" no
}
the_list_marker_finds_a_joined_row_name() {
  # The redesign's rows are named by their title, subtitle and value joined with ", " (recorded
  # on the Poco on 2026-12-11), the older pages and the twins by their title alone: the marker
  # finds Row 1 in both forms, never Row 10, and never on the Home page.
  local marker
  marker="$(sed -n "s/^LIST_MARKER='\\(.*\\)'$/\\1/p" "$DEVICE")"
  expect marker-read "$([ -n "$marker" ] && echo yes || echo no)" yes
  expect marker-redesign-list "$(command grep -c "$marker" "$FAKE_FXC/ui-dump-list-redesign-gallery.xml")" 1
  expect marker-older-list "$(command grep -c "$marker" "$FAKE_FXC/ui-dump-list-gallery.xml")" 1
  expect marker-not-row-10 "$(command grep -c "$marker" "$FAKE_FXC/handmade-ui-dump-joined-labels.xml" || true)" 0
  expect marker-not-home "$(command grep -c "$marker" "$FAKE_FXC/ui-dump-home-redesign-gallery.xml" || true)" 0
}
unknown_arguments_are_refused() {
  host
  local a
  for a in "frobnicate" "run gallery/compose 10 --bogus 1" "run gallery/compose" "run gallery/compose 10 extra" \
    "run gallery/compose/twin 10" "run gallery 10" "run gallery:coords=1/compose:coords=1 10" \
    "run gallery/compose:report=1 10" "run gallery:x;reboot/compose 10" "run gallery:Coords=1/compose 10" \
    "run notes/compose 10" "run gallery/compose 0" "run gallery/compose 31" "run gallery/compose 1x" \
    "run gallery/compose 10 --rounds 4" "run gallery/compose 10 --rounds 0" "run gallery/gallery 10" \
    "run gallery:coords=1/gallery:coords=1 10" "status extra" "stop extra" "push extra" "report" "pull a b"; do
    # shellcheck disable=SC2086 # each case is a list of words
    expect "host '$a'" "$(status_of main $a)" 2
  done
  expect host-sent-nothing "$(calls_n '^adb (shell|push|pull)')" 0
  push_device >/dev/null
  # The host refuses shell characters before they reach the phone's shell; these are words the
  # device must refuse on its own.
  for a in "bogus" "status extra" "stop extra" "start" "start ${ARGS_1% *}" \
    "start ${ARGS_1/dev.framebind.gallery/com.example.app}" "start ${ARGS_1/coords=1/COORDS}" \
    "start ${ARGS_1/coords=1/coords=1.5}" \
    "start ${ARGS_1/dev.framebind.gallery 189 594 -/dev.framebind.composetwin 189 594 report=1}" \
    "start ${ARGS_1/1 1 634/0 1 634}" "start ${ARGS_1/1 1 634/31 1 634}" "start ${ARGS_1/1 1 634/1 4 634}" \
    "start ${ARGS_1/ 634 / -1 }" "start ${ARGS_1/ 634 / 0634 }"; do
    expect "device '$a'" "$(status_of dev "$a")" 2
  done
  expect device-changed-nothing "$(calls_n '^(setprop|am|input) ')" 0
  expect device-no-files "$(names_in "$RUN_DIR")" ""
}
the_device_script_never_resets_batterystats() {
  local code
  code="$(command grep -vhE '^[[:space:]]*#' "$DEVICE" "$HOST")"
  expect no-reset-flag "$(printf '%s\n' "$code" | command grep -cE -- '--reset|batterystats' || true)" 0
  expect no-fake-charging "$(printf '%s\n' "$code" | command grep -cE 'battery (reset|unplug|set)' || true)" 0
  push_device >/dev/null
  dev start "$ARGS_1" >/dev/null
  expect run-done "$(wait_end)" "state=done restored=prop:ok apps:stopped"
  expect no-reset-call "$(calls_n 'reset|unplug|batterystats')" 0
}
# The arms of each round run A B B A, after SETTLE_S on battery that no arm counts.
each_round_runs_a_b_b_a_after_an_uncounted_settle() {
  push_device >/dev/null
  dev start "${ARGS_1/1 1 634/1 2 634}" >/dev/null
  expect run-done "$(wait_end)" "state=done restored=prop:ok apps:stopped"
  expect order "$(awk -F '\t' 'NR > 1 { printf "%s%s%s ", $1, $2, $3 }' "$RUN_DIR/results.tsv")" \
    "11A 21B 31B 41A 52A 62B 72B 82A "
  local unplugged first
  unplugged="$(awk '$2 == "unplugged" { print $1; exit }' "$RUN_DIR/log")"
  first="$(awk -F '\t' 'NR == 2 { print $6 }' "$RUN_DIR/results.tsv")"
  if [ -z "$unplugged" ] || [ $((first - unplugged)) -lt 120 ]; then
    echo "  settle: the first arm's count began at $first, the cable came out at ${unplugged:-none}"
    return 1
  fi
  expect no-input-while-settling "$(awk '/^input / { exit } /^sleep 5$/ { n++ } END { print n + 0 }' "$FAKE_DIR/calls")" 24
}

# --- The phone rules ---------------------------------------------------------------------------
every_input_follows_a_focus_check_on_an_awake_screen() {
  push_device >/dev/null
  dev start "$ARGS_1" >/dev/null
  wait_end >/dev/null
  # Four arms of a tap and 20 flings.
  expect inputs "$(calls_n '^input ')" 84
  expect unchecked "$(awk '/^input / && !(p1 == "dumpsys window" && p2 == "dumpsys power") { n++ }
    { p2 = p1; p1 = $1 " " $2 } END { print n + 0 }' "$FAKE_DIR/calls")" 0
}
a_run_changes_only_the_recorded_property_and_restores_it_at_the_end() {
  push_device >/dev/null
  dev start "$ARGS_1" >/dev/null
  expect run-done "$(wait_end)" "state=done restored=prop:ok apps:stopped"
  expect prop "$(prop_now)" ""
  # Each row holds the value read back after setting it, "-" for empty.
  expect renderer-column "$(awk -F '\t' 'NR > 1 { printf "%s ", $5 }' "$RUN_DIR/results.tsv")" "coords=1 - - coords=1 "
  expect arm-props "$(command grep -c "^setprop $PROP coords=1\$" "$FAKE_DIR/calls")" 2
  expect setprops "$(calls_n '^setprop ')" 4
  expect other-setprop "$(calls_n "^setprop [^d]|^setprop d[^e]")" 0
  expect no-settings-put "$(calls_n '^settings (put|delete|reset)')" 0
  expect apps-stopped "$(tail -n 2 "$FAKE_DIR/calls" | head -n 1)" "am force-stop dev.framebind.gallery"
}
a_start_refuses_a_set_property_and_two_arms_of_one_value() {
  push_device >/dev/null
  printf '%s=report=1\n' "$PROP" >"$FAKE_DIR/props"
  expect_match leftover "$(dev start "$ARGS_1" 2>&1 || true)" "refused: $PROP holds a value from an earlier session"
  expect leftover-kept "$(prop_now)" report=1
  : >"$FAKE_DIR/props"
  expect_match same-value "$(dev start "${ARGS_1/coords=1/-}" 2>&1 || true)" 'refused: both arms run the same app with the same renderer value'
  expect nothing-changed "$(calls_n '^(setprop|am|input) ')" 0
  expect no-lock "$(names_in "$RUN_DIR")" ""
  # A property that does not take the arm's value stops the run before its count.
  : >"$FAKE_DIR/setprop_noop"
  dev start "$ARGS_1" >/dev/null
  expect not-set "$(wait_end)" "state=stopped reason=prop_not_set round=1/1 step=1/4 arm=A restored=prop:ok apps:stopped"
  expect no-input "$(calls_n '^input ')" 0
}
a_stop_request_restores_the_phone() {
  push_device >/dev/null
  : >"$FAKE_DIR/hold"
  dev start "$ARGS_1" >/dev/null
  wait_file "$FAKE_DIR/held"
  expect prop-during "$(prop_now)" coords=1
  host
  local out
  out="$(cmd_stop & sleep 0.3; rm -f "$FAKE_DIR/hold"; wait)"
  expect_match stopped "$out" 'state=stopped reason=stop_requested round=1/1 step=1/4 arm=A restored=prop:ok apps:stopped'
  expect prop "$(prop_now)" ""
  expect files-left "$(names_in "$RUN_DIR" | tr '\n' ' ')" "log results.tsv saved state "
}
a_signal_restores_and_a_hangup_is_ignored() {
  push_device >/dev/null
  : >"$FAKE_DIR/hold"
  dev start "$ARGS_1" >/dev/null
  wait_file "$FAKE_DIR/held"
  local pid
  pid="$(command cat "$RUN_DIR/pid")"
  # Without its HUP ignored (by nohup and by the script), the worker would end at once, even
  # while it waits for a child.
  kill -HUP "$pid"
  command sleep 0.3
  expect alive-after-hup "$(kill -0 "$pid" 2>/dev/null && echo yes || echo no)" yes
  expect still-running "$(state)" "state=running round=1/1 step=1/4 arm=A"
  kill -TERM "$pid"
  rm -f "$FAKE_DIR/hold"
  expect term "$(wait_end)" "state=stopped reason=signal round=1/1 step=1/4 arm=A restored=prop:ok apps:stopped"
  expect prop "$(prop_now)" ""
}
a_killed_run_is_found_and_restored_by_stop() {
  push_device >/dev/null
  : >"$FAKE_DIR/hold"
  dev start "$ARGS_1" >/dev/null
  wait_file "$FAKE_DIR/held"
  kill -9 "$(command cat "$RUN_DIR/pid")"
  rm -f "$FAKE_DIR/hold"
  expect prop-left "$(prop_now)" coords=1
  host
  expect status-killed "$(status_of cmd_status)" 4
  expect_match status-says "$(cmd_status || true)" 'killed or cut off: the phone is not restored; run stop'
  expect pull-refused "$(status_of cmd_pull "$work/killed.tsv")" 1
  expect_match stop "$(cmd_stop)" 'state=stopped reason=killed restored=prop:ok apps:stopped'
  expect prop "$(prop_now)" ""
  expect lock-gone "$([ -d "$RUN_DIR/lock" ] && echo yes || echo no)" no
  expect status-after "$(status_of cmd_status)" 0
}
# The liveness check counts only another live process: not a dead pid, not its own (a pid the
# system gave again to the status or stop that reads it). Where /proc exists (the phone) it also
# requires a worker of this script: the last process below is alive and is none. A Mac has no /proc,
# so there that part runs on Linux only.
run_alive_counts_only_another_live_process() {
  push_device >/dev/null
  mkdir -p "$RUN_DIR"
  expect own-pid "$(dev_fn "printf '%s\n' \$\$ >\$AB_DIR/pid; if run_alive; then echo alive; else echo not; fi")" not
  (exec -a "framebind-battery-ab.sh worker" sleep 30) &
  local other=$!
  # The name is there once the subshell has become the sleep.
  local i
  for ((i = 0; i < 100; i++)); do
    if [ ! -r "/proc/$other/cmdline" ] || tr '\0' ' ' <"/proc/$other/cmdline" | command grep -q 'worker 30'; then break; fi
    sleep 0.05
  done
  printf '%s\n' "$other" >"$RUN_DIR/pid"
  expect other-live "$(dev_fn "if run_alive; then echo alive; else echo not; fi")" alive
  kill "$other"
  wait "$other" 2>/dev/null || true
  expect dead "$(dev_fn "if run_alive; then echo alive; else echo not; fi")" not
  if [ -r /proc/self/cmdline ]; then
    sleep 30 &
    other=$!
    printf '%s\n' "$other" >"$RUN_DIR/pid"
    expect stranger "$(dev_fn "if run_alive; then echo alive; else echo not; fi")" not
    kill "$other"
    wait "$other" 2>/dev/null || true
  fi
  # On exit the lock goes before the pid file: a status between the two reads "no run", never
  # "killed". The window is too short for a fake to hold, so the order is read in on_exit.
  expect exit-order "$(awk '/^on_exit\(\)/ { f = 1 } f && /rmdir "\$AB_DIR\/lock"/ { print "lock"; } f && /rm -f "\$AB_DIR\/pid"/ { print "pid" } f && /^}/ { exit }' "$DEVICE" | tr '\n' ' ')" "lock pid "
}
# A restore that fails keeps the run's files, the only record of the value to set back.
pull_and_clean_refuse_until_the_property_is_restored() {
  push_device >/dev/null
  fput lost_at 6
  fput lost_kind shade
  fput setprop_fail_from 2
  dev start "$ARGS_1" >/dev/null
  expect failed "$(wait_end)" "state=stopped reason=focus round=1/1 step=1/4 arm=A restored=prop:failed apps:stopped"
  host
  expect status-failed "$(status_of cmd_status)" 5
  expect pull-refused "$(status_of cmd_pull "$work/failed.tsv")" 1
  expect clean-refused "$(status_of cmd_clean)" 1
  expect saved-kept "$(command cat "$RUN_DIR/saved")" "$(printf 'prop=\napps=dev.framebind.gallery dev.framebind.gallery')"
  # With setprop working again, stop restores the property and keeps the stop's reason.
  rm -f "$FAKE_DIR/setprop_fail_from"
  expect_match restored "$(cmd_stop)" 'state=stopped reason=focus round=1/1 step=1/4 arm=A restored=prop:ok apps:stopped'
  expect prop "$(prop_now)" ""
  cmd_pull "$work/failed.tsv" >/dev/null
  expect saved-pulled "$(command cat "$work/failed-saved.txt")" "$(printf 'prop=\napps=dev.framebind.gallery dev.framebind.gallery')"
  expect_match state-pulled "$(command cat "$work/failed-state.txt")" 'restored=prop:ok'
  expect phone-empty "$(names_in "$PHONE_ROOT")" ""
}
a_power_source_low_battery_or_saver_stops_and_restores() {
  local t reason
  # Battery reads: 1 at the start, 2 the unplug check, 3 to 6 the settle, 7 and 8 the arm's
  # start, 9 after ten flings. Saver reads: 1, 2 to 5, 6 and 7, 8.
  for t in replug_at:power low_at:level saver_at:saver; do
    fresh_phone
    push_device >/dev/null
    reason="${t#*:}"
    case "$reason" in
      power) fput replug_at 9 ;;
      level) fput low_at 9 ;;
      saver) fput saver_at 8 ;;
    esac
    dev start "$ARGS_1" >/dev/null
    expect "$reason" "$(wait_end)" "state=stopped reason=$reason round=1/1 step=1/4 arm=A restored=prop:ok apps:stopped"
    expect "$reason-prop" "$(prop_now)" ""
    expect "$reason-inputs" "$(calls_n '^input ')" 11
  done
  fresh_phone
  push_device >/dev/null
  fput replug_at 4
  dev start "$ARGS_1" >/dev/null
  expect while-settling "$(wait_end)" "state=stopped reason=power phase=settle restored=prop:ok apps:stopped"
  fresh_phone
  push_device >/dev/null
  fput unplug_after 1000
  dev start "$ARGS_1" >/dev/null
  expect never-unplugged "$(wait_end)" "state=stopped reason=still_powered phase=unplug restored=prop:ok apps:stopped"
  expect never-unplugged-inputs "$(calls_n '^input ')" 0
}
a_second_start_is_refused_while_a_run_is_active() {
  push_device >/dev/null
  : >"$FAKE_DIR/hold"
  dev start "$ARGS_1" >/dev/null
  wait_file "$FAKE_DIR/held"
  local pid
  pid="$(command cat "$RUN_DIR/pid")"
  expect device-refused "$(status_of dev start "$ARGS_1")" 3
  expect_match device-says "$(dev start "$ARGS_1" 2>&1 || true)" "refused: a run is active \\(pid $pid\\)"
  host
  expect host-run-refused "$(status_of cmd_run gallery/gallery:coords=1 1)" 1
  expect host-push-refused "$(status_of cmd_push)" 1
  expect host-pull-refused "$(status_of cmd_pull "$work/out.tsv")" 1
  expect host-clean-refused "$(status_of cmd_clean)" 1
  expect status-active "$(status_of cmd_status)" 3
  expect same-pid "$(command cat "$RUN_DIR/pid")" "$pid"
  rm -f "$FAKE_DIR/hold"
  expect first-run-ends "$(wait_end)" "state=done restored=prop:ok apps:stopped"
}
start_refuses_low_battery_saver_short_timeout_missing_apps_and_old_results() {
  push_device >/dev/null
  local t
  for t in "level 20" "saver 1" "timeout 599999" "no_charge 1" "brightness_mode 1" "brightness_mode null"; do
    fresh_phone
    push_device >/dev/null
    fput "${t% *}" "${t#* }"
    expect "refused $t" "$(status_of dev start "$ARGS_1")" 3
    expect "unchanged $t" "$(calls_n '^(setprop|am|input) ')" 0
    # The start releases its lock and removes its pid on every refusal.
    expect "released $t" "$(names_in "$RUN_DIR")" ""
  done
  fresh_phone
  push_device >/dev/null
  : >"$FAKE_DIR/getprop_fails"
  expect getprop-fails "$(status_of dev start "$ARGS_1")" 1
  expect getprop-fails-released "$(names_in "$RUN_DIR")" ""
  fresh_phone
  push_device >/dev/null
  fput level 21
  dev start "$ARGS_1" >/dev/null
  expect level-21 "$(wait_end)" "state=done restored=prop:ok apps:stopped"
  expect old-results "$(status_of dev start "$ARGS_1")" 3
  expect old-results-kept "$(names_in "$RUN_DIR" | tr '\n' ' ')" "log results.tsv saved state "
  fresh_phone
  push_device >/dev/null
  echo dev.framebind.gallery >"$FAKE_DIR/missing"
  expect_match missing "$(dev start "$ARGS_1" 2>&1 || true)" 'refused: dev.framebind.gallery is not installed'
}
it_writes_only_under_data_local_tmp_and_pull_and_clean_remove_it() {
  expect dirs "$(command grep -E '^(AB_DIR|SELF_PATH)=' "$DEVICE")" \
    "$(printf 'AB_DIR=/data/local/tmp/framebind-battery-ab\nSELF_PATH=/data/local/tmp/framebind-battery-ab.sh')"
  # Every write target of the device script: its folder, /dev/null or stderr. The patterns
  # match the script's literal "$AB_DIR".
  # shellcheck disable=SC2016
  expect device-targets "$(command grep -vhE '^[[:space:]]*#' "$DEVICE" | command grep -oE '(^| )[0-9]?>>?&?[^ ;)]*' |
    command grep -vE '^ ?[0-9]?>>?("\$AB_DIR/[a-z.]+"|/dev/null|&[12])$' || true)" ""
  # shellcheck disable=SC2016
  expect device-removes "$(command grep -vhE '^[[:space:]]*#' "$DEVICE" | command grep -oE '(^|[^a-z])(rm|rmdir|mkdir|mv) [^;|]*' |
    command grep -vE '"\$AB_DIR' || true)" ""
  expect host-phone-paths "$(command grep -vhE '^[[:space:]]*#' "$HOST" | command grep -oE '/(data|sdcard|storage)[^" ]*' | sort -u | command grep -v '^/data/local/tmp/' || true)" ""
  host
  cmd_run gallery/gallery:coords=1 1 >/dev/null
  wait_end >/dev/null
  expect ui-dump-removed "$([ -e "$RUN_DIR/ui.xml" ] && echo yes || echo no)" no
  cmd_pull "$work/pulled.tsv" >/dev/null
  expect phone-empty "$(names_in "$PHONE_ROOT")" ""
  expect pulled-rows "$(wc -l <"$work/pulled.tsv" | tr -d ' ')" 5
  cmd_push >/dev/null
  cmd_clean >/dev/null
  expect clean-empty "$(names_in "$PHONE_ROOT")" ""
}
it_logs_numbers_and_fixed_words_only() {
  push_device >/dev/null
  fput lost_at 30
  fput lost_kind private
  dev start "$ARGS_1" >/dev/null
  wait_end >/dev/null
  # Each token a fixed word, or a fixed key with a number or fixed word after = or :. The fake
  # `dumpsys power` writes a message on stderr at every call.
  local token='[a-z_]+([=:][A-Za-z0-9_/.:=,-]+)?'
  expect log-lines "$(command grep -cvE "^[0-9]+ $token( $token)*\$" "$RUN_DIR/log" || true)" 0
  expect state-line "$(command grep -cvE "^state=$token( $token)*\$" "$RUN_DIR/state" || true)" 0
  expect log-not-empty "$([ -s "$RUN_DIR/log" ] && echo yes || echo no)" yes
  expect no-window-name "$(command grep -rcE 'PRIVATE|com\.example' "$RUN_DIR" | awk -F: '{ n += $2 } END { print n + 0 }')" 0
}
more_than_one_device_needs_android_serial() {
  host
  push_device >/dev/null
  printf 'SERIAL1\tdevice\nSERIAL2\tdevice\n' >"$FAKE_DIR/devices"
  local c
  for c in cmd_push "cmd_run gallery/compose 1" cmd_status cmd_stop "cmd_pull $work/two.tsv" cmd_clean; do
    : >"$FAKE_DIR/calls"
    # shellcheck disable=SC2086 # the command and its arguments
    expect "$c refused" "$(status_of $c)" 1
    expect "$c sent nothing" "$(calls_n '^adb (shell|push|pull)')" 0
  done
  export ANDROID_SERIAL=SERIAL2
  expect status-with-serial "$(status_of cmd_status)" 0
  unset ANDROID_SERIAL
  printf 'List of devices attached\n' >"$FAKE_DIR/devices"
  expect no-device "$(status_of cmd_status)" 1
}
# The phone's focus check gives compare.sh's answers: its focus_ok (the host side) and the
# command its focus_guard runs on the phone. All three match the window name unanchored after
# "Window{<id> u<n> ".
the_focus_check_matches_compare_sh() {
  push_device >/dev/null
  local win line ours theirs guard
  for win in app dialog launcher shade lock call install playprotect screensaver anr crash prefix private null none; do
    line="$(fsection "$win" "$FAKE_FX/handmade-windows.txt" | sed 's/PKG/dev.framebind.gallery/g')"
    ours="$(dev_fn "focus_is dev.framebind.gallery \"\$(first_line \"\$(printf '%s\n' '$line' | parse_focus_line)\")\" && echo yes || echo no")"
    theirs="$(COMPARE_SOURCE_ONLY=1 source "$here/compare.sh" && if focus_ok dev.framebind.gallery <<<"$line"; then echo yes; else echo no; fi)"
    guard="$(COMPARE_SOURCE_ONLY=1 source "$here/compare.sh" && pkg=dev.framebind.gallery && g="$(focus_guard)" &&
      if printf '%s\n' "$line" | eval "${g#dumpsys window | }"; then echo yes; else echo no; fi)"
    expect "$win focus_ok" "$ours" "$theirs"
    expect "$win focus_guard" "$ours" "$guard"
  done
  expect app-is-yes "$(dev_fn "focus_is dev.framebind.gallery 'mCurrentFocus=Window{a1 u0 dev.framebind.gallery/dev.framebind.gallery.MainActivity}' && echo yes")" yes
}
a_full_ab_run_pulls_and_reports() {
  host
  local out
  # An older copy on the phone: run pushes the current one before it starts.
  printf 'echo stale\n' >"$PHONE_ROOT/framebind-battery-ab.sh"
  out="$(cmd_run gallery/compose 1)"
  expect pushed "$(sed "s#/data/local/tmp/#$PHONE_ROOT/#g" "$DEVICE" | cmp - "$PHONE_ROOT/framebind-battery-ab.sh" >/dev/null && echo same || echo differs)" same
  expect_match started "$out" 'started pid=[0-9]+'
  expect run-done "$(wait_end)" "state=done restored=prop:ok apps:stopped"
  expect arms "$(awk -F '\t' 'NR > 1 { printf "%s%s%s ", $1, $3, $4 }' "$RUN_DIR/results.tsv")" \
    "1Adev.framebind.gallery 2Bdev.framebind.composetwin 3Bdev.framebind.composetwin 4Adev.framebind.gallery "
  # The compose arm taps the twin dump's List control; the gallery arm its own.
  expect compose-tap "$(calls_n '^input tap 188 605$')" 2
  expect gallery-tap "$(calls_n '^input tap 189 594$')" 2
  expect flings "$(calls_n '^input swipe 634 2067 634 689 100$')" 80
  cmd_pull "$work/full.tsv" >/dev/null
  out="$(cmd_report "$work/full.tsv")"
  expect_match report-a "$out" 'arm A dev\.framebind\.gallery renderer=-: mAh [0-9.]+ [0-9.]+ median [0-9.]+ spread [0-9.]+ \(2 valid of 2\)'
  expect_match report-b "$out" 'arm B dev\.framebind\.composetwin renderer=-: '
  expect_match report-row "$out" 'step 2 round 1 arm B: [0-9.]+ mAh, 6[0-9] s, 20 flings, level 77 to 77, [0-9]+ to [0-9]+ mV, thermal 0 to 0; valid'
}

# --- The rest workload ---------------------------------------------------------------------------
# The start line the host sent the phone, without the folder.
start_line() { command grep '^adb shell sh .*framebind-battery-ab.sh start ' "$FAKE_DIR/calls" | sed 's/^.*framebind-battery-ab.sh //'; }
rest_workload_appends_open_s6_to_both_arms() {
  host
  cmd_run gallery:coords=1/gallery 1 --workload rest >/dev/null
  expect start "$(start_line)" "start 1 1 634 2067 689 dev.framebind.gallery 1 1 coords=1,open=s6 dev.framebind.gallery 1 1 open=s6 rest"
  expect run-done "$(wait_end)" "state=done workload=rest restored=prop:ok apps:stopped timeout:ok"
  # Each row holds the value read back after setting it; the rest rows carry the workload's key.
  expect renderer-column "$(awk -F '\t' 'NR > 1 { printf "%s ", $5 }' "$RUN_DIR/results.tsv")" \
    "coords=1,open=s6 open=s6 open=s6 coords=1,open=s6 "
  # A B B A sets the property three times (the second B finds it set) and restores it once.
  expect arm-props "$(calls_n "^setprop $PROP (coords=1,)?open=s6\$")" 3
  # A rest arm needs no List control, so no app is started to find one; its only UI dump is the
  # S6 check, one per arm.
  expect ui-dumps "$(calls_n '^uiautomator ')" 4
  expect_match saved "$(command cat "$RUN_DIR/saved")" 'workload=rest'
  # The report prints each arm's renderer value, open=s6 included.
  cmd_pull "$work/rest.tsv" >/dev/null
  expect_match report "$(cmd_report "$work/rest.tsv")" 'arm A dev\.framebind\.gallery renderer=coords=1,open=s6: '
}
rest_workload_refuses_a_non_gallery_arm() {
  host
  local a
  for a in gallery/compose compose/gallery twin/flutter; do
    expect_match "$a message" "$(main run "$a" 1 --workload rest 2>&1 || true)" 'error: --workload rest needs the gallery on both arms'
    expect "$a status" "$(status_of main run "$a" 1 --workload rest)" 2
  done
  expect nothing-sent "$(calls_n '^adb ')" 0
}
rest_workload_refuses_an_arm_that_holds_open() {
  host
  local a
  for a in gallery:open=s6/gallery gallery/gallery:coords=1,open=s7 gallery:open=/gallery:coords=1; do
    expect_match "$a message" "$(main run "$a" 1 --workload rest 2>&1 || true)" 'error: --workload rest: arm [AB] already holds open='
    expect "$a status" "$(status_of main run "$a" 1 --workload rest)" 2
  done
  expect nothing-sent "$(calls_n '^adb ')" 0
  # A key that only ends in "open" is not the key.
  main run gallery:reopen=1/gallery 1 --workload rest >/dev/null
  expect other-key-start "$(start_line)" "start 1 1 634 2067 689 dev.framebind.gallery 1 1 reopen=1,open=s6 dev.framebind.gallery 1 1 open=s6 rest"
  expect other-key-done "$(wait_end)" "state=done workload=rest restored=prop:ok apps:stopped timeout:ok"
}
rest_workload_refuses_an_over_long_combined_value() {
  host
  local v83="" v84
  while [ ${#v83} -lt 83 ]; do v83+=k; done
  v84="${v83}k"
  # The arm alone fits (84 bytes); with ",open=s6" it is 92 bytes, over MAX_PROP_BYTES (91).
  expect_match too-long "$(main run "gallery:$v84/gallery" 1 --workload rest 2>&1 || true)" 'error: --workload rest: arm A value with open=s6 is 92 bytes; the most is 91'
  expect status "$(status_of main run "gallery:$v84/gallery" 1 --workload rest)" 2
  expect nothing-sent "$(calls_n '^adb ')" 0
  # 83 + 8 is exactly 91 bytes: accepted.
  main run "gallery:$v83/gallery" 1 --workload rest >/dev/null
  expect start "$(start_line)" "start 1 1 634 2067 689 dev.framebind.gallery 1 1 $v83,open=s6 dev.framebind.gallery 1 1 open=s6 rest"
  expect run-done "$(wait_end)" "state=done workload=rest restored=prop:ok apps:stopped timeout:ok"
}
a_rest_arm_sends_no_input_or_flings() {
  push_device >/dev/null
  dev start "$ARGS_REST" >/dev/null
  expect run-done "$(wait_end)" "state=done workload=rest restored=prop:ok apps:stopped timeout:ok"
  expect inputs "$(calls_n '^input ')" 0
  expect ui-dumps "$(calls_n '^uiautomator ')" 4
  expect rows "$(awk -F '\t' 'NR > 1 { printf "%s%s%s:%s ", $1, $2, $3, $8 }' "$RUN_DIR/results.tsv")" "11A:0 21B:0 31B:0 41A:0 "
  # The first charge reading follows about 5 s of the gallery's start-up run and the one UI dump
  # of the arm (the S6 check): no dump inside the measured window.
  expect startup-wait "$(awk '/^am start / { s = 1 } s && /^sleep 5$/ { w = 1 } s && /^uiautomator / { u = 1 }
    s && /^dumpsys battery$/ { print w + 0, u + 0; exit }' "$FAKE_DIR/calls")" "1 1"
  # Each dump follows the wait and a focus check (dumpsys window), as the List page's does.
  expect dump-after-the-wait "$(awk '/^sleep 5$/ { w = 1 } /^uiautomator / { print p, w + 0; w = 0 } { p = $0 }' "$FAKE_DIR/calls" | sort -u)" "dumpsys window 1"
  expect dump-removed "$([ -e "$RUN_DIR/ui.xml" ] && echo yes || echo no)" no
  # From an arm's first thermal reading (its measured window opens) to the next app start, no dump.
  expect no-dump-while-measuring "$(awk '/^am start / { m = 0 } /^dumpsys thermalservice$/ { m = 1 } /^uiautomator / && m { bad++ }
    END { print bad + 0 }' "$FAKE_DIR/calls")" 0
  # Until an arm's end: the focus check, 30 s, the on-battery check, twice a minute.
  expect check-cycle "$(awk '/^date / { next } /^sleep 30$/ { n++; if (p != "dumpsys window") bad++; want = 1; p = $0; next }
    want { if ($0 != "dumpsys battery") bad++; want = 0 } { p = $0 } END { print n + 0, bad + 0 }' "$FAKE_DIR/calls")" "8 0"
  # A rest arm that finds another window at a focus check stops, with no input.
  fresh_phone
  push_device >/dev/null
  fput lost_at 4
  fput lost_kind shade
  dev start "$ARGS_REST" >/dev/null
  expect_match focus-lost "$(wait_end)" 'state=stopped reason=focus round=1/1 step=1/4 arm=A workload=rest restored=prop:ok apps:stopped timeout:ok'
  expect focus-lost-inputs "$(calls_n '^input ')" 0
}
a_rest_run_raises_and_restores_the_screen_timeout() {
  push_device >/dev/null
  fput timeout 600000
  : >"$FAKE_DIR/hold"
  dev start "$ARGS_REST" >/dev/null
  wait_file "$FAKE_DIR/held"
  expect saved "$(command cat "$RUN_DIR/saved")" "$(printf 'prop=\napps=dev.framebind.gallery dev.framebind.gallery\ntimeout=600000\nworkload=rest')"
  expect during "$(fget timeout)" "$REST_TIMEOUT_MS"
  rm -f "$FAKE_DIR/hold"
  expect run-done "$(wait_end)" "state=done workload=rest restored=prop:ok apps:stopped timeout:ok"
  expect after "$(fget timeout)" 600000
  expect puts "$(calls_n '^settings put ')" 2
  expect only-the-timeout "$(calls_n '^settings put ')" "$(calls_n '^settings put system screen_off_timeout ')"
  # A timeout that is long enough is left alone.
  fresh_phone
  push_device >/dev/null
  dev start "$ARGS_REST" >/dev/null
  expect long-run-done "$(wait_end)" "state=done workload=rest restored=prop:ok apps:stopped timeout:ok"
  expect long-puts "$(calls_n '^settings put ')" 0
  expect long-after "$(fget timeout 1800000)" 1800000
}
stop_restores_a_rest_run_screen_timeout() {
  push_device >/dev/null
  fput timeout 600000
  : >"$FAKE_DIR/hold"
  dev start "$ARGS_REST" >/dev/null
  wait_file "$FAKE_DIR/held"
  expect during "$(fget timeout)" "$REST_TIMEOUT_MS"
  host
  local out
  out="$(cmd_stop & sleep 0.3; rm -f "$FAKE_DIR/hold"; wait)"
  expect_match stopped "$out" 'state=stopped reason=stop_requested round=1/1 step=1/4 arm=A workload=rest restored=prop:ok apps:stopped timeout:ok'
  expect timeout "$(fget timeout)" 600000
  expect prop "$(prop_now)" ""
  expect inputs "$(calls_n '^input ')" 0
}
stop_restores_a_killed_rest_run_timeout() {
  push_device >/dev/null
  fput timeout 600000
  : >"$FAKE_DIR/hold"
  dev start "$ARGS_REST" >/dev/null
  wait_file "$FAKE_DIR/held"
  kill -9 "$(command cat "$RUN_DIR/pid")"
  rm -f "$FAKE_DIR/hold"
  expect timeout-left "$(fget timeout)" "$REST_TIMEOUT_MS"
  host
  expect status-killed "$(status_of cmd_status)" 4
  expect_match stop "$(cmd_stop)" 'state=stopped reason=killed restored=prop:ok apps:stopped timeout:ok'
  expect timeout "$(fget timeout)" 600000
  expect prop "$(prop_now)" ""
  expect status-after "$(status_of cmd_status)" 0
}
a_failed_timeout_restore_keeps_the_record() {
  push_device >/dev/null
  fput timeout 600000
  # The first put raises the timeout; the second, the restore, and every later one fail.
  fput settings_put_fail_from 2
  dev start "$ARGS_REST" >/dev/null
  expect failed "$(wait_end)" "state=done workload=rest restored=prop:ok apps:stopped timeout:failed"
  host
  expect status-failed "$(status_of cmd_status)" 5
  expect_match status-says "$(cmd_status || true)" 'the screen timeout was not restored: set screen_off_timeout by hand to the timeout= value in '
  expect pull-refused "$(status_of cmd_pull "$work/timeout.tsv")" 1
  expect clean-refused "$(status_of cmd_clean)" 1
  expect saved-kept "$(command grep -c '^timeout=600000$' "$RUN_DIR/saved")" 1
  rm -f "$FAKE_DIR/settings_put_fail_from"
  expect_match restored "$(cmd_stop)" 'state=done workload=rest restored=prop:ok apps:stopped timeout:ok'
  expect timeout "$(fget timeout)" 600000
  expect status-after "$(status_of cmd_status)" 0
  cmd_pull "$work/timeout.tsv" >/dev/null
  expect phone-empty "$(names_in "$PHONE_ROOT")" ""
}
an_unset_screen_timeout_stops_the_run() {
  push_device >/dev/null
  fput timeout 600000
  fput settings_put_fail_from 1
  dev start "$ARGS_REST" >/dev/null
  expect stopped "$(wait_end)" "state=stopped reason=timeout_not_set phase=start restored=prop:ok apps:stopped timeout:ok"
  expect timeout "$(fget timeout)" 600000
  expect no-app-started "$(calls_n '^am start ')" 0
  expect no-input "$(calls_n '^input ')" 0
}
the_workload_flag_takes_known_names_only() {
  host
  local a
  for a in "--workload" "--workload bogus" "--workload Rest" "--workload Feed" "--workload fling extra"; do
    # shellcheck disable=SC2086 # each case is a list of words
    expect "host '$a'" "$(status_of main run gallery/gallery:coords=1 1 $a)" 2
  done
  expect host-sent-nothing "$(calls_n '^adb ')" 0
  cmd_run gallery/gallery:coords=1 1 --workload fling >/dev/null
  expect run-done "$(wait_end)" "state=done restored=prop:ok apps:stopped"
  expect flings "$(calls_n '^input swipe 634 2067 634 689 100$')" 80
  expect taps "$(calls_n '^input tap 189 594$')" 4
  expect no-settings-put "$(calls_n '^settings (put|delete|reset)')" 0
  expect saved "$(command cat "$RUN_DIR/saved")" "$(printf 'prop=\napps=dev.framebind.gallery dev.framebind.gallery')"
  expect renderer-column "$(awk -F '\t' 'NR > 1 { printf "%s ", $5 }' "$RUN_DIR/results.tsv")" "- coords=1 coords=1 - "
}
the_phone_refuses_an_invalid_rest_start() {
  push_device >/dev/null
  expect accepted "$(status_of dev start "$ARGS_REST")" 0
  wait_end >/dev/null
  fresh_phone
  push_device >/dev/null
  local a
  for a in "start ${ARGS_REST% rest} bogus" "start $ARGS_REST extra" \
    "start ${ARGS_REST/coords=1,open=s6/coords=1}" "start ${ARGS_REST/ open=s6 rest/ - rest}" \
    "start ${ARGS_REST/coords=1,open=s6/open=s6,coords=1}" "start ${ARGS_REST/coords=1,open=s6/open=s6,open=s6}" \
    "start ${ARGS_REST/coords=1,open=s6/open=s7}" \
    "start ${ARGS_REST/dev.framebind.gallery 1 1 open=s6/dev.framebind.composetwin 1 1 open=s6}"; do
    expect "device '$a'" "$(status_of dev "$a")" 2
  done
  expect device-changed-nothing "$(calls_n '^(setprop|am|input|settings) ')" 0
  expect device-no-files "$(names_in "$RUN_DIR")" ""
}
a_rest_arm_ends_when_its_minutes_end() {
  push_device >/dev/null
  # Each charge reading takes 2 s, so a check cycle (30 s of sleep and a reading) is 32 s and
  # does not divide 120 s: an arm that sleeps a whole 30 s at the end runs 130 s.
  fput battery_cost 2
  dev start "${ARGS_REST/1 1 634/2 1 634}" >/dev/null
  expect run-done "$(wait_end)" "state=done workload=rest restored=prop:ok apps:stopped timeout:ok"
  expect_match durations "$(awk -F '\t' 'NR > 1 { printf "%s ", $7 - $6 }' "$RUN_DIR/results.tsv")" '^(12[0-5] ){4}$'
}
a_rest_arm_stops_when_s6_is_not_shown() {
  # The markers: the Home page's title and the Lab page's caption; S6 (the feed with a
  # spinner) shows neither.
  expect home-marker "$(command grep -c 'content-desc="Gallery"' "$FAKE_FXC/ui-dump-home-redesign-gallery.xml")" 1
  expect lab-marker "$(command grep -c 'content-desc="Choose a frame\.' "$FAKE_FX/handmade-ui-dump-lab-gallery.xml")" 1
  expect s6-no-marker "$(command grep -c 'content-desc="Gallery"\|Choose a frame' "$FAKE_FX/handmade-ui-dump-s6-gallery.xml" || true)" 0
  local page
  for page in home-redesign lab; do
    fresh_phone
    push_device >/dev/null
    fput dump_page "$page"
    dev start "$ARGS_REST" >/dev/null
    expect "$page-state" "$(wait_end)" "state=stopped reason=s6_not_shown round=1/1 step=1/4 arm=A workload=rest restored=prop:ok apps:stopped timeout:ok"
    expect "$page-inputs" "$(calls_n '^input ')" 0
    expect "$page-dump-removed" "$([ -e "$RUN_DIR/ui.xml" ] && echo yes || echo no)" no
    # Stopped before the first charge reading: the arm kept no row.
    expect "$page-rows" "$(wc -l <"$RUN_DIR/results.tsv" | tr -d ' ')" 1
    expect "$page-prop" "$(prop_now)" ""
  done
}
both_failed_restores_are_reported_by_status() {
  push_device >/dev/null
  fput timeout 600000
  fput lost_at 4
  fput lost_kind shade
  # The property restore (the second setprop) and the timeout restore (the second put) fail.
  fput setprop_fail_from 2
  fput settings_put_fail_from 2
  dev start "$ARGS_REST" >/dev/null
  expect_match failed "$(wait_end)" 'reason=focus .* restored=prop:failed apps:stopped timeout:failed'
  host
  expect status "$(status_of cmd_status)" 5
  local out
  out="$(cmd_status || true)"
  expect_match prop-message "$out" 'the renderer property was not restored: set debug\.framebind\.renderer by hand'
  expect_match timeout-message "$out" 'the screen timeout was not restored: set screen_off_timeout by hand'
  rm -f "$FAKE_DIR/setprop_fail_from" "$FAKE_DIR/settings_put_fail_from"
  expect_match restored "$(cmd_stop)" 'restored=prop:ok apps:stopped timeout:ok'
  expect status-after "$(status_of cmd_status)" 0
}

# --- The feed workload ---------------------------------------------------------------------------
feed_workload_appends_open_s2_to_both_arms() {
  host
  cmd_run gallery:coords=1/gallery 1 --workload feed >/dev/null
  expect start "$(start_line)" "start 1 1 634 1653 1102 dev.framebind.gallery 1 1 coords=1,open=s2 dev.framebind.gallery 1 1 open=s2 feed"
  expect run-done "$(wait_end)" "state=done workload=feed restored=prop:ok apps:stopped"
  expect renderer-column "$(awk -F '\t' 'NR > 1 { printf "%s ", $5 }' "$RUN_DIR/results.tsv")" \
    "coords=1,open=s2 open=s2 open=s2 coords=1,open=s2 "
  # A B B A sets the property three times (the second B finds it set) and restores it once.
  expect arm-props "$(calls_n "^setprop $PROP (coords=1,)?open=s2\$")" 3
  # The feed needs no List control, so no app is started to find one.
  expect saved "$(command cat "$RUN_DIR/saved")" "$(printf 'prop=\napps=dev.framebind.gallery dev.framebind.gallery\nworkload=feed')"
  expect no-settings-write "$(calls_n '^settings (put|delete|reset)')" 0
  cmd_pull "$work/feed.tsv" >/dev/null
  expect_match report "$(cmd_report "$work/feed.tsv")" 'arm A dev\.framebind\.gallery renderer=coords=1,open=s2: '
}
feed_workload_refuses_a_non_gallery_arm() {
  host
  local a
  for a in gallery/compose compose/gallery twin/flutter; do
    expect_match "$a message" "$(main run "$a" 1 --workload feed 2>&1 || true)" 'error: --workload feed needs the gallery on both arms'
    expect "$a status" "$(status_of main run "$a" 1 --workload feed)" 2
  done
  expect nothing-sent "$(calls_n '^adb ')" 0
}
feed_workload_refuses_an_arm_that_holds_open() {
  host
  local a
  for a in gallery:open=s2/gallery gallery/gallery:coords=1,open=s6 gallery:open=/gallery:coords=1; do
    expect_match "$a message" "$(main run "$a" 1 --workload feed 2>&1 || true)" 'error: --workload feed: arm [AB] already holds open='
    expect "$a status" "$(status_of main run "$a" 1 --workload feed)" 2
  done
  expect nothing-sent "$(calls_n '^adb ')" 0
}
feed_workload_refuses_an_over_long_value() {
  host
  local v83="" v84
  while [ ${#v83} -lt 83 ]; do v83+=k; done
  v84="${v83}k"
  expect_match too-long "$(main run "gallery:$v84/gallery" 1 --workload feed 2>&1 || true)" 'error: --workload feed: arm A value with open=s2 is 92 bytes; the most is 91'
  expect status "$(status_of main run "gallery:$v84/gallery" 1 --workload feed)" 2
  expect nothing-sent "$(calls_n '^adb ')" 0
  # 83 + 8 is exactly 91 bytes: accepted.
  main run "gallery:$v83/gallery" 1 --workload feed >/dev/null
  expect start "$(start_line)" "start 1 1 634 1653 1102 dev.framebind.gallery 1 1 $v83,open=s2 dev.framebind.gallery 1 1 open=s2 feed"
  expect run-done "$(wait_end)" "state=done workload=feed restored=prop:ok apps:stopped"
}
a_feed_arm_flings_and_counts_flings() {
  push_device >/dev/null
  dev start "$ARGS_FEED" >/dev/null
  expect run-done "$(wait_end)" "state=done workload=feed restored=prop:ok apps:stopped"
  # No List tap and no List check: the only dump of an arm is the S2 check.
  expect taps "$(calls_n '^input tap ')" 0
  expect inputs "$(calls_n '^input ')" 80
  expect ui-dumps "$(calls_n '^uiautomator ')" 4
  expect flings "$(awk -F '\t' 'NR > 1 { printf "%s%s%s:%s ", $1, $2, $3, $8 }' "$RUN_DIR/results.tsv")" "11A:20 21B:20 31B:20 41A:20 "
  # Up, then down, and so on from the feed's top: 40 of each, none repeated, an arm starting up.
  expect directions "$(awk '/^input swipe / { d = ($4 > $6) ? "up" : "down"; if (d == "up") u++; else w++; if (d == p) bad++; if (!f) f = d; p = d }
    END { print u + 0, w + 0, bad + 0, f }' "$FAKE_DIR/calls")" "40 40 0 up"
  # The feed's swipe is gentler than the List's (which stays 634 2067 634 689 100): 60% to 40% of
  # the 2756 px height (551 px) over 300 ms, so one fling stays inside the feed.
  expect up-swipe "$(calls_n '^input swipe 634 1653 634 1102 300$')" 40
  expect down-swipe "$(calls_n '^input swipe 634 1102 634 1653 300$')" 40
  expect no-list-swipe "$(calls_n '^input swipe 634 2067 634 689 100$')" 0
  # Every input follows a focus check on an awake screen, as the fling workload's do.
  expect unchecked "$(awk '/^input / && !(p1 == "dumpsys window" && p2 == "dumpsys power") { n++ }
    { p2 = p1; p1 = $1 " " $2 } END { print n + 0 }' "$FAKE_DIR/calls")" 0
  # One dump per arm, after the wait and a focus check, none inside the measured window.
  expect dump-after-the-wait "$(awk '/^sleep 5$/ { w = 1 } /^uiautomator / { print p, w + 0; w = 0 } { p = $0 }' "$FAKE_DIR/calls" | sort -u)" "dumpsys window 1"
  expect no-dump-while-measuring "$(awk '/^am start / { m = 0 } /^dumpsys thermalservice$/ { m = 1 } /^uiautomator / && m { bad++ }
    END { print bad + 0 }' "$FAKE_DIR/calls")" 0
  expect dump-removed "$([ -e "$RUN_DIR/ui.xml" ] && echo yes || echo no)" no
  # Its inputs keep the screen on: the operator's timeout is never changed.
  expect no-settings-write "$(calls_n '^settings (put|delete|reset)')" 0
}
a_feed_arm_stops_unless_s2_shows() {
  # The markers: the feed's first card; the Home page's title and the Lab page's caption are the
  # pages that must not show. A recorded List page dump has neither page marker nor "Card 1": the
  # check must stop on the missing "Card 1" alone.
  expect feed-marker "$(command grep -c 'content-desc="Card 1"' "$FAKE_FX/handmade-ui-dump-s2-gallery.xml")" 1
  expect s2-no-page-marker "$(command grep -c 'content-desc="Gallery"\|Choose a frame' "$FAKE_FX/handmade-ui-dump-s2-gallery.xml" || true)" 0
  expect home-marker "$(command grep -c 'content-desc="Gallery"' "$FAKE_FXC/ui-dump-home-redesign-gallery.xml")" 1
  expect lab-marker "$(command grep -c 'content-desc="Choose a frame\.' "$FAKE_FX/handmade-ui-dump-lab-gallery.xml")" 1
  expect list-no-feed-marker "$(command grep -c 'content-desc="Card 1"' "$FAKE_FXC/ui-dump-list-gallery.xml" || true)" 0
  expect list-no-page-marker "$(command grep -c 'content-desc="Gallery"\|Choose a frame' "$FAKE_FXC/ui-dump-list-gallery.xml" || true)" 0
  # S6 is the same feed with a spinner, so its dump holds "Card 1" and passes this check.
  expect s6-feed-marker "$(command grep -c 'content-desc="Card 1"' "$FAKE_FX/handmade-ui-dump-s6-gallery.xml")" 1
  local page
  for page in home-redesign lab list; do
    fresh_phone
    push_device >/dev/null
    fput dump_page "$page"
    dev start "$ARGS_FEED" >/dev/null
    expect "$page-state" "$(wait_end)" "state=stopped reason=s2_not_shown round=1/1 step=1/4 arm=A workload=feed restored=prop:ok apps:stopped"
    expect "$page-inputs" "$(calls_n '^input ')" 0
    expect "$page-dump-removed" "$([ -e "$RUN_DIR/ui.xml" ] && echo yes || echo no)" no
    # Stopped before the first charge reading: the arm kept no row.
    expect "$page-rows" "$(wc -l <"$RUN_DIR/results.tsv" | tr -d ' ')" 1
    expect "$page-prop" "$(prop_now)" ""
  done
  # The feed's own dump passes, and the run goes on to its end.
  fresh_phone
  push_device >/dev/null
  fput dump_page s2
  dev start "$ARGS_FEED" >/dev/null
  expect feed-state "$(wait_end)" "state=done workload=feed restored=prop:ok apps:stopped"
}
the_phone_refuses_an_invalid_feed_start() {
  push_device >/dev/null
  expect accepted "$(status_of dev start "$ARGS_FEED")" 0
  wait_end >/dev/null
  fresh_phone
  push_device >/dev/null
  local a
  for a in "start ${ARGS_FEED% feed} bogus" "start $ARGS_FEED extra" \
    "start ${ARGS_FEED/coords=1,open=s2/coords=1}" "start ${ARGS_FEED/ open=s2 feed/ - feed}" \
    "start ${ARGS_FEED/coords=1,open=s2/open=s2,coords=1}" "start ${ARGS_FEED/coords=1,open=s2/open=s2,open=s2}" \
    "start ${ARGS_FEED/coords=1,open=s2/open=s7}" "start ${ARGS_FEED/ open=s2 feed/ open=s6 feed}" \
    "start ${ARGS_FEED% feed} rest" "start ${ARGS_REST% rest} feed" \
    "start ${ARGS_FEED/dev.framebind.gallery 1 1 open=s2/dev.framebind.composetwin 1 1 open=s2}"; do
    expect "device '$a'" "$(status_of dev "$a")" 2
  done
  expect device-changed-nothing "$(calls_n '^(setprop|am|input|settings) ')" 0
  expect device-no-files "$(names_in "$RUN_DIR")" ""
}

run_test parses_the_charge_counter_in_microampere_hours
run_test an_arm_is_mah_from_before_minus_after
run_test the_spread_is_the_range_of_repeats_and_a_smaller_difference_is_no_verdict
run_test a_thermal_status_above_zero_before_an_arm_marks_it_invalid
run_test a_counter_that_is_unreadable_or_did_not_fall_marks_the_arm_invalid
run_test a_lost_focus_stops_the_arm_and_is_reported
run_test the_list_page_is_checked_after_the_tap
run_test the_list_marker_finds_a_joined_row_name
run_test unknown_arguments_are_refused
run_test the_device_script_never_resets_batterystats
run_test each_round_runs_a_b_b_a_after_an_uncounted_settle
run_test every_input_follows_a_focus_check_on_an_awake_screen
run_test a_run_changes_only_the_recorded_property_and_restores_it_at_the_end
run_test a_start_refuses_a_set_property_and_two_arms_of_one_value
run_test a_stop_request_restores_the_phone
run_test a_signal_restores_and_a_hangup_is_ignored
run_test a_killed_run_is_found_and_restored_by_stop
run_test run_alive_counts_only_another_live_process
run_test pull_and_clean_refuse_until_the_property_is_restored
run_test a_power_source_low_battery_or_saver_stops_and_restores
run_test a_second_start_is_refused_while_a_run_is_active
run_test start_refuses_low_battery_saver_short_timeout_missing_apps_and_old_results
run_test it_writes_only_under_data_local_tmp_and_pull_and_clean_remove_it
run_test it_logs_numbers_and_fixed_words_only
run_test more_than_one_device_needs_android_serial
run_test the_focus_check_matches_compare_sh
run_test a_full_ab_run_pulls_and_reports
run_test rest_workload_appends_open_s6_to_both_arms
run_test rest_workload_refuses_a_non_gallery_arm
run_test rest_workload_refuses_an_arm_that_holds_open
run_test rest_workload_refuses_an_over_long_combined_value
run_test a_rest_arm_sends_no_input_or_flings
run_test a_rest_run_raises_and_restores_the_screen_timeout
run_test stop_restores_a_rest_run_screen_timeout
run_test stop_restores_a_killed_rest_run_timeout
run_test a_failed_timeout_restore_keeps_the_record
run_test an_unset_screen_timeout_stops_the_run
run_test the_workload_flag_takes_known_names_only
run_test the_phone_refuses_an_invalid_rest_start
run_test a_rest_arm_ends_when_its_minutes_end
run_test a_rest_arm_stops_when_s6_is_not_shown
run_test both_failed_restores_are_reported_by_status
run_test feed_workload_appends_open_s2_to_both_arms
run_test feed_workload_refuses_a_non_gallery_arm
run_test feed_workload_refuses_an_arm_that_holds_open
run_test feed_workload_refuses_an_over_long_value
run_test a_feed_arm_flings_and_counts_flings
run_test a_feed_arm_stops_unless_s2_shows
run_test the_phone_refuses_an_invalid_feed_start
exit "$failed"
