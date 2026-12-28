#!/usr/bin/env bash
# Tests the Android halves of the notifications and Live Updates plugins on an emulator with the
# test app in plugins/notifications/android/src/androidTest. Each row prints `row=<name> ok`,
# `failed` or `skipped`.
# Usage: lab-notifications.sh --serial emulator-<port> [--no-build] [--apk <file>] [row...]
#   one-run    what one run of the test app holds: shows and clears, forced idle, the lock screen,
#              taps, texts in the system's dumps, schedules, snoozes and live updates
#   updated    the app is installed again before a scheduled notification: it comes
#   stopped    the app is force stopped before it: nothing comes, as Android drops the alarm
#   restarted  the emulator restarts before it: nothing comes, for the same reason
#
# Takes emulators only, since a row restarts the device. On a phone, `one-run` can run in Firebase
# Test Lab without this script: the APK instruments itself. LAB_NOTICE_SECONDS (default 60) is the
# wait for a scheduled notification: 25 s and up to 19 s that Android may add.
set -euo pipefail

package=dev.framebind.plugin.notifications.test
runner="$package/dev.framebind.plugin.notifications.NoticeLabInstrumentation"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
apk="$root/plugins/notifications/android/build/outputs/apk/androidTest/debug/plugin-notifications-debug-androidTest.apk"
all_rows=(one-run updated stopped restarted)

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

steps() { # [-e key value]...
  local said
  # A run that is stopped from outside ends with an adb error or without a verdict.
  said="$(device shell am instrument -w "$@" "$runner" </dev/null 2>&1)" || true
  said="${said//$'\r'/}"
  sed -n 's/^INSTRUMENTATION_RESULT: /  /p' <<<"$said"
  grep -qx 'INSTRUMENTATION_RESULT: verdict=ok' <<<"$said"
}
step() { steps -e step "$1"; }
install_app() { device install -r -t "$apk" >/dev/null; }
wait_for_its_time() { sleep "${LAB_NOTICE_SECONDS:-60}"; }

row_updated() {
  step leave && install_app && wait_for_its_time && step came
}

row_stopped() {
  step leave && device shell am force-stop "$package" && wait_for_its_time && step nothing-came
}

row_restarted() {
  step leave && device reboot && device wait-for-disconnect && wait_for_start && wait_for_its_time && step nothing-came
}

# Three minutes at most.
wait_for_start() {
  local try
  device wait-for-device || return 1
  for try in $(seq 1 90); do
    [ "$(device shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" != 1 ] || return 0
    sleep 2
  done
  echo "  the emulator did not start again after $try looks"
  return 1
}

if [ "$builds" = yes ]; then
  (cd "$root/android" && ./gradlew :plugin-notifications:assembleDebugAndroidTest)
fi
[ -f "$apk" ] || { echo "$0: there is no $apk" >&2; exit 1; }
install_app
trap 'device uninstall "$package" >/dev/null 2>&1 || true' EXIT

play() {
  case "$1" in
    one-run) steps ;;
    updated) row_updated ;;
    stopped) row_stopped ;;
    restarted) row_restarted ;;
  esac
}

failed=0
for row in "${rows[@]}"; do
  if play "$row"; then
    echo "row=$row ok"
  else
    echo "row=$row failed"
    failed=1
  fi
done
exit "$failed"
