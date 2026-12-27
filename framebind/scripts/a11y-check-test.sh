#!/usr/bin/env bash
# Tests a11y-check.sh with stub tools: a fake adb, JDK and SDK in a temporary folder, so no call can
# reach a phone and nothing is compiled. The fake phone keeps its state (installed apps, the
# renderer property, the accessibility settings) in files, and what `am instrument` prints is
# written here by hand from the format of `am instrument -r`.
# Usage: scripts/a11y-check-test.sh (exits non-zero when a case fails)
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
script="$here/a11y-check.sh"
java_file="$here/a11y-check/AccessibilityCheck.java"
# Not "work": the script sourced below has a variable of that name.
scratch="$(mktemp -d "${TMPDIR:-/tmp}/a11y-check-test.XXXXXX")"
trap 'rm -rf "$scratch"' EXIT
phone="$scratch/phone"
bin="$scratch/bin"
failures=0

eq() {
  if [ "$2" = "$3" ]; then
    echo "ok   $1"
  else
    printf 'FAIL %s\n  expected: %s\n  got:      %s\n' "$1" "$3" "$2"
    failures=$((failures + 1))
  fi
}
has() {
  case "$2" in
    *"$3"*) echo "ok   $1" ;;
    *)
      printf 'FAIL %s\n  not found: %s\n  in: %s\n' "$1" "$3" "$2"
      failures=$((failures + 1))
      ;;
  esac
}
lacks() {
  case "$2" in
    *"$3"*)
      printf 'FAIL %s\n  found: %s\n' "$1" "$3"
      failures=$((failures + 1))
      ;;
    *) echo "ok   $1" ;;
  esac
}

# --- The parsers -----------------------------------------------------------------------------
# shellcheck source=scripts/a11y-check.sh
A11Y_CHECK_SOURCE_ONLY=1 source "$script"

status_line() { printf 'INSTRUMENTATION_STATUS: check=%s\r\nINSTRUMENTATION_STATUS_CODE: 0\r\n' "$1"; }
ended() { printf 'INSTRUMENTATION_CODE: -1\r\n'; }

eq "checks come in the expected order" \
  "$({ status_line "ok b 2 nodes"; status_line "FAIL a no node Name"; ended; } | parse_checks "a b")" \
  $'FAIL a no node Name\nok b 2 nodes'
eq "a check that never came fails" \
  "$({ status_line "ok a fine"; ended; } | parse_checks "a b")" $'ok a fine\nFAIL b did not report'
eq "a check app that crashed fails the rest" \
  "$({ status_line "ok a fine"; echo "INSTRUMENTATION_RESULT: shortMsg=Process crashed."; echo "INSTRUMENTATION_CODE: 0"; } | parse_checks "a b")" \
  $'ok a fine\nFAIL b did not run, the check app ended early'
eq "no output fails every check" "$(parse_checks "a" </dev/null)" "FAIL a did not run, the check app ended early"
eq "a check reported twice fails" \
  "$({ status_line "FAIL a bad"; status_line "ok a fine"; ended; } | parse_checks "a")" "FAIL a reported twice"
eq "an unknown check fails" \
  "$({ status_line "ok a fine"; status_line "ok z secret"; ended; } | parse_checks "a")" \
  $'ok a fine\nFAIL unknown-checks 1 reported'
eq "an unknown status fails" "$({ status_line "maybe a fine"; ended; } | parse_checks "a")" "FAIL a no status"
eq "a detail keeps plain characters" \
  "$({ status_line $'ok a \e[31m•<x>'; ended; } | parse_checks "a" | LC_ALL=C grep -c '[^ -~]' || true)" "0"

eq "log lines give the kind and the entry only" \
  "$(printf '%s\n' "12-26 E Framebind: a11y_error=nativeA11yAction and more" "E Framebind: panic_at=app/mod.rs:42" "E Framebind: panic=nativeA11yFlush" "I Framebind: frames=120" | parse_app_errors)" \
  $'a11y_error=nativeA11yAction\npanic_at=app/mod.rs:42\npanic=nativeA11yFlush'
eq "only the gallery's crashes count" \
  "$(printf '%s\n' "E AndroidRuntime: Process: dev.framebind.gallery, PID: 7" "F DEBUG: pid: 7 >>> dev.framebind.gallery <<<" "E AndroidRuntime: Process: dev.framebind.gallerytwo, PID: 8" "E AndroidRuntime: Process: com.example, PID: 9" | count_crashes)" "2"

mkdir -p "$scratch/versions/9.0.0" "$scratch/versions/36.0.0" "$scratch/versions/35.0.1" "$scratch/versions/37.0.0-rc1" \
  "$scratch/versions/android-9" "$scratch/versions/android-36"
