#!/usr/bin/env bash
# Tests lab-secure-store.sh with no device: the arguments it refuses, what a verdict makes of a row,
# that a killed run is no failure by itself, that the second user is removed after a failure too,
# and that the test app is removed at the end. A stub adb writes its calls to a file and answers each
# step from STUB_FAIL, a word of a step that is to fail.
# Usage: scripts/lab-secure-store-test.sh (exits non-zero when a case fails)
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/lab-secure-store-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin"
printf 'apk\n' >"$work/lab.apk"
export CALLS="$work/calls.txt" PATH="$work/bin:$PATH" LAB_STORE_SECONDS=0
cat >"$work/bin/adb" <<'STUB'
#!/usr/bin/env bash
echo "$*" >>"$CALLS"
case "$*" in
  *"su 0 true"*) exit "${STUB_SU:-0}" ;;
  *"pm create-user"*) printf 'Success: created user id 10\r\n' ;;
  *"am instrument"*"put-loop"*)
    if [ "${STUB_FAIL:-}" = put-loop ]; then
      printf 'INSTRUMENTATION_RESULT: verdict=failed\r\n'
      exit 0
    fi
    printf 'INSTRUMENTATION_ABORTED: System has crashed.\r\n'
    exit 1
    ;;
  *"am instrument"*)
    verdict=ok
    [ -z "${STUB_FAIL:-}" ] || [[ "$*" != *"$STUB_FAIL"* ]] || verdict=failed
    printf 'INSTRUMENTATION_RESULT: api=36\r\nINSTRUMENTATION_RESULT: verdict=%s\r\n' "$verdict"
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
  said="$(bash "$here/lab-secure-store.sh" "$@" 2>&1)" || code=$?
}
lab() { run --serial emulator-5554 --apk "$work/lab.apk" "$@"; }
rows() { grep '^row=' <<<"$said" | tr '\n' ' '; }
calls() { grep -c -- "$1" "$CALLS" || true; }

for refused in '' '--serial R5CT1234' '--serial emulator-1;x' '--serial emulator-5554 no-such-row' \
  '--serial emulator-5554 --what' '--serial'; do
  # shellcheck disable=SC2086 # Each word is an argument.
  run $refused
  check "refused: '$refused'" "2 0" "$code $(wc -l <"$CALLS" | tr -d ' ')"
done

run --serial emulator-5554 --apk "$work/none.apk"
check "no apk" "1 0" "$code $(wc -l <"$CALLS" | tr -d ' ')"

lab
check "every row" "0" "$code"
check "the rows in order" "row=restart ok row=one-run ok row=kills ok row=reinstall ok \
row=full-disk ok row=second-user ok row=keystore ok " "$(rows)"
check "every call names the emulator" "0" "$(grep -vc '^-s emulator-5554 ' "$CALLS" || true)"
check "20 kills" "20" "$(calls 'step put-loop')"
check "each is looked at" "20" "$(calls 'step check-whole')"
check "3 kills of the service" "3" "$(calls 'pkill -9 keystore')"
check "removed at the end" "-s emulator-5554 uninstall dev.framebind.plugin.securestore.test" \
  "$(tail -1 "$CALLS")"

STUB_SU=1 lab keystore
check "no root" "0 row=keystore skipped " "$code $(rows)"
check "no kill without root" "0" "$(calls pkill)"

for pair in restart:get-kept one-run:instrument kills:check-whole reinstall:get-kept \
  full-disk:full-disk kills:put-loop keystore:'step loop'; do
  STUB_FAIL="${pair#*:}" lab "${pair%%:*}"
  check "a failed ${pair%%:*}" "1 row=${pair%%:*} failed " "$code $(rows)"
done

STUB_FAIL=nothing-here lab second-user
check "a failed second user" "1 row=second-user failed " "$code $(rows)"
check "the second user is removed" "1" "$(calls 'pm remove-user 10')"
check "it ran as that user" "1" "$(calls 'instrument --user 10 -w -e step nothing-here')"

exit "$failures"
