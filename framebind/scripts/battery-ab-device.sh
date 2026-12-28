#!/system/bin/sh
# The phone half of scripts/battery-ab.sh, which pushes it to
# /data/local/tmp/framebind-battery-ab.sh and calls it through `adb shell sh <that path> ...`.
#
#   start <minutes> <rounds> <x> <y_from> <y_to> <pkg_a> <tap_ax> <tap_ay> <prop_a> <pkg_b>
#         <tap_bx> <tap_by> <prop_b> [<workload: fling, rest or feed>]
#       Checks the conditions, records the settings and starts the run in the background, so the
#       cable can be pulled. A <prop_*> of "-" is an empty renderer property.
#   status
#       Exit status 0: no run, the phone restored; 3: a run is active; 4: a run was killed before
#       its restore (run stop); 5: the run ended but a setting was not restored (its value is in
#       framebind-battery-ab/saved).
#   stop
#       Asks the run to stop and waits for it. Restores the phone itself after a killed run.
#
# It runs under mksh with toybox, so it uses POSIX sh only: no `local`, no arrays, no here-strings,
# no awk. It writes only under /data/local/tmp/framebind-battery-ab/.
#
# Every exit restores the renderer property and, for `rest`, the screen timeout, and stops the apps.
# Hangup is ignored, so the run outlives the adb shell. Before every input it checks that the screen
# is awake and the app has the focus. The log holds fixed words and numbers only: standard error
# goes to /dev/null, so no window name or screen content is written down.

# mksh has pipefail, which POSIX sh does not define.
# shellcheck disable=SC3040
set -euo pipefail

AB_DIR=/data/local/tmp/framebind-battery-ab
SELF_PATH=/data/local/tmp/framebind-battery-ab.sh
PROP=debug.framebind.renderer
# The most the app's lab parser reads.
MAX_PROP_BYTES=91
FLING_EVERY_S=3
# In ms. The feed is short, so its swipe is slower than the List's.
FLING_SWIPE_MS=100
FEED_SWIPE_MS=300
CHECK_EVERY_FLINGS=10
MIN_LEVEL_PERCENT=20
MIN_SCREEN_TIMEOUT_MS=600000
# A rest run sends no input, so the screen timeout must cover all of it, with this margin for the
# apps' starts and the checks.
SCREEN_TIMEOUT_MARGIN_S=600
# The gallery's first frames, before the first charge reading of a rest or feed arm.
REST_STARTUP_S=5
REST_CHECK_EVERY_S=30
GALLERY_PKG=dev.framebind.gallery
UNPLUG_WAIT_S=300
# The voltage and the charge counter take time to follow once the cable is out. Estimate.
SETTLE_S=120
FOCUS_WAIT_S=10
# Longer than REST_CHECK_EVERY_S, after which a rest arm reads the stop request.
STOP_WAIT_S=60
MAX_MINUTES=30
MAX_ROUNDS=3
# A label of the List page and not of the Home page. A row's name may go on after a comma ("Row 1,
# Item 1 of 10,000, 09:41"), and "Row 10" must not match.
LIST_MARKER='="Row 1[",]'
# The title of the gallery's Home page and the start of the Lab page's caption.
HOME_MARKER='content-desc="Gallery"'
LAB_MARKER='content-desc="Choose a frame\.'
# The first card of the feed. The closing quote keeps "Card 10" from matching.
FEED_MARKER='content-desc="Card 1"'
RESULTS_HEADER='step\tround\tarm\tpackage\trenderer\tstart_s\tend_s\tflings\tcharge_before_uah\tcharge_after_uah\tlevel_before\tlevel_after\tvoltage_before_mv\tvoltage_after_mv\tthermal_before\tthermal_after\tbrightness_mode\tbrightness'
NL='
'

