#!/usr/bin/env bash
# Tests the secure store plugin's Android half over a real Keystore on an emulator with the test app
# in plugins/secure-store/android/src/androidTest. Each row prints `row=<name> ok`, `failed` or
# `skipped`.
# Usage: lab-secure-store.sh --serial emulator-<port> [--no-build] [--apk <file>] [row...]
#   restart      a put, the app stopped, a get
#   one-run      the key's facts, an IV of the app's refused, a changed byte, a file put back, two
#                processes at the first put, times
#   kills        the app killed 20 times during a loop of puts: the secret is always a whole one
#   reinstall    a put right after the app was installed again, and a get a minute later
#   full-disk    puts on a disk with no room left
#   second-user  a second user, which the row makes and removes, sees nothing of the first one's
#   keystore     the Keystore's service killed 3 times during gets and puts. Skipped on an image
#                without `su` (a "Google Play" one). A service that ends 4 times in 4 minutes can
#                restart the system.
#
# Takes emulators only, since the rows fill the disk and make a user. On a phone, `one-run` can run
# in Firebase Test Lab without this script: the APK instruments itself. LAB_STORE_SECONDS (default
# 60) is the wait of the row `reinstall`.
set -euo pipefail

package=dev.framebind.plugin.securestore.test
runner="$package/dev.framebind.plugin.securestore.StoreLabInstrumentation"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
apk="$root/plugins/secure-store/android/build/outputs/apk/androidTest/debug/plugin-secure-store-debug-androidTest.apk"
all_rows=(restart one-run kills reinstall full-disk second-user keystore)

usage() {
  echo "usage: $0 --serial emulator-<port> [--no-build] [--apk <file>] [${all_rows[*]}]" >&2
  exit 2
}

serial='' builds=yes rows=()
while [ $# -gt 0 ]; do
  case "$1" in
    --serial) [ $# -ge 2 ] || usage; serial="$2"; shift 2 ;;
    --apk) [ $# -ge 2 ] || usage; apk="$2"; builds=no; shift 2 ;;
    --no-build) builds=no; shift ;;
    -*) usage ;;
    *)
      case " ${all_rows[*]} " in *" $1 "*) rows+=("$1") ;; *) usage ;; esac
      shift
      ;;
  esac
done
[[ "$serial" =~ ^emulator-[0-9]+$ ]] || usage
[ ${#rows[@]} -gt 0 ] || rows=("${all_rows[@]}")

device() { adb -s "$serial" "$@"; }

# Runs steps of the test app, as the user `user`, and says whether they passed.
user=0
steps() { # [-e key value]...
  local said
  # A run that is stopped from outside ends with an adb error or without a verdict.
  said="$(device shell am instrument --user "$user" -w "$@" "$runner" </dev/null 2>&1)" || true
  said="${said//$'\r'/}"
  sed -n 's/^INSTRUMENTATION_RESULT: /  /p' <<<"$said"
  grep -qx 'INSTRUMENTATION_RESULT: verdict=ok' <<<"$said"
}
step() { steps -e step "$@"; }
stop_app() { device shell am force-stop "$package"; }
install_app() { device install -r -t "$apk" >/dev/null; }

row_restart() {
  step put-kept && stop_app && step get-kept
}

row_one_run() { steps; }

# The kill ends the loop without a verdict. A verdict is a put that was refused.
puts_until_killed() {
  local said
  said="$(step put-loop)" || true
  ! grep -q '^  verdict=' <<<"$said" || { echo "$said"; return 1; }
}

row_kills() {
  step clear || return 1
  local round
  for round in $(seq 1 20); do
    puts_until_killed &
    local loop=$!
    # From before the first put of the loop to the middle of a later one.
    sleep "0.$((RANDOM % 9 + 1))"
    [ "$round" -gt 1 ] || sleep 3
    stop_app
    wait "$loop" || return 1
    step check-whole || return 1
  done
}

row_reinstall() {
  step put-kept || return 1
  device uninstall "$package" >/dev/null
  install_app
  step put-kept || return 1
  sleep "${LAB_STORE_SECONDS:-60}"
  step get-kept
}

row_full_disk() { step full-disk; }

row_second_user() {
  local made second result=0
  step put-kept || return 1
  made="$(device shell pm create-user framebind-lab)"
  second="$(sed -n 's/.*created user id \([0-9][0-9]*\).*/\1/p' <<<"${made//$'\r'/}")"
  [ -n "$second" ] || { echo "  no second user could be made"; return 1; }
  run_as_second_user "$second" || result=1
  device shell pm remove-user "$second" >/dev/null || result=1
  user=0
  [ "$result" = 0 ] && step get-kept
}

run_as_second_user() {
  device shell am start-user -w "$1" >/dev/null || return 1
  device shell pm install-existing --user "$1" "$package" >/dev/null || return 1
  user="$1"
  step nothing-here && step put-kept && step get-kept
}

row_keystore() {
  if ! device shell su 0 true >/dev/null 2>&1; then
    return 3
  fi
  step clear && step put-kept || return 1
  step loop -e seconds 25 &
  local loop=$!
  local kill
  for kill in 1 2 3; do
    sleep "$((kill + 3))"
    # `keystore2` from API 31, `keystore` before.
    device shell su 0 pkill -9 keystore || echo "  kill $kill found no service"
  done
  wait "$loop" || return 1
  stop_app
  step get-kept
}

if [ "$builds" = yes ]; then
  (cd "$root/android" && ./gradlew :plugin-secure-store:assembleDebugAndroidTest)
fi
[ -f "$apk" ] || { echo "$0: there is no $apk" >&2; exit 1; }
install_app
trap 'device uninstall "$package" >/dev/null 2>&1 || true' EXIT

play() {
  case "$1" in
    restart) row_restart ;;
    one-run) row_one_run ;;
    kills) row_kills ;;
    reinstall) row_reinstall ;;
    full-disk) row_full_disk ;;
    second-user) row_second_user ;;
    keystore) row_keystore ;;
  esac
}

failed=0
for row in "${rows[@]}"; do
  status=0
  play "$row" || status=$?
  case "$status" in
    0) echo "row=$row ok" ;;
    3) echo "row=$row skipped" ;;
    *) echo "row=$row failed"; failed=1 ;;
  esac
done
exit "$failed"
