#!/usr/bin/env bash
# Compares the battery use of two apps, or of two renderer settings of the gallery, on a phone with
# the cable out. The arms run in turn, each round A B B A, driven by a script on the phone
# (battery-ab-device.sh). The charge counter before and after each arm gives its mAh.
#
# Usage:
#   scripts/battery-ab.sh push
#       Copy the phone script to /data/local/tmp/framebind-battery-ab.sh. `run` pushes it too.
#   scripts/battery-ab.sh run <arm_a>/<arm_b> <minutes> [--rounds N] [--workload fling|rest|feed]
#       An arm is an app (gallery, compose, twin or flutter). The gallery takes a value of
#       debug.framebind.renderer after a colon: `gallery/compose`, `gallery/gallery:coordinates=1`.
#       Two arms of one app need two values. <minutes> per arm (1 to 30), N rounds (1 to 3,
#       default 1). Start it with the cable in and pull the cable when it returns. The run waits up
#       to 5 minutes for that and 2 minutes more before the first arm.
#       Workloads:
#         fling  a List fling every 3 s (the default)
#         rest   no input, on a resting frame of the gallery (open=s6)
#         feed   a fling every 3 s on the gallery's card feed (open=s2), up and down in turn
#       For rest and feed both arms are the gallery and hold no `open=` key: the run appends its
#       own.
#       The whole value may have 91 bytes.
#   scripts/battery-ab.sh status
#       The run's state. Exit status 3 while it runs, 4 when it was killed before it restored the
#       phone (run stop), 5 when it ended without restoring a setting.
#   scripts/battery-ab.sh stop
#       Stop the run, which restores the phone, or restore the phone after a killed run.
#   scripts/battery-ab.sh pull [<file.tsv>]
#       After the run, with the cable in: copy the results (default
#       benchmarks/results/android/raw/<date>-battery-ab.tsv), the recorded settings
#       (<file>-saved.txt) and the state (<file>-state.txt), then delete the run's files on the
#       phone.
#   scripts/battery-ab.sh clean
#       Delete the run's files on the phone without copying them.
#   scripts/battery-ab.sh report <file.tsv>
#       Each arm's mAh and conditions, the median and spread per arm, and B minus A. A difference
#       within the larger spread is no verdict.
#
# With more than one device attached, ANDROID_SERIAL=<serial> selects the phone. The run writes only
# under /data/local/tmp/. It changes debug.framebind.renderer, which must be empty at the start, and
# for `rest` the screen timeout, and restores both on every exit. It refuses battery saver, a
# battery at 20% or below, automatic brightness and a screen timeout under 10 minutes.
set -euo pipefail

ab_scripts_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
COMPARE_SOURCE_ONLY=1 source "$ab_scripts_dir/compare.sh"

AB_DIR=/data/local/tmp/framebind-battery-ab
AB_SELF=/data/local/tmp/framebind-battery-ab.sh
# Where compare.sh's ui_dump writes, instead of /sdcard.
UI_DUMP_PATH="$AB_DIR/ui.xml"
# battery-ab-device.sh checks the same bounds again.
MAX_MINUTES=30
MAX_ROUNDS=3
MAX_PROP_BYTES=91
# The List fling swipes from 75% to 25% of the height. On the short feed that would run from edge to
# edge and leave most of a slot at rest, so its swipe is shorter and slower (compare.sh's
# FEED_FROM_PERCENT and FEED_TO_PERCENT). Not checked on a device.
RESULTS_HEADER=$'step\tround\tarm\tpackage\trenderer\tstart_s\tend_s\tflings\tcharge_before_uah\tcharge_after_uah\tlevel_before\tlevel_after\tvoltage_before_mv\tvoltage_after_mv\tthermal_before\tthermal_after\tbrightness_mode\tbrightness'