# The parsers read their whole input: an early exit would trip pipefail.
first_line() { printf '%s' "${1%%"$NL"*}"; }
parse_charge_uah() { tr -d '\r' | sed -n 's/^ *Charge counter: *\([0-9][0-9]*\) *$/\1/p'; }
parse_level() { tr -d '\r' | sed -n 's/^ *level: *\([0-9][0-9]*\) *$/\1/p'; }
parse_voltage_mv() { tr -d '\r' | sed -n 's/^ *voltage: *\([0-9][0-9]*\) *$/\1/p'; }
# One "1" per power source that is on.
parse_powered() { tr -d '\r' | sed -nE 's/^ *(AC|USB|Wireless|Dock) powered: true *$/1/p'; }
parse_thermal() { tr -d '\r' | sed -n 's/^Thermal Status: *\([0-9][0-9]*\).*/\1/p'; }
parse_wakefulness() { tr -d '\r' | sed -n 's/.*mWakefulness=\([A-Za-z][A-Za-z]*\).*/\1/p'; }
parse_focus_line() { tr -d '\r' | sed -n 's/^ *\(mCurrentFocus=.*\)$/\1/p'; }
# Whether focus line $2 is package $1's activity or its own dialog, as compare.sh's focus_guard.
focus_is() {
  FOCUS_RE="$(printf '%s' "$1" | sed 's/\./\\./g')"
  grep -qE "Window[{][0-9a-f]+ u[0-9]+ $FOCUS_RE(/[^ }]+)?[}]" <<FOCUS
$2
FOCUS
}
# A setting read as a number, or "-" for anything else.
as_number() {
  case "$1" in
    '' | *[!0-9.]*) printf '%s' - ;;
    *) printf '%s' "$1" ;;
  esac
}

