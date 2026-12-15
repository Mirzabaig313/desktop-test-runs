#!/usr/bin/env bash
# A battery A/B on battery power (design docs/specs/2026-11-22-renderer-efficiency-design.md,
# section 9.4): two arms run in turn, each round A B B A, on a phone with the cable out, driven
# by a script on the phone (scripts/battery-ab-device.sh), and the charge counter read before
# and after each arm gives its mAh.
#
# Usage:
#   scripts/battery-ab.sh push
#       Copy the phone script to /data/local/tmp/framebind-battery-ab.sh. `run` pushes it too.
#   scripts/battery-ab.sh run <arm_a>/<arm_b> <minutes> [--rounds N] [--workload fling|rest|feed]
#       An arm is an app (gallery, compose, twin or flutter), and for the gallery an optional
#       value of debug.framebind.renderer after a colon: `gallery/compose` (two APKs) or
#       `gallery/gallery:coordinates=1` (one APK, a stage switched). Two arms of one app need two
#       renderer values. <minutes> per arm (1 to 30), N rounds of A B B A (1 to 3, default 1).
#       With the cable in, it pushes the phone script (so the phone runs this version), finds
#       each app's List control, then starts the run on the phone and returns: pull the cable
#       then. The run waits up to 5 minutes for it and 2 minutes more before the first arm.
#       The workload is what an arm does for its minutes. `fling` (the default): a List fling
#       every 3 s. `rest`: no input at all; each arm sits on the gallery's S6 resting frame,
#       for a battery A/B of a resting frame (renderer stage 3's gate E). Both arms must be the
#       gallery (`gallery` or `gallery:<keys>`) and neither may hold an `open=` key: the run
#       appends `open=s6` to each arm's value, which opens the gallery on that frame, and the
#       combined value must stay within 91 bytes. With no input the screen would time out, so
#       the phone script raises the screen timeout for the whole run (the unplug wait, the
#       settle and every arm) and restores the operator's value on every exit, as it does the
#       renderer property; no List control is looked for. The rows' renderer column shows
#       `open=s6`; the saved values (`pull`) and the state lines of the arms say `workload=rest`.
#       `feed`: a fling every 3 s on the gallery's S2 card feed, up then down so the feed stays
#       in range, with no List tap. The swipe's length and speed (60% to 40% of the height over
#       300 ms, against the List's 75% to 25% over 100 ms) are chosen so that one fling stays
#       inside the feed instead of crossing it edge to edge; the host fling curve is not modelled
#       here, so the first feed run on the phone checks it (the `frames=` lines per slot, or a
#       dump of the scroll position after a fling). The rules for the arms are `rest`'s with
#       `open=s2`, which opens the gallery on the feed at its top (an arm that shows the Home or
#       Lab page, or no "Card 1", stops the run with `s2_not_shown`). The inputs keep the screen
#       on, so the screen timeout is left as it is (at least 10 minutes); the rows' renderer
#       column shows `open=s2`, and the saved values and the state lines say `workload=feed`.
#   scripts/battery-ab.sh status
#       The run's state on the phone. Exit status 3 while it runs; 4 when it was killed before
#       it restored the phone (run stop); 5 when it ended without restoring the property (or,
#       for `rest`, the screen timeout).
#   scripts/battery-ab.sh stop
#       Stops the run; it restores the phone. A killed run is restored here.
#   scripts/battery-ab.sh pull [<file.tsv>]
#       With the cable back in, no run active and the property (and a `rest` run's screen
#       timeout) restored: copy the results
#       (default benchmarks/results/android/raw/<date>-battery-ab.tsv), the recorded values
#       (<file>-saved.txt) and the state (<file>-state.txt), then delete everything the run
#       wrote on the phone.
#   scripts/battery-ab.sh clean
#       Delete the run's files on the phone without copying them (refused while the property
#       or the screen timeout is not restored).
#   scripts/battery-ab.sh report <file.tsv>
#       Each arm's mAh, duration, flings, battery level and voltage and thermal status; the
#       median and spread of mAh per arm; B minus A with its verdict: a difference within the
#       larger spread is no verdict.
#
# Phone safety: every command that reaches the phone stops when more than one device is
# attached unless ANDROID_SERIAL is set. It writes only under /data/local/tmp/ (the script, and
# the folder framebind-battery-ab/ with the results, the state, the recorded values, a log of
# numbers and fixed words, and the UI dumps, deleted at once). The setting the run changes is
# debug.framebind.renderer, which must be empty at the start and is restored on every exit; a
# `rest` run also raises the screen timeout (system screen_off_timeout), recorded at the start
# and restored on every exit the same way. It never resets the phone's battery statistics and
# never fakes the charging state. Brightness and the installed APKs are the operator's, as is
# the screen timeout of a `fling` or `feed` run: the run reads them and refuses automatic
# brightness and a screen timeout under 10 minutes. Battery saver off and the battery above 20%,
# as compare.sh: checked before the run, at each arm and every 10 flings (every 30 s for `rest`).
set -euo pipefail

