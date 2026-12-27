#!/usr/bin/env bash
# Runs the notifications and the Live Updates plugins' Android halves over a real Android on an
# emulator, with no person: the test app of plugins/notifications/android/src/androidTest. Every row
# prints `row=<name> ok`, `failed` or `skipped`, and the numbers its steps read.
# Usage: lab-notifications.sh --serial emulator-<port> [--no-build] [--apk <file>] [row...]
#   rows, all of them by default, in this order:
#     one-run     what one run of the test app holds: shows and clears, forced idle, the lock
#                 screen's part, taps, a late post, texts in the system's dumps, schedules, snoozes
#                 and live updates
#     updated     the app installed again between a schedule and its time: it comes
#     stopped     the app force stopped between them: nothing comes, as Android drops the alarm
#     restarted   the emulator restarted between them: nothing comes, for the same reason
# Images: API 30, 34, 36, 36 QPR2 and 37. It takes no other device: the serial has to be an
# emulator's, since a row restarts it. It installs and removes the test app alone.
# On a phone in Firebase Test Lab `one-run` needs no script: the APK is an instrumentation of its
# own, and Test Lab takes any app beside it.
# For tests: LAB_NOTICE_SECONDS (default 60) is the wait for a schedule's time, which is 25 s, with
# the 19 s that Android may add to it.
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

# Runs steps of the test app and says whether they passed.
steps() { # [-e key value]...
  local said
  # A run that is stopped from outside ends with an error of adb's or with no verdict.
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