# The host checked the arguments too, but the phone script can be called without it.
is_count() {
  case "$1" in '' | *[!0-9]* | 0*) return 1 ;; *) return 0 ;; esac
}
in_range() { is_count "$1" && [ "$1" -le "$2" ]; }
known_package() {
  case "$1" in
    dev.framebind.gallery | dev.framebind.composetwin | dev.framebind.nativetwin | dev.framebind.fluttertwin) return 0 ;;
    *) return 1 ;;
  esac
}
# "-", or a value of [a-z0-9=,] up to MAX_PROP_BYTES, for the gallery only.
prop_ok() {
  if [ "$1" = - ]; then return 0; fi
  if [ "$2" != dev.framebind.gallery ]; then return 1; fi
  case "$1" in '' | *[!a-z0-9=,]*) return 1 ;; esac
  [ "${#1}" -le "$MAX_PROP_BYTES" ]
}
wanted_prop() {
  if [ "$1" = - ]; then printf ''; else printf '%s' "$1"; fi
}
# Whether renderer value $1 ends in the lab key $2 and holds no other open= key.
open_prop_ok() {
  case ",$1," in
    *,open=*,open=*) return 1 ;;
  esac
  case "$1" in
    "$2" | *,"$2") return 0 ;;
    *) return 1 ;;
  esac
}
usage() {
  echo "usage: framebind-battery-ab.sh start <minutes> <rounds> <x> <y_from> <y_to> <pkg_a> <tap_ax> <tap_ay> <prop_a> <pkg_b> <tap_bx> <tap_by> <prop_b> [fling|rest|feed] | status | stop" >&2
  exit 2
}
# Both arms must be the gallery, with the lab key $1 last in their value.
require_open_arms() {
  [ "$PKG_A" = "$GALLERY_PKG" ] && [ "$PKG_B" = "$GALLERY_PKG" ] || usage
  open_prop_ok "$PROP_A" "$1" || usage
  open_prop_ok "$PROP_B" "$1" || usage
}
# Sets WORKLOAD and WORKLOAD_DESC, the words a rest or feed run adds to its state lines.
parse_workload() {
  WORKLOAD=fling
  WORKLOAD_DESC=""
  if [ $# -eq 5 ]; then WORKLOAD=$5; fi
  case "$WORKLOAD" in
    fling) ;;
    rest)
      require_open_arms open=s6
      WORKLOAD_DESC=" workload=rest"
      ;;
    feed)
      require_open_arms open=s2
      WORKLOAD_DESC=" workload=feed"
      ;;
    *) usage ;;
  esac
}
parse_args() {
  if [ $# -ne 13 ] && [ $# -ne 14 ]; then usage; fi
  MINUTES=$1 ROUNDS=$2 FX=$3 FY0=$4 FY1=$5
  PKG_A=$6 TAP_AX=$7 TAP_AY=$8 PROP_A=$9
  shift 9
  PKG_B=$1 TAP_BX=$2 TAP_BY=$3 PROP_B=$4
  in_range "$MINUTES" "$MAX_MINUTES" || usage
  in_range "$ROUNDS" "$MAX_ROUNDS" || usage
  for n in "$FX" "$FY0" "$FY1" "$TAP_AX" "$TAP_AY" "$TAP_BX" "$TAP_BY"; do
    in_range "$n" 100000 || usage
  done
  known_package "$PKG_A" || usage
  known_package "$PKG_B" || usage
  prop_ok "$PROP_A" "$PKG_A" || usage
  prop_ok "$PROP_B" "$PKG_B" || usage
  parse_workload "$@"
}

say() { printf '%s %s\n' "$(date +%s)" "$*" >>"$AB_DIR/log"; }
write_state() {
  printf '%s\n' "$1" >"$AB_DIR/state.tmp"
  mv "$AB_DIR/state.tmp" "$AB_DIR/state"
}
# A value recorded at the start ("name=value" lines in AB_DIR/saved).
saved() { first_line "$(sed -n "s/^$1=//p" "$AB_DIR/saved")"; }
# Whether AB_DIR/pid is a live worker of this script and not this process or, where /proc shows it,
# a reused pid.
run_alive() {
  [ -s "$AB_DIR/pid" ] || return 1
  RUN_PID="$(first_line "$(cat "$AB_DIR/pid")")"
  is_count "$RUN_PID" || return 1
  [ "$RUN_PID" != "$$" ] || return 1
  kill -0 "$RUN_PID" 2>/dev/null || return 1
  if [ -r "/proc/$RUN_PID/cmdline" ]; then
    case "$(tr '\0' ' ' <"/proc/$RUN_PID/cmdline")" in *framebind-battery-ab.sh\ worker*) ;; *) return 1 ;; esac
  fi
  return 0
}

read_battery() {
  BATTERY_OUT="$(dumpsys battery)"
  CHARGE="$(first_line "$(printf '%s\n' "$BATTERY_OUT" | parse_charge_uah)")"
  LEVEL="$(first_line "$(printf '%s\n' "$BATTERY_OUT" | parse_level)")"
  VOLTAGE="$(first_line "$(printf '%s\n' "$BATTERY_OUT" | parse_voltage_mv)")"
  if [ -z "$VOLTAGE" ]; then VOLTAGE=-; fi
  POWERED="$(printf '%s\n' "$BATTERY_OUT" | parse_powered)"
}
read_thermal() {
  THERMAL="$(first_line "$(dumpsys thermalservice | parse_thermal)")"
  if [ -z "$THERMAL" ]; then THERMAL=-; fi
}
setting() { first_line "$(settings get "$1" "$2" | tr -d '\r')"; }
# Prints the reason when the battery level or battery saver forbids a run.
level_or_saver() {
  if [ -z "$LEVEL" ]; then echo battery_unreadable; return 0; fi
  if [ "$LEVEL" -le "$MIN_LEVEL_PERCENT" ]; then echo level; return 0; fi
  if [ "$(setting global low_power)" != 0 ]; then echo saver; return 0; fi
}