usage() {
  awk 'NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "${BASH_SOURCE[0]}" >&2
  exit 2
}
# A whole number from 1 to $2.
count_in() {
  case "$1" in '' | *[!0-9]* | 0*) return 1 ;; esac
  [ "$1" -le "$2" ]
}
# Turns "<app>[:<renderer value>]" into "<app> <value or ->". Only the gallery reads the property.
parse_arm() {
  local app="${1%%:*}" value=-
  if [ "$app" != "$1" ]; then value="${1#*:}"; fi
  case "$app" in gallery | compose | twin | flutter) ;; *) return 1 ;; esac
  if [ "$value" != - ]; then
    if [ "$app" != gallery ]; then return 1; fi
    case "$value" in '' | *[!a-z0-9=,]*) return 1 ;; esac
    if [ "${#value}" -gt "$MAX_PROP_BYTES" ]; then return 1; fi
  fi
  echo "$app $value"
}
# Whether the phone holds a run's lock, of an active run or of one killed before its restore.
device_locked() {
  local out
  out="$(adb shell "if [ -d $AB_DIR/lock ]; then echo locked; fi")" || return 0
  [ "$(one_line <<<"$out")" = locked ]
}
refuse_if_locked() {
  if device_locked; then
    echo "error: a run is on the phone (scripts/battery-ab.sh status); stop it or wait for its end" >&2
    exit 1
  fi
}
# The run's state line on the phone, empty when there is none.
device_state() {
  local out
  out="$(adb shell "if [ -f $AB_DIR/state ]; then cat $AB_DIR/state; fi")"
  one_line <<<"$out"
}
# AB_DIR/saved is the only record of what to set back, so it stays until everything is restored.
refuse_unless_restored() {
  local state
  state="$(device_state)"
  case "$state" in
    *timeout:failed*) ;;
    '' | *restored=prop:ok*) return 0 ;;
  esac
  echo "error: the renderer property or the screen timeout was not restored ($state); set it back by hand to the prop= and timeout= values of $AB_DIR/saved, then run stop and pull again" >&2
  exit 1
}
# Appends the lab key $4 (open=s6 or open=s2) to arm $1 (from parse_arm), labelled $2, for workload
# $3, and prints the new arm. Fails unless the arm is the gallery, has no open= key and stays within
# MAX_PROP_BYTES.
open_arm() {
  local app="${1% *}" value="${1#* }"
  if [ "$app" != gallery ]; then
    echo "error: --workload $3 needs the gallery on both arms; arm $2 is $app" >&2
    return 1
  fi
  if [ "$value" = - ]; then
    value=$4
  else
    case ",$value" in
      *,open=*)
        echo "error: --workload $3: arm $2 already holds open=; the run adds $4 itself" >&2
        return 1
        ;;
    esac
    value="$value,$4"
  fi
  if [ "${#value}" -gt "$MAX_PROP_BYTES" ]; then
    echo "error: --workload $3: arm $2 value with $4 is ${#value} bytes; the most is $MAX_PROP_BYTES" >&2
    return 1
  fi
  echo "$app $value"
}
# Centre "x y" of app $1's List control on its Home page. Sends no input. Run it in a subshell,
# which keeps its exit trap and compare.sh's `exit` on a lost focus inside.
resolve_list() {
  local i out
  use_app "$1"
  trap 'adb shell am force-stop "$pkg" >/dev/null 2>&1 || true' EXIT
  adb shell am force-stop "$pkg"
  adb shell am start -W -n "$pkg/$(app_activity "$1")" >/dev/null
  for ((i = 0; i < 10; i++)); do
    out="$(adb shell dumpsys window)"
    if focus_ok "$pkg" <<<"$out"; then break; fi
    sleep 1
  done
  find_label List
}
push_script() {
  adb push "$ab_scripts_dir/battery-ab-device.sh" "$AB_SELF" >/dev/null
}