eq "the newest build-tools" "$(newest "$scratch/versions" "")" "$scratch/versions/36.0.0"
eq "the newest platform" "$(newest "$scratch/versions" "android-")" "$scratch/versions/android-36"

# The SDK's folder comes from the file build-android.sh reads, android/local.properties of the
# framework's folder, and it goes before ANDROID_HOME.
mkdir -p "$scratch/fw/scripts" "$scratch/fw/android" "$scratch/sdk-of-file" "$scratch/sdk-of-env"
printf 'sdk.dir = %s\r\n' "$scratch/sdk-of-file" >"$scratch/fw/android/local.properties"
eq "sdk.dir of android/local.properties goes first" \
  "$(scripts_dir="$scratch/fw/scripts" ANDROID_HOME="$scratch/sdk-of-env" find_sdk)" "$scratch/sdk-of-file"
: >"$scratch/fw/android/local.properties"
eq "without sdk.dir, ANDROID_HOME" \
  "$(scripts_dir="$scratch/fw/scripts" ANDROID_HOME="$scratch/sdk-of-env" find_sdk)" "$scratch/sdk-of-env"

# The names the script waits for are the names the check app reports, in the same order.
eq "the script and the check app hold the same names" \
  "$(sed -n 's/^ *check("\([a-z-]*\)", .*/\1/p' "$java_file" | tr '\n' ' ')" "$CHECKS_FIELDS $CHECKS_LIST "

# --- The whole script against a fake phone ---------------------------------------------------
# A copy of the script in a folder with no android/local.properties, so the fake SDK is the one it
# finds, whatever this checkout holds.
mkdir -p "$scratch/copy/scripts"
cp -R "$script" "$here/measure.sh" "$here/a11y-check" "$scratch/copy/scripts/"
script="$scratch/copy/scripts/a11y-check.sh"
mkdir -p "$bin" "$scratch/jdk/bin" "$scratch/sdk/build-tools/36.0.0" "$scratch/sdk/platforms/android-36" "$scratch/tmp"
: >"$scratch/sdk/platforms/android-36/android.jar"
stub() {
  printf '#!/usr/bin/env bash\nset -euo pipefail\n%s\n' "$2" >"$1"
  chmod 755 "$1"
}
# shellcheck disable=SC2016
stub "$scratch/jdk/bin/javac" 'if [ "$1" = -version ]; then echo "javac ${FAKE_JDK:-17.0.1}"; exit 0; fi
if [ -n "${FAKE_JAVAC_FAILS:-}" ]; then echo "javac says no" >&2; exit 1; fi'
stub "$scratch/jdk/bin/jar" ':'
# shellcheck disable=SC2016
stub "$scratch/jdk/bin/keytool" 'printf "%s\n" "$*" >"$FAKE_PHONE/keytool"'
stub "$bin/zip" ':'
stub "$scratch/sdk/build-tools/36.0.0/d8" ':'
stub "$scratch/sdk/build-tools/36.0.0/aapt2" ':'
stub "$scratch/sdk/build-tools/36.0.0/zipalign" ':'
# shellcheck disable=SC2016
stub "$scratch/sdk/build-tools/36.0.0/apksigner" 'printf "%s\n" "$*" >"$FAKE_PHONE/apksigner"
while [ $# -gt 0 ]; do if [ "$1" = --out ]; then echo apk >"$2"; fi; shift; done'
# The fake phone. Every call is logged; an unknown one fails and is recorded.
# shellcheck disable=SC2016
stub "$bin/adb" 'p="$FAKE_PHONE"
printf "%s\n" "$*" >>"$p/log"
if [ -e "$p/gone" ] && [ "$1" != devices ]; then exit 1; fi
case "$*" in
  devices) printf "List of devices attached\n"; cat "$p/devices" ;;
  "shell true") ;;
  "shell getprop ro.build.version.sdk") printf "%s\r\n" "${FAKE_SDK:-36}" ;;
  "shell getprop debug.framebind.renderer") cat "$p/prop" ;;
  "shell setprop debug.framebind.renderer "*) if [ "$4" = "'"''"'" ]; then : >"$p/prop"; else printf "%s\n" "$4" >"$p/prop"; fi ;;
  "shell settings get secure "*) cat "$p/$5" ;;
  "shell pm path "*) if [ -e "$p/app-$4" ]; then echo "package:/data/app/$4"; else exit 1; fi ;;
  "shell dumpsys package dev.framebind.gallery") printf "    lastUpdateTime=2026-12-26 10:00:00\r\n" ;;
  "shell date "*) printf "12-26 10:00:00.000\r\n" ;;
  "shell am force-stop dev.framebind.gallery") rm -f "$p/pid" ;;
  "shell am force-stop dev.framebind.accessibilitycheck") ;;
  "shell am start -W -n dev.framebind.gallery/.MainActivity") echo 4242 >"$p/pid" ;;
  "shell pidof dev.framebind.gallery") cat "$p/pid" ;;
  "install "*) if [ -n "${FAKE_INSTALL_FAILS:-}" ]; then echo "INSTALL_FAILED"; exit 1; fi; : >"$p/app-dev.framebind.accessibilitycheck" ;;
  "uninstall dev.framebind.accessibilitycheck") if [ -n "${FAKE_UNINSTALL_FAILS:-}" ]; then exit 1; fi; rm -f "$p/app-dev.framebind.accessibilitycheck" ;;
  "shell am instrument "*)
    printf "%s at %s\n" "$8" "$(cat "$p/prop")" >>"$p/parts"
    if [ -n "${FAKE_PHONE_LEAVES:-}" ]; then : >"$p/gone"; exit 1; fi
    if [ -n "${FAKE_GALLERY_DIES:-}" ]; then rm -f "$p/pid"; fi
    if [ -n "${FAKE_HANGS:-}" ]; then sleep 30; fi
    cat "$p/part-$8" ;;
  "logcat -d -T 12-26 10:00:00.000 -s Framebind:I") cat "$p/framebind-log" ;;
  "logcat -b crash -d -T 12-26 10:00:00.000") cat "$p/crash-log" ;;
  *) printf "%s\n" "$*" >>"$p/unexpected"; exit 1 ;;