STOP_REASON=error
ARM_DESC="phase=start"
WORKLOAD=fling
WORKLOAD_DESC=""
stop_run() {
  STOP_REASON=$1
  say "stopped reason=$1 $ARM_DESC"
  exit 4
}
stop_if_requested() {
  if [ -e "$AB_DIR/stop" ]; then stop_run stop_requested; fi
}
# Stops the run on battery saver, a low battery or a connected power source.
check_on_battery() {
  read_battery
  WHY="$(level_or_saver)"
  if [ -n "$WHY" ]; then stop_run "$WHY"; fi
  if [ -n "$POWERED" ]; then stop_run power; fi
}
# Stops the run unless the screen is awake and package $1 has the focus. The name of another window
# is never written down.
require_app() {
  if [ "$(first_line "$(dumpsys power | parse_wakefulness)")" != Awake ]; then stop_run screen_off; fi
  FOCUS_LINE="$(first_line "$(dumpsys window | parse_focus_line)")"
  if ! focus_is "$1" "$FOCUS_LINE"; then stop_run focus; fi
}
# Stops the run unless package $1 shows its List page.
require_list_page() {
  require_app "$1"
  uiautomator dump "$AB_DIR/ui.xml" >/dev/null
  if grep -q "$LIST_MARKER" "$AB_DIR/ui.xml"; then SHOWN=1; else SHOWN=0; fi
  rm -f "$AB_DIR/ui.xml"
  if [ "$SHOWN" != 1 ]; then stop_run list_not_shown; fi
}
wait_unplugged() {
  ARM_DESC="phase=unplug"
  write_state "state=waiting_unplug"
  WAITED=0
  while :; do
    stop_if_requested
    read_battery
    if [ -z "$POWERED" ]; then return 0; fi
    if [ "$WAITED" -ge "$UNPLUG_WAIT_S" ]; then stop_run still_powered; fi
    sleep 5
    WAITED=$((WAITED + 5))
  done
}
# Not counted. Reads a stop request every 5 s and the conditions every 30 s.
settle() {
  ARM_DESC="phase=settle"
  write_state "state=settling"
  say "unplugged settle_s=$SETTLE_S"
  WAITED=0
  while [ "$WAITED" -lt "$SETTLE_S" ]; do
    stop_if_requested
    sleep 5
    WAITED=$((WAITED + 5))
    if [ $((WAITED % 30)) -eq 0 ]; then check_on_battery; fi
  done
  say "settled"
}
wait_focus() {
  WAITED=0
  while :; do
    stop_if_requested
    FOCUS_LINE="$(first_line "$(dumpsys window | parse_focus_line)")"
    if focus_is "$1" "$FOCUS_LINE"; then return 0; fi
    if [ "$WAITED" -ge "$FOCUS_WAIT_S" ]; then stop_run focus; fi
    sleep 1
    WAITED=$((WAITED + 1))
  done
}
# Sets the renderer property for an arm and reads it back into RENDERER ("-" when empty).
set_renderer() {
  WANT="$(wanted_prop "$1")"
  if [ "$(getprop "$PROP")" != "$WANT" ]; then setprop "$PROP" "$WANT"; fi
  RENDERER="$(getprop "$PROP")"
  if [ "$RENDERER" != "$WANT" ]; then stop_run prop_not_set; fi
  if [ -z "$RENDERER" ]; then RENDERER=-; fi
}
start_arm_app() {
  am force-stop "$ARM_PKG"
  am start -W -n "$ARM_PKG/.MainActivity" >/dev/null
  wait_focus "$ARM_PKG"
  require_app "$ARM_PKG"
}
open_list_page() {
  input tap "$ARM_X" "$ARM_Y"
  sleep 2
  require_list_page "$ARM_PKG"
}
# One fling at the screen's middle. The feed goes down on every second fling, so that its 12 cards
# never run out.
fling_once() {
  if [ "$WORKLOAD" = feed ] && [ $((FLINGS % 2)) -eq 1 ]; then
    input swipe "$FX" "$FY1" "$FX" "$FY0" "$FEED_SWIPE_MS"
  elif [ "$WORKLOAD" = feed ]; then
    input swipe "$FX" "$FY0" "$FX" "$FY1" "$FEED_SWIPE_MS"
  else
    input swipe "$FX" "$FY0" "$FX" "$FY1" "$FLING_SWIPE_MS"
  fi
}
# One fling every FLING_EVERY_S until END.
drive_flings() {
  while [ "$(date +%s)" -lt "$END" ]; do
    stop_if_requested
    require_app "$ARM_PKG"
    fling_once
    FLINGS=$((FLINGS + 1))
    sleep "$FLING_EVERY_S"
    if [ $((FLINGS % CHECK_EVERY_FLINGS)) -eq 0 ]; then check_on_battery; fi
  done
}
# No input until END, only the checks. The last sleep is cut to the time left: the report compares
# raw mAh, so every arm has to last the same time.
drive_rest() {
  while [ "$(date +%s)" -lt "$END" ]; do
    stop_if_requested
    require_app "$ARM_PKG"
    LEFT_S=$((END - $(date +%s)))
    if [ "$LEFT_S" -le 0 ]; then break; fi
    if [ "$LEFT_S" -le "$REST_CHECK_EVERY_S" ]; then
      sleep "$LEFT_S"
      break
    fi
    sleep "$REST_CHECK_EVERY_S"
    check_on_battery
  done
}
# Stops the run with reason $1 when the gallery shows its Home or Lab page, or when the UI dump
# lacks the marker $2 (may be empty). Called before the first charge reading.
require_open_frame_shown() {
  require_app "$ARM_PKG"
  uiautomator dump "$AB_DIR/ui.xml" >/dev/null
  if grep -q -e "$HOME_MARKER" -e "$LAB_MARKER" "$AB_DIR/ui.xml"; then
    SHOWN=0
  elif [ -n "$2" ] && ! grep -q -e "$2" "$AB_DIR/ui.xml"; then
    SHOWN=0
  else
    SHOWN=1
  fi
  rm -f "$AB_DIR/ui.xml"
  if [ "$SHOWN" != 1 ]; then stop_run "$1"; fi
}
# This frame is the feed with a spinner. Ruling out the two wrong pages is enough.
require_s6_shown() { require_open_frame_shown s6_not_shown ""; }
require_s2_shown() { require_open_frame_shown s2_not_shown "$FEED_MARKER"; }
# run_arm <round> <A|B>
run_arm() {
  STEP=$((STEP + 1))
  if [ "$2" = A ]; then
    ARM_PKG=$PKG_A ARM_X=$TAP_AX ARM_Y=$TAP_AY ARM_PROP=$PROP_A
  else
    ARM_PKG=$PKG_B ARM_X=$TAP_BX ARM_Y=$TAP_BY ARM_PROP=$PROP_B
  fi
  ARM_DESC="round=$1/$ROUNDS step=$STEP/$((ROUNDS * 4)) arm=$2$WORKLOAD_DESC"
  write_state "state=running $ARM_DESC"
  say "arm $ARM_DESC begin"
  check_on_battery
  set_renderer "$ARM_PROP"
  start_arm_app
  case "$WORKLOAD" in
    rest)
      sleep "$REST_STARTUP_S"
      require_s6_shown
      ;;
    feed)
      sleep "$REST_STARTUP_S"
      require_s2_shown
      ;;
    *) open_list_page ;;
  esac
  read_thermal
  T0=$THERMAL
  BRIGHT_MODE="$(as_number "$(setting system screen_brightness_mode)")"
  BRIGHT="$(as_number "$(setting system screen_brightness)")"
  check_on_battery
  C0=$CHARGE L0=$LEVEL V0=$VOLTAGE
  if [ -z "$C0" ]; then stop_run no_charge_counter; fi
  S0="$(date +%s)"
  END=$((S0 + MINUTES * 60))
  FLINGS=0
  if [ "$WORKLOAD" = rest ]; then drive_rest; else drive_flings; fi
  check_on_battery
  C1=$CHARGE L1=$LEVEL V1=$VOLTAGE
  if [ -z "$C1" ]; then stop_run no_charge_counter; fi
  S1="$(date +%s)"
  read_thermal
  am force-stop "$ARM_PKG"
  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' \
    "$STEP" "$1" "$2" "$ARM_PKG" "$RENDERER" "$S0" "$S1" "$FLINGS" "$C0" "$C1" "$L0" "$L1" \
    "$V0" "$V1" "$T0" "$THERMAL" "$BRIGHT_MODE" "$BRIGHT" >>"$AB_DIR/results.tsv"
  say "arm $ARM_DESC end flings=$FLINGS"
}
# A rest run sends no input, so the phone's own screen timeout would end it.
raise_screen_timeout() {
  NEED_MS=$(((UNPLUG_WAIT_S + SETTLE_S + ROUNDS * 4 * MINUTES * 60 + SCREEN_TIMEOUT_MARGIN_S) * 1000))
  CURRENT_MS="$(setting system screen_off_timeout)"
  if ! is_count "$CURRENT_MS"; then stop_run timeout_unreadable; fi
  if [ "$CURRENT_MS" -ge "$NEED_MS" ]; then
    say "screen_timeout kept"
    return 0
  fi
  if ! settings put system screen_off_timeout "$NEED_MS"; then stop_run timeout_not_set; fi
  if [ "$(setting system screen_off_timeout)" != "$NEED_MS" ]; then stop_run timeout_not_set; fi
  say "screen_timeout raised_ms=$NEED_MS"
}
# Puts the recorded screen timeout back, reads it back and adds "timeout:ok" or "timeout:failed" to
# RESTORED.
restore_screen_timeout() {
  WANT_MS="$(saved timeout)"
  if [ -z "$WANT_MS" ]; then return 0; fi
  if ! is_count "$WANT_MS"; then
    RESTORED="$RESTORED timeout:failed"
    return 0
  fi
  if [ "$(setting system screen_off_timeout)" != "$WANT_MS" ]; then
    settings put system screen_off_timeout "$WANT_MS" || true
  fi
  if [ "$(setting system screen_off_timeout)" = "$WANT_MS" ]; then RT=ok; else RT=failed; fi
  RESTORED="$RESTORED timeout:$RT"
}
# Puts back what the run changed and sets RESTORED.
restore_phone() {
  rm -f "$AB_DIR/ui.xml"
  if [ -s "$AB_DIR/saved" ]; then
    WANT="$(saved prop)"
    if [ "$(getprop "$PROP")" != "$WANT" ]; then setprop "$PROP" "$WANT" || true; fi
    if [ "$(getprop "$PROP")" = "$WANT" ]; then RP=ok; else RP=failed; fi
    for p in $(saved apps); do
      if known_package "$p"; then am force-stop "$p" || true; fi
    done
    RESTORED="prop:$RP apps:stopped"
    restore_screen_timeout
  else
    RESTORED="prop:unknown apps:unknown"
  fi
}
on_exit() {
  CODE=$?
  set +e
  trap - EXIT TERM
  restore_phone
  if [ "$CODE" = 0 ]; then
    write_state "state=done$WORKLOAD_DESC restored=$RESTORED"
  else
    write_state "state=stopped reason=$STOP_REASON $ARM_DESC restored=$RESTORED"
  fi
  say "exit code=$CODE restored=$RESTORED"
  # The lock goes first: a status that finds no lock reads the state, never "killed".
  rmdir "$AB_DIR/lock"
  rm -f "$AB_DIR/pid" "$AB_DIR/stop"
}
cmd_worker() {
  parse_args "$@"
  printf '%s\n' "$$" >"$AB_DIR/pid"
  trap on_exit EXIT
  trap 'STOP_REASON=signal; exit 143' TERM
  trap '' HUP
  # Keeps system messages, which can name windows, out of the log.
  exec 2>/dev/null
  say "worker minutes=$MINUTES rounds=$ROUNDS workload=$WORKLOAD"
  printf '%b\n' "$RESULTS_HEADER" >"$AB_DIR/results.tsv"
  if [ "$WORKLOAD" = rest ]; then raise_screen_timeout; fi
  wait_unplugged
  settle
  R=1
  STEP=0
  while [ "$R" -le "$ROUNDS" ]; do
    for LABEL in A B B A; do run_arm "$R" "$LABEL"; done
    R=$((R + 1))
  done
  ARM_DESC=""
}

