#!/usr/bin/env bash
# Tests lab-notifications.sh with no device: the arguments it refuses, what a verdict makes of a
# row, what is done between a schedule and its time, and that the test app is removed at the end. A
# stub adb writes its calls to a file and answers each step from STUB_FAIL, a word of a step that is
# to fail.
# Usage: scripts/lab-notifications-test.sh (exits non-zero when a case fails)
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/lab-notifications-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin"
printf 'apk\n' >"$work/lab.apk"
export CALLS="$work/calls.txt" PATH="$work/bin:$PATH" LAB_NOTICE_SECONDS=0
cat >"$work/bin/adb" <<'STUB'
#!/usr/bin/env bash
echo "$*" >>"$CALLS"
case "$*" in
  *"getprop sys.boot_completed"*) printf '%s\r\n' "${STUB_BOOTED:-1}" ;;
  *"am instrument"*)
    [ "${STUB_FAIL:-}" != cut-off ] || exit 1
    verdict=ok
    [ -z "${STUB_FAIL:-}" ] || [[ "$*" != *"$STUB_FAIL"* ]] || verdict=failed
    printf 'INSTRUMENTATION_RESULT: run_s=9\r\nINSTRUMENTATION_RESULT: verdict=%s\r\n' "$verdict"
    ;;
esac
STUB
printf '#!/usr/bin/env bash\n' >"$work/bin/sleep"
chmod +x "$work/bin/adb" "$work/bin/sleep"

failures=0
check() { # name, expected, actual
  if [ "$2" = "$3" ]; then
    echo "ok   $1"
  else
    echo "FAIL $1: expected '$2', got '$3'"
    failures=1
  fi
}
run() { # arguments of the script; sets said and code
  : >"$CALLS"
  code=0
  said="$(bash "$here/lab-notifications.sh" "$@" 2>&1)" || code=$?
}
lab() { run --serial emulator-5554 --apk "$work/lab.apk" "$@"; }
rows() { grep '^row=' <<<"$said" | tr '\n' ' '; }
# The calls between the first install and the last removal, without the serial and the runner.
between() { sed -e '1d' -e '$d' -e 's/^-s emulator-5554 //' -e 's/ dev\.framebind.*//' \
  -e "s| $work.*||" "$CALLS" | tr '\n' ';'; }

for refused in '' '--serial R5CT1234' '--serial emulator-1;x' '--serial emulator-5554 no-such-row' \
  '--serial emulator-5554 --what' '--serial'; do
  # shellcheck disable=SC2086 # Each word is an argument.
  run $refused
  check "refused: '$refused'" "2 0" "$code $(wc -l <"$CALLS" | tr -d ' ')"
done

run --serial emulator-5554 --apk "$work/none.apk"
check "no apk" "1 0" "$code $(wc -l <"$CALLS" | tr -d ' ')"

lab
check "every row, in order" \
  "0 row=one-run ok row=updated ok row=stopped ok row=restarted ok " "$code $(rows)"
check "every call names the emulator" "0" "$(grep -vc '^-s emulator-5554 ' "$CALLS" || true)"
check "removed at the end" "-s emulator-5554 uninstall dev.framebind.plugin.notifications.test" \
  "$(tail -1 "$CALLS")"

lab updated
check "an update between" "shell am instrument -w -e step leave;install -r -t;\
shell am instrument -w -e step came;" "$(between)"
lab stopped
check "a stop between" "shell am instrument -w -e step leave;shell am force-stop;\
shell am instrument -w -e step nothing-came;" "$(between)"
lab restarted
check "a restart between" "shell am instrument -w -e step leave;reboot;wait-for-disconnect;wait-for-device;\
shell getprop sys.boot_completed;shell am instrument -w -e step nothing-came;" "$(between)"

for pair in one-run:instrument one-run:cut-off updated:came updated:leave stopped:nothing-came \
  restarted:nothing-came; do
  STUB_FAIL="${pair#*:}" lab "${pair%%:*}"
  check "a failed $pair" "1 row=${pair%%:*} failed " "$code $(rows)"
done

STUB_BOOTED=0 lab restarted
check "no start again" "1 row=restarted failed " "$code $(rows)"
check "nothing is looked for then" "0" "$(grep -c 'nothing-came' "$CALLS" || true)"

exit "$failures"