ab_scripts_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# compare.sh's device check, focus check, UI dump, size parser and app names are reused.
COMPARE_SOURCE_ONLY=1 source "$ab_scripts_dir/compare.sh"

AB_DIR=/data/local/tmp/framebind-battery-ab
AB_SELF=/data/local/tmp/framebind-battery-ab.sh
# compare.sh's ui_dump writes here instead of /sdcard, and deletes it at once.
UI_DUMP_PATH="$AB_DIR/ui.xml"
# The bounds the phone script checks again (battery-ab-device.sh: MAX_MINUTES, MAX_ROUNDS,
# MAX_PROP_BYTES, RESULTS_HEADER).
MAX_MINUTES=30
MAX_ROUNDS=3
MAX_PROP_BYTES=91
# The List fling's swipe runs from 75% to 25% of the screen height. The feed has about 4.9k px of
# range, and a swipe that long and that fast (about 13.8k px/s at 100 ms on the Poco) throws it
# edge to edge, so a feed slot would be 0.4 s of motion and 2 s at rest. The feed's swipe is
# shorter and slower, 60% to 40% over FEED_SWIPE_MS (battery-ab-device.sh), about 550 px at about
# 1.8k px/s, chosen so that one fling stays inside the feed; the first run on the phone checks it.
# FEED_FROM_PERCENT and FEED_TO_PERCENT (60 and 40) are compare.sh's, which page:feed uses too.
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
# One arm "<app>[:<renderer value>]" to "<app> <value or ->"; fails on anything else. Only the
# gallery reads the renderer property.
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
# Whether the phone holds a run's lock (active, or killed before its restore).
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
# The run's state line on the phone (empty when there is none).
device_state() {
  local out
  out="$(adb shell "if [ -f $AB_DIR/state ]; then cat $AB_DIR/state; fi")"
  one_line <<<"$out"
}
# Refuses to delete the run's files while its state says the property or a rest run's screen
# timeout was not restored: the recorded values in AB_DIR/saved are then the only record of what
# to set back.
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
# Arm $1 ("<app> <value or ->", from parse_arm) of label $2 for workload $3 (rest or feed), which
# opens the gallery on a frame with the lab key $4 (open=s6 or open=s2): the gallery only, with
# no open= key of its own, and $4 as the last key of its value, within MAX_PROP_BYTES. Prints the
# new arm; on a refusal prints the reason on stderr and fails.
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
# Centre "x y" of app $1's List control on its Home page: started, focused, one UI dump (under
# AB_DIR, deleted at once), stopped again however this ends. No input is sent. Run it in a
# subshell (`$(resolve_list app)`): its exit trap and compare.sh's `exit` on a lost focus stay
# there.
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
    # A rest or feed arm taps nothing, so it needs no List control; the phone script wants numbers.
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
# The report of results file $1. A row is invalid when its charge counter is unreadable or did
# not fall, its thermal status before it was above 0 or unknown, its brightness mode was
# automatic or unknown, or its brightness differed from the first valid row's.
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

# A false positive on `exit 0`: it runs when the script is not sourced and `return` fails.
# shellcheck disable=SC2317
if [ "${BATTERY_AB_SOURCE_ONLY:-}" = "1" ]; then return 0 2>/dev/null || exit 0; fi
main "$@"