HOLDS_LOCK=0
HANDED=0
START_WROTE=0
refuse() {
  echo "refused: $*" >&2
  exit 3
}
# Until the worker takes over, a start that ends for any reason releases the lock and removes what
# it wrote.
release_start() {
  if [ "$HOLDS_LOCK" = 1 ] && [ "$HANDED" = 0 ]; then
    if [ "$START_WROTE" = 1 ]; then rm -f "$AB_DIR/saved" "$AB_DIR/state"; fi
    rm -f "$AB_DIR/pid"
    rmdir "$AB_DIR/lock"
  fi
}
check_start_conditions() {
  for p in "$PKG_A" "$PKG_B"; do
    case "$(pm path "$p" 2>/dev/null || true)" in package:*) ;; *) refuse "$p is not installed" ;; esac
  done
  read_battery
  WHY="$(level_or_saver)"
  case "$WHY" in
    level) refuse "battery at $LEVEL%; runs need more than $MIN_LEVEL_PERCENT%" ;;
    saver) refuse "battery saver is on or unreadable; runs need it off" ;;
    ?*) refuse "the battery state is unreadable" ;;
  esac
  if [ -z "$CHARGE" ]; then refuse "dumpsys battery shows no charge counter"; fi
  TIMEOUT="$(setting system screen_off_timeout)"
  if ! is_count "$TIMEOUT" || [ "$TIMEOUT" -lt "$MIN_SCREEN_TIMEOUT_MS" ]; then
    refuse "screen timeout ${TIMEOUT:-unknown} ms; a run needs at least $MIN_SCREEN_TIMEOUT_MS ms"
  fi
  if [ "$(setting system screen_brightness_mode)" != 0 ]; then
    refuse "brightness is automatic or unreadable; a run needs a fixed manual brightness"
  fi
}
cmd_start() {
  parse_args "$@"
  if [ "$PKG_A" = "$PKG_B" ] && [ "$(wanted_prop "$PROP_A")" = "$(wanted_prop "$PROP_B")" ]; then
    refuse "both arms run the same app with the same renderer value"
  fi
  # A failed read stops the start here, before anything is written.
  ORIG="$(getprop "$PROP")"
  mkdir -p "$AB_DIR"
  if ! mkdir "$AB_DIR/lock" 2>/dev/null; then
    if run_alive; then refuse "a run is active (pid $RUN_PID)"; fi
    refuse "a run is starting, or one was killed before it restored the phone; run status, then stop"
  fi
  HOLDS_LOCK=1
  trap release_start EXIT
  # The start's own pid marks the lock as taken until the worker writes its own.
  printf '%s\n' "$$" >"$AB_DIR/pid"
  if [ -e "$AB_DIR/results.tsv" ]; then refuse "the last run's results are still on the phone; pull or clean them first"; fi
  if [ -n "$ORIG" ]; then
    refuse "$PROP holds a value from an earlier session; the session clears it before a run"
  fi
  check_start_conditions
  START_WROTE=1
  rm -f "$AB_DIR/log" "$AB_DIR/stop"
  printf 'prop=%s\napps=%s %s\n' "$ORIG" "$PKG_A" "$PKG_B" >"$AB_DIR/saved"
  if [ "$WORKLOAD" = rest ]; then
    # TIMEOUT is the phone's own value, read by check_start_conditions.
    printf 'timeout=%s\nworkload=rest\n' "$TIMEOUT" >>"$AB_DIR/saved"
  elif [ "$WORKLOAD" = feed ]; then
    printf 'workload=feed\n' >>"$AB_DIR/saved"
  fi
  write_state "state=starting"
  nohup sh "$SELF_PATH" worker "$@" </dev/null >/dev/null 2>&1 &
  HANDED=1
  N=0
  while [ "$(first_line "$(cat "$AB_DIR/pid")")" = "$$" ] && [ "$N" -lt 10 ]; do
    sleep 1
    N=$((N + 1))
  done
  if [ "$(first_line "$(cat "$AB_DIR/pid")")" = "$$" ]; then
    echo "error: the run did not start; scripts/battery-ab.sh stop restores the phone" >&2
    exit 1
  fi
  echo "started pid=$(cat "$AB_DIR/pid")"
}
print_state() {
  if [ -s "$AB_DIR/state" ]; then cat "$AB_DIR/state"; else echo "state=none"; fi
}
timeout_not_restored() {
  grep -q 'timeout:failed' "$AB_DIR/state"
}
cmd_status() {
  print_state
  if [ -d "$AB_DIR/lock" ]; then
    if run_alive; then
      echo "active pid=$RUN_PID"
      exit 3
    fi
    echo "killed or cut off: the phone is not restored; run stop"
    exit 4
  fi
  if [ -s "$AB_DIR/state" ]; then
    UNRESTORED=0
    case "$(cat "$AB_DIR/state")" in
      *restored=prop:ok*) ;;
      *restored=*)
        echo "the renderer property was not restored: set $PROP by hand to the prop= value in $AB_DIR/saved"
        UNRESTORED=1
        ;;
    esac
    if timeout_not_restored; then
      echo "the screen timeout was not restored: set screen_off_timeout by hand to the timeout= value in $AB_DIR/saved"
      UNRESTORED=1
    fi
    if [ "$UNRESTORED" = 1 ]; then exit 5; fi
  fi
  return 0
}
cmd_stop() {
  if [ ! -d "$AB_DIR/lock" ]; then
    # A run that ended without restoring a setting: try again and keep its stop reason.
    if [ -s "$AB_DIR/state" ] && { ! grep -q 'restored=prop:ok' "$AB_DIR/state" || timeout_not_restored; }; then
      PREV="$(first_line "$(cat "$AB_DIR/state")")"
      restore_phone
      write_state "${PREV%% restored=*} restored=$RESTORED"
    else
      echo "no run is active"
    fi
    print_state
    return 0
  fi
  if run_alive; then
    : >"$AB_DIR/stop"
    N=0
    while [ -d "$AB_DIR/lock" ] && [ "$N" -lt "$STOP_WAIT_S" ]; do
      sleep 1
      N=$((N + 1))
    done
    if [ -d "$AB_DIR/lock" ]; then
      echo "error: the run did not stop within $STOP_WAIT_S s" >&2
      exit 1
    fi
    print_state
    return 0
  fi
  restore_phone
  write_state "state=stopped reason=killed restored=$RESTORED"
  rmdir "$AB_DIR/lock"
  rm -f "$AB_DIR/pid" "$AB_DIR/stop"
  print_state
}

# `exit 0` runs only when the script is not sourced and `return` fails.
# shellcheck disable=SC2317
if [ "${AB_SOURCE_ONLY:-}" = 1 ]; then return 0 2>/dev/null || exit 0; fi

case "${1:-}" in
  start) shift; cmd_start "$@" ;;
  worker) shift; cmd_worker "$@" ;;
  status) if [ $# -ne 1 ]; then usage; fi; cmd_status ;;
  stop) if [ $# -ne 1 ]; then usage; fi; cmd_stop ;;
  *) usage ;;
esac