cmd_push() {
  if [ $# -ne 0 ]; then usage; fi
  check_device
  refuse_if_locked
  push_script
  echo "pushed $AB_SELF"
}
cmd_run() {
  local arms="" minutes="" rounds=1 workload=fling a b size w h xy_a xy_b out key y_from y_to
  while [ $# -gt 0 ]; do
    case "$1" in
      --rounds) [ $# -ge 2 ] || usage; rounds="$2"; shift 2 ;;
      --workload) [ $# -ge 2 ] || usage; workload="$2"; shift 2 ;;
      -*) usage ;;
      *)
        if [ -z "$arms" ]; then arms="$1"; elif [ -z "$minutes" ]; then minutes="$1"; else usage; fi
        shift
        ;;
    esac
  done
  count_in "$minutes" "$MAX_MINUTES" || usage
  count_in "$rounds" "$MAX_ROUNDS" || usage
  case "$workload" in fling | rest | feed) ;; *) usage ;; esac
  case "$arms" in */*/* | */ | /*) usage ;; */*) ;; *) usage ;; esac
  a="$(parse_arm "${arms%/*}")" || usage
  b="$(parse_arm "${arms#*/}")" || usage
  if [ "$a" = "$b" ]; then usage; fi
  case "$workload" in
    rest | feed)
      key=open=s6
      if [ "$workload" = feed ]; then key=open=s2; fi
      a="$(open_arm "$a" A "$workload" "$key")" || exit 2
      b="$(open_arm "$b" B "$workload" "$key")" || exit 2
      ;;
  esac
  check_device
  refuse_if_locked
  # Pushed on every run, so the phone never runs an older copy.
  push_script
  out="$(adb shell wm size)"
  size="$(parse_size <<<"$out")"
  if [ -z "$size" ]; then echo "error: could not read the screen size (wm size)" >&2; exit 1; fi
  read -r w h <<<"$size"
  adb shell mkdir -p "$AB_DIR"
  if [ "$workload" != fling ]; then
    # A rest or feed arm taps nothing, but the phone script wants numbers.
    xy_a="1 1" xy_b="1 1"
  else
    xy_a="$(resolve_list "${a% *}")" || exit 1
    xy_b="$(resolve_list "${b% *}")" || exit 1
  fi
  y_from=$((h * 3 / 4)) y_to=$((h / 4))
  if [ "$workload" = feed ]; then
    y_from=$((h * FEED_FROM_PERCENT / 100)) y_to=$((h * FEED_TO_PERCENT / 100))
  fi
  adb shell sh "$AB_SELF" start "$minutes" "$rounds" "$((w / 2))" "$y_from" "$y_to" \
    "$(app_pkg "${a% *}")" "$xy_a" "${a#* }" "$(app_pkg "${b% *}")" "$xy_b" "${b#* }" "$workload"
  if [ "$workload" = rest ]; then workload="rest (no input)"; fi
  echo "Pull the cable now: the run waits up to 5 minutes for it, 2 minutes more, then runs $((rounds * 4)) arms of $minutes minutes, workload $workload."
  echo "Plug it back in after the end; then scripts/battery-ab.sh status, pull and report."
}
cmd_status() {
  if [ $# -ne 0 ]; then usage; fi
  check_device
  adb shell sh "$AB_SELF" status
}
cmd_stop() {
  if [ $# -ne 0 ]; then usage; fi
  check_device
  adb shell sh "$AB_SELF" stop
}
cmd_clean() {
  if [ $# -ne 0 ]; then usage; fi
  check_device
  refuse_if_locked
  refuse_unless_restored
  adb shell rm -rf "$AB_DIR" "$AB_SELF"
  echo "removed $AB_DIR and $AB_SELF"
}
cmd_pull() {
  local out_file base
  if [ $# -gt 1 ]; then usage; fi
  out_file="${1:-$framebind_dir/benchmarks/results/android/raw/$(date +%Y-%m-%d)-battery-ab.tsv}"
  base="${out_file%.tsv}"
  check_device
  refuse_if_locked
  refuse_unless_restored
  for f in "$out_file" "$base-saved.txt" "$base-state.txt"; do
    if [ -e "$f" ]; then echo "error: $f exists; name another file" >&2; exit 1; fi
  done
  mkdir -p "$(dirname "$out_file")"
  adb pull "$AB_DIR/results.tsv" "$out_file" >/dev/null
  if [ "$(head -n 1 "$out_file")" != "$RESULTS_HEADER" ]; then
    echo "error: $out_file is not a results file; the phone's files are kept" >&2
    exit 1
  fi
  adb pull "$AB_DIR/saved" "$base-saved.txt" >/dev/null
  adb pull "$AB_DIR/state" "$base-state.txt" >/dev/null
  cat "$base-state.txt"
  adb shell rm -rf "$AB_DIR" "$AB_SELF"
  echo "results: $out_file (with -saved.txt and -state.txt); removed $AB_DIR and $AB_SELF from the phone"
}
# The report of results file $1. A row is invalid when its charge counter is unreadable or did not
# fall, its thermal status before it was above 0 or unknown, its brightness mode was automatic or
# unknown, or its brightness differed from the first valid row's.
cmd_report() {
  if [ $# -ne 1 ] || [ ! -f "$1" ]; then usage; fi
  awk -F '\t' -v header="$RESULTS_HEADER" '
    function median(a, k,   s, i, j, t) {
      for (i = 1; i <= k; i++) s[i] = v[a, i]
      for (i = 2; i <= k; i++) for (j = i; j > 1 && s[j - 1] > s[j]; j--) { t = s[j]; s[j] = s[j - 1]; s[j - 1] = t }
      lo = s[1]; hi = s[k]
      return (k % 2) ? s[(k + 1) / 2] : (s[k / 2] + s[k / 2 + 1]) / 2
    }
    function digits(x) { return x ~ /^[0-9]+$/ }
    NR == 1 { if ($0 != header) { print "error: not a battery-ab results file" > "/dev/stderr"; bad = 1; exit 1 } next }
    NF != 18 { print "error: line " NR " has " NF " fields" > "/dev/stderr"; bad = 1; exit 1 }
    { rows++; for (i = 1; i <= 18; i++) f[rows, i] = $i }
    END {
      if (bad) exit 1
      for (r = 1; r <= rows; r++) {
        arm = f[r, 3]
        if (!(arm in app)) { app[arm] = f[r, 4]; rend[arm] = f[r, 5] }
        runs[arm]++
        why = ""
        if (!digits(f[r, 9]) || !digits(f[r, 10])) why = "charge_unreadable"
        else if (f[r, 15] == "-") why = "thermal_unknown"
        else if (f[r, 15] + 0 > 0) why = "thermal"
        else if (f[r, 10] + 0 > f[r, 9] + 0) why = "charge_rose"
        else if (f[r, 10] + 0 == f[r, 9] + 0) why = "charge_unchanged"
        else if (f[r, 17] == "-") why = "brightness_mode_unknown"
        else if (f[r, 17] != "0") why = "auto_brightness"
        else if (base_bright != "" && f[r, 18] != base_bright) why = "brightness_changed"
        if (why == "" && base_bright == "") base_bright = f[r, 18]
        mah = digits(f[r, 9]) && digits(f[r, 10]) ? sprintf("%.1f mAh", (f[r, 9] - f[r, 10]) / 1000) : "-- mAh"
        printf "step %s round %s arm %s: %s, %d s, %s flings, level %s to %s, %s to %s mV, thermal %s to %s; %s\n",
          f[r, 1], f[r, 2], arm, mah, f[r, 7] - f[r, 6], f[r, 8], f[r, 11], f[r, 12], f[r, 13], f[r, 14],
          f[r, 15], f[r, 16], (why == "" ? "valid" : "invalid: " why)
        if (why != "") continue
        n[arm]++
        v[arm, n[arm]] = (f[r, 9] - f[r, 10]) / 1000
      }
      for (k = 1; k <= 2; k++) {
        arm = (k == 1) ? "A" : "B"
        if (!(arm in app)) { printf "arm %s: no rows\n", arm; continue }
        list = ""
        for (i = 1; i <= n[arm]; i++) list = list sprintf(" %.1f", v[arm, i])
        if (n[arm] > 0) { med[arm] = median(arm, n[arm]); spread[arm] = hi - lo }
        printf "arm %s %s renderer=%s: mAh%s median %s spread %s (%d valid of %d)\n", arm, app[arm], rend[arm],
          list, (n[arm] ? sprintf("%.1f", med[arm]) : "--"), (n[arm] ? sprintf("%.1f", spread[arm]) : "--"), n[arm], runs[arm]
      }
      if (n["A"] < 2 || n["B"] < 2) { print "verdict: no verdict (fewer than two valid repeats of an arm)"; exit 0 }
      d = med["B"] - med["A"]
      s = (spread["A"] > spread["B"]) ? spread["A"] : spread["B"]
      verdict = "no verdict (the difference is within the spread)"
      if (d > s) verdict = "B higher"
      if (-d > s) verdict = "B lower"
      printf "B minus A: %.1f mAh; verdict: %s\n", d, verdict
    }' "$1"
}

main() {
  local cmd="${1:-}"
  if [ -z "$cmd" ]; then usage; fi
  shift
  case "$cmd" in
    push) cmd_push "$@" ;;
    run) cmd_run "$@" ;;
    status) cmd_status "$@" ;;
    stop) cmd_stop "$@" ;;
    pull) cmd_pull "$@" ;;
    clean) cmd_clean "$@" ;;
    report) cmd_report "$@" ;;
    *) usage ;;
  esac
}

# `exit 0` runs only when the script is not sourced and `return` fails.
# shellcheck disable=SC2317
if [ "${BATTERY_AB_SOURCE_ONLY:-}" = "1" ]; then return 0 2>/dev/null || exit 0; fi
main "$@"