esac'

fresh_phone() {
  local part name
  rm -rf "$phone"
  mkdir "$phone"
  printf 'serial 1\tdevice\n' >"$phone/devices"
  : >"$phone/prop"
  : >"$phone/framebind-log"
  : >"$phone/crash-log"
  : >"$phone/app-dev.framebind.gallery"
  echo 0 >"$phone/accessibility_enabled"
  echo null >"$phone/touch_exploration_enabled"
  for part in "fields:$CHECKS_FIELDS" "list:$CHECKS_LIST"; do
    for name in ${part#*:}; do status_line "ok $name fine"; done >"$phone/part-${part%%:*}"
    ended >>"$phone/part-${part%%:*}"
  done
}
# Runs the script on the fake phone; sets out and code. Settings go in front, as VAR=value words.
run() {
  code=0
  out="$(env -u ANDROID_SERIAL -u A11Y_CHECK_SOURCE_ONLY PATH="$bin:$PATH" JAVA_HOME="$scratch/jdk" \
    ANDROID_HOME="$scratch/sdk" TMPDIR="$scratch/tmp" FAKE_PHONE="$phone" "$@" 2>&1)" || code=$?
}
# What every run must leave: the check app gone, the property empty, no folder of its own.
left_clean() {
  eq "$1: the check app is gone" "$([ -e "$phone/app-dev.framebind.accessibilitycheck" ] && echo there || echo gone)" gone
  eq "$1: the renderer property is empty" "$(command cat "$phone/prop")" ""
  eq "$1: the gallery is stopped" "$([ -e "$phone/pid" ] && echo runs || echo stopped)" stopped
  eq "$1: no folder is left" "$(ls "$scratch/tmp")" ""
  eq "$1: no unknown adb call" "$(command cat "$phone/unexpected" 2>/dev/null || true)" ""
}

fresh_phone
run "$script"
eq "a good run exits 0" "$code" 0
has "a good run: summary" "$out" "SUMMARY a11y-check: 27 ok, 0 failed, 0 not possible on this phone"
has "a good run: restored" "$out" "restored: check app uninstalled"
eq "each part runs on its page" "$(command cat "$phone/parts")" $'fields at report=0,open=fields\nlist at report=0,open=list'
lacks "the log is never cleared" "$(command cat "$phone/log")" "logcat -c"
has "the key's password is read from a file" "$(command cat "$phone/apksigner")" "--ks-pass file:"
has "keytool reads the password from a file" "$(command cat "$phone/keytool")" "-storepass:file"
left_clean "a good run"

fresh_phone
: >"$phone/app-dev.framebind.accessibilitycheck"
run "$script"
eq "a leftover check app is replaced" "$code" 0
has "a leftover check app is uninstalled first" "$(grep -E '^(un)?install' "$phone/log" | head -n 1)" "uninstall"

fresh_phone
{ status_line "FAIL list-window the gallery is not the window in front"; ended; } >"$phone/part-list"
run "$script"
eq "a failed check exits 1" "$code" 1
has "a failed check: its line" "$out" "FAIL list-window the gallery is not the window in front"
has "a failed check: the ones that never came" "$out" "FAIL click-checkbox did not report"
left_clean "a failed check"

fresh_phone
sed -i.bak 's/ok hit-test fine/SKIP hit-test Android did not turn touch exploration on/' "$phone/part-fields"
run "$script"
eq "a check the phone cannot run does not fail" "$code" 0
has "a check the phone cannot run is counted" "$out" "26 ok, 0 failed, 1 not possible"

fresh_phone
printf '%s\n' "E Framebind: a11y_error=nativeA11yNodeInfo private words" "I Framebind: other words" >"$phone/framebind-log"
printf '%s\n' "E AndroidRuntime: Process: dev.framebind.gallery, PID: 7" "E AndroidRuntime: message words" >"$phone/crash-log"
run "$script"
eq "an error in the log exits 1" "$code" 1
has "an error in the log: the count" "$out" "FAIL app-log 1 crashes"
has "an error in the log: the entry" "$out" "log: 1 a11y_error=nativeA11yNodeInfo"
lacks "an error in the log: nothing else of the log" "$out" "words"

fresh_phone
run FAKE_GALLERY_DIES=1 "$script"
eq "a gallery that ends exits 1" "$code" 1
has "a gallery that ends: its line" "$out" "FAIL fields-process"

# A call that hangs is stopped at its limit (the script's own adb function, with a limit of 1 s).
fresh_phone
hung=0
SECONDS=0
FAKE_PHONE="$phone" FAKE_HANGS=1 PATH="$bin:$PATH" LIMIT_S=1 \
  adb shell am instrument -w -r -e part fields x >/dev/null 2>&1 || hung=$?
eq "a call that hangs fails" "$([ "$hung" != 0 ] && echo failed || echo passed)" failed
eq "a call that hangs ends at its limit" "$([ "$SECONDS" -lt 10 ] && echo soon || echo late)" soon

fresh_phone
run FAKE_PHONE_LEAVES=1 "$script"
eq "a phone that leaves exits 1" "$code" 1
has "a phone that leaves: said" "$out" "warning: not restored: the phone does not answer"
lacks "a phone that leaves: no false word" "$out" "restored: check app uninstalled"
eq "a phone that leaves: no folder is left" "$(ls "$scratch/tmp")" ""

fresh_phone
run FAKE_UNINSTALL_FAILS=1 "$script"
eq "an uninstall that fails exits 1" "$code" 1
has "an uninstall that fails: said" "$out" "the check app is still installed"

fresh_phone
echo 1 >"$phone/accessibility_enabled"
run "$script"
eq "a setting that was on is left alone" "$code $(command cat "$phone/accessibility_enabled")" "0 1"
lacks "no setting is written" "$(command cat "$phone/log")" "settings put"

# A refusal before the phone is touched: nothing is installed, stopped or set.
refused() {
  eq "$1: exits 1" "$code" 1
  has "$1: said" "$out" "$2"
  lacks "$1: nothing installed" "$(command cat "$phone/log" 2>/dev/null || true)" "install "
  lacks "$1: nothing set" "$(command cat "$phone/log" 2>/dev/null || true)" "setprop"
  lacks "$1: nothing stopped" "$(command cat "$phone/log" 2>/dev/null || true)" "force-stop"
  eq "$1: no folder is left" "$(ls "$scratch/tmp")" ""
}
fresh_phone
: >"$phone/devices"
run "$script"
refused "no phone" "no device connected"
fresh_phone
printf 'serial 2\tdevice\n' >>"$phone/devices"
run "$script"
refused "two phones" "more than one device"
fresh_phone
run FAKE_SDK=29 "$script"
refused "an old Android" "the check needs 30"
fresh_phone
rm "$phone/app-dev.framebind.gallery"
run "$script"
refused "no gallery" "is not installed"
fresh_phone
echo "open=s6" >"$phone/prop"
run "$script"
refused "a property left by another session" "holds a value"
eq "a property left by another session stays" "$(command cat "$phone/prop")" "open=s6"
fresh_phone
run FAKE_JAVAC_FAILS=1 "$script"
refused "a check app that does not compile" "javac says no"
fresh_phone
run FAKE_JDK=11.0.2 "$script"
refused "an old JDK" "no JDK 17"

fresh_phone
run FAKE_INSTALL_FAILS=1 "$script"
eq "a refused install exits 1" "$code" 1
has "a refused install: the phone's words" "$out" "INSTALL_FAILED"
left_clean "a refused install"

fresh_phone
run "$script" --build-only
eq "--build-only exits 0" "$code" 0
eq "--build-only calls no adb" "$([ -e "$phone/log" ] && echo called || echo none)" none
run "$script" --nonsense
eq "an unknown argument exits 2" "$code" 2

if [ "$failures" -gt 0 ]; then
  echo "$failures failed" >&2
  exit 1
fi
echo "all passed"
