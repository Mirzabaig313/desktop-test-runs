#!/usr/bin/env bash
# Checks the gallery's accessibility on a connected phone: asks what a screen reader asks and
# performs its actions, with no screen reader on. Run it after a change to vendor/accesskit_android,
# to `jni` or to the code that calls them. Prints one line per check and exits 1 when one fails.
#
# Usage: a11y-check.sh               check the installed gallery (the phone awake and unlocked)
#        a11y-check.sh --build-only  compile and sign the check app; touches no phone
#
# Needs a JDK 17 or later and the Android SDK (sdk.dir in android/local.properties, else
# ANDROID_HOME, else ~/Library/Android/sdk). With more than one device attached,
# ANDROID_SERIAL=<serial> selects the phone.
#
# Builds the instrumentation app in scripts/a11y-check/, signs it with a throwaway key, installs it,
# runs it on the Fields page and on the List and Widgets pages, and uninstalls it. It reports check
# names, fixed words and numbers, never a text from the screen.
#
# On every exit it clears debug.framebind.renderer, which must be empty at the start, removes the
# check app, checks that touch exploration is off again and stops the gallery.
# Tests: scripts/a11y-check-test.sh.
set -euo pipefail

scripts_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=scripts/measure.sh
MEASURE_SOURCE_ONLY=1 source "$scripts_dir/measure.sh" debug

GALLERY="dev.framebind.gallery"
CHECK_APP="dev.framebind.accessibilitycheck"
RENDERER_PROP="debug.framebind.renderer"
MIN_SDK=30
# The checks of each part in the order AccessibilityCheck.java reports them.
CHECKS_FIELDS="fields-window tree-size tree-ends tree-roles tree-bounds tree-links reader-focus refused-click hit-test input-focus event-text set-selection move-by-character refused-selection password-masked event-no-password click-button set-progress"
CHECKS_LIST="list-window list-collection refused-scroll scroll-forward scroll-back click-checkbox"
# In seconds. The check app stops itself after 40 s a part, so this one is for an app that hangs.
PART_LIMIT_S=48
CALL_LIMIT_S=10
INSTALL_LIMIT_S=30

fail() {
  echo "error: $1" >&2
  exit 1
}

# The alarm outlives the exec, so it ends an adb call that hangs.
adb() {
  perl -e 'alarm shift; exec @ARGV or exit 127' "${LIMIT_S:-$CALL_LIMIT_S}" adb "$@" </dev/null
}

# Turns `am instrument -r` output on stdin into "<ok|FAIL|SKIP> <name> <detail>" lines, in the order
# of the names in $1. A missing, unexpected or repeated name is a FAIL, and so is an unknown status.
parse_checks() {
  tr -d '\r' | LC_ALL=C awk -v names="$1" '
    BEGIN { n = split(names, want, " "); for (i = 1; i <= n; i++) known[want[i]] = 1 }
    /^INSTRUMENTATION_CODE: -1$/ { ended = 1 }
    index($0, "INSTRUMENTATION_STATUS: check=") == 1 {
      line = substr($0, length("INSTRUMENTATION_STATUS: check=") + 1)
      split(line, word, " ")
      status = word[1]; name = word[2]
      detail = substr(line, length(status) + length(name) + 3)
      gsub(/[^A-Za-z0-9 .,()-]/, "?", detail)
      if (!(name in known)) { strange++; next }
      if (name in got) { status = "FAIL"; detail = "reported twice" }
      if (status != "ok" && status != "FAIL" && status != "SKIP") { status = "FAIL"; detail = "no status" }
      got[name] = status " " name " " substr(detail, 1, 100)
    }
    END {
      why = ended ? "did not report" : "did not run, the check app ended early"
      for (i = 1; i <= n; i++) print ((want[i] in got) ? got[want[i]] : "FAIL " want[i] " " why)
      if (strange) print "FAIL unknown-checks " strange " reported"
    }'
}

# Caught failures in the gallery's log on stdin: the kind and the entry, never the rest of the line.
parse_app_errors() {
  LC_ALL=C grep -oE '(a11y_error|panic|panic_at)=[A-Za-z0-9_./:-]+' || true
}

# Counts the gallery's Java and native crashes in the crash buffer on stdin.
count_crashes() {
  LC_ALL=C grep -cE "(Process: ${GALLERY//./\\.}(,|[[:space:]]*\$)|>>> ${GALLERY//./\\.} <<<)" || true
}

# Reads local.properties as build-android.sh does.
find_sdk() {
  local properties="$scripts_dir/../android/local.properties" found=""
  if [ -f "$properties" ]; then
    found="$(awk -v key=sdk.dir '
      {
        line = $0
        sub(/^[ \t]+/, "", line)
        eq = index(line, "=")
        if (eq == 0) next
        k = substr(line, 1, eq - 1)
        sub(/[ \t]+$/, "", k)
        if (k != key) next
        v = substr(line, eq + 1)
        sub(/^[ \t]+/, "", v)
        sub(/[ \t\r]+$/, "", v)
        value = v
      }
      END { print value }
    ' "$properties")"
  fi
  found="${found:-${ANDROID_HOME:-}}"
  if [ -z "$found" ]; then found="$HOME/Library/Android/sdk"; fi
  if [ ! -d "$found" ]; then fail "no Android SDK: set ANDROID_HOME"; fi
  printf '%s\n' "$found"
}

# The newest entry of folder $1 named $2 and a version ("36.0.0", "android-36").
newest() {
  local entry best=""
  for entry in "$1/$2"[0-9]*; do
    case "${entry##*/}" in *[!0-9.a-z-]* | *rc*) continue ;; esac
    if [ ! -d "$entry" ]; then continue; fi
    if [ -z "$best" ] || [ "$(printf '%s\n%s\n' "${best##*/"$2"}" "${entry##*/"$2"}" | sort -t. -k1,1n -k2,2n -k3,3n | tail -n 1)" = "${entry##*/"$2"}" ]; then
      best="$entry"
    fi
  done
  printf '%s\n' "$best"
}

# d8 and apksigner look for java on the PATH too.
use_jdk() {
  local major
  if [ -z "${JAVA_HOME:-}" ] && [ -x /usr/libexec/java_home ]; then
    JAVA_HOME="$(/usr/libexec/java_home -v 17+ 2>/dev/null || true)"
  fi
  if [ -n "${JAVA_HOME:-}" ]; then
    export JAVA_HOME
    PATH="$JAVA_HOME/bin:$PATH"
  fi
  major="$(javac -version 2>&1 | sed -n 's/^javac \([0-9][0-9]*\).*/\1/p')" || major=""
  if [ -z "$major" ] || [ "$major" -lt 17 ]; then fail "no JDK 17 or later: set JAVA_HOME"; fi
}

# Leaves the signed app in $work/check.apk. A tool's output is shown only when it fails.
build_check_app() {
  local sdk tools platform jar
  sdk="$(find_sdk)"
  tools="$(newest "$sdk/build-tools" "")"
  platform="$(newest "$sdk/platforms" "android-")"
  jar="$platform/android.jar"
  if [ -z "$tools" ] || [ ! -f "$jar" ]; then fail "the SDK has no build-tools or no platform"; fi
  use_jdk
  mkdir "$work/classes" "$work/dex"
  step javac -Xlint:all,-options -Werror -source 11 -target 11 -encoding UTF-8 -classpath "$jar" \
    -d "$work/classes" "$scripts_dir"/a11y-check/*.java
  step jar --create --file "$work/classes.jar" -C "$work/classes" .
  step "$tools/d8" --release --min-api "$MIN_SDK" --lib "$jar" --output "$work/dex" "$work/classes.jar"
  step "$tools/aapt2" link --manifest "$scripts_dir/a11y-check/AndroidManifest.xml" -I "$jar" \
    --min-sdk-version "$MIN_SDK" --target-sdk-version "${platform##*android-}" -o "$work/plain.apk"
  step zip -q -j "$work/plain.apk" "$work/dex/classes.dex"
  step "$tools/zipalign" -f 4 "$work/plain.apk" "$work/aligned.apk"
  # A key for this run alone. Its password goes through a file to stay off the command line.
  od -An -N16 -tx1 /dev/urandom | tr -d ' \n' >"$work/pass"
  step keytool -genkeypair -keystore "$work/key.p12" -storetype PKCS12 -storepass:file "$work/pass" \
    -alias check -keyalg EC -groupname secp256r1 -validity 2 -dname "CN=Framebind accessibility check"
  step "$tools/apksigner" sign --ks "$work/key.p12" --ks-pass "file:$work/pass" \
    --out "$work/check.apk" "$work/aligned.apk"
}

step() {
  if ! "$@" >"$work/step.log" 2>&1; then
    command cat "$work/step.log" >&2
    fail "${1##*/} failed"
  fi
}

is_installed() {
  local path
  path="$(adb shell pm path "$1" 2>/dev/null)" || return 1
  case "$path" in package:*) return 0 ;; *) return 1 ;; esac
}

secure_setting() {
  adb shell settings get secure "$1" | tr -d '\r'
}

READER_SETTINGS="accessibility_enabled touch_exploration_enabled"
SETTINGS_BEFORE=""
reader_settings() {
  local name values=""
  for name in $READER_SETTINGS; do values="$values$(secure_setting "$name") "; done
  printf '%s' "$values"
}

# Android writes a 0 where nothing was set, so "null" and "0" both mean off.
settings_are_back() {
  local now
  now="$(reader_settings)" || return 1
  [ "${now//null/0}" = "${SETTINGS_BEFORE//null/0}" ]
}

PROP_SET=0
TOUCHED=0
work=""
cleanup() {
  local status=$? i kept=""
  trap '' INT TERM HUP
  if [ "$TOUCHED" = 1 ]; then
    # A phone that is gone answers nothing, which must not read as "nothing is left on it".
    if ! adb shell true >/dev/null 2>&1; then kept="$kept; the phone does not answer"; fi
    adb shell am force-stop "$CHECK_APP" >/dev/null 2>&1 || true
    adb shell am force-stop "$GALLERY" >/dev/null 2>&1 || kept="$kept; the gallery may still run"
    LIMIT_S="$INSTALL_LIMIT_S" adb uninstall "$CHECK_APP" >/dev/null 2>&1 || true
    if is_installed "$CHECK_APP"; then kept="$kept; the check app is still installed (adb uninstall $CHECK_APP)"; fi
    if [ "$PROP_SET" = 1 ]; then
      adb shell setprop "$RENDERER_PROP" "''" >/dev/null 2>&1 || true
      if [ "$(adb shell getprop "$RENDERER_PROP" 2>/dev/null | tr -d '\r' || echo unread)" != "" ]; then
        kept="$kept; $RENDERER_PROP is still set ($(manual_setprop_command "$RENDERER_PROP" ""))"
      fi
    fi
    # Android turns the two settings back once it sees the check app gone.
    for ((i = 0; i < 5; i++)); do
      if settings_are_back 2>/dev/null; then break; fi
      sleep 1
    done
    if [ "$i" = 5 ]; then kept="$kept; accessibility settings are not as before (they were: $SETTINGS_BEFORE for $READER_SETTINGS)"; fi
    if [ -n "$kept" ]; then
      echo "warning: not restored${kept/;/:}" >&2
      if [ "$status" = 0 ]; then status=1; fi
    else
      echo "restored: check app uninstalled, renderer property empty, accessibility settings as before; gallery stopped" >&2
    fi
  fi
  if [ -n "$work" ]; then rm -rf "$work"; fi
  exit "$status"
}

require_phone() {
  local devices sdk value
  devices="$(attached_devices)"
  if [ -z "$devices" ]; then fail "no device connected (adb devices lists none)"; fi
  if [ -z "${ANDROID_SERIAL:-}" ] && [ "$(wc -l <<<"$devices" | tr -d ' ')" -gt 1 ]; then
    fail "more than one device attached; set ANDROID_SERIAL"
  fi
  sdk="$(adb shell getprop ro.build.version.sdk | tr -d '\r')"
  case "$sdk" in "" | *[!0-9]*) fail "could not read the phone's Android version" ;; esac
  if [ "$sdk" -lt "$MIN_SDK" ]; then fail "the phone has API $sdk; the check needs $MIN_SDK"; fi
  if ! is_installed "$GALLERY"; then
    fail "$GALLERY is not installed; build it with scripts/build-android.sh and install it first"
  fi
  value="$(adb shell getprop "$RENDERER_PROP" | tr -d '\r')"
  if [ -n "$value" ]; then
    fail "$RENDERER_PROP holds a value, left by an earlier session; clear it first ($(manual_setprop_command "$RENDERER_PROP" ""))"
  fi
  SETTINGS_BEFORE="$(reader_settings)"
  # The install time tells an old gallery from the one just built.
  echo "phone API $sdk; gallery $(adb shell dumpsys package "$GALLERY" | tr -d '\r' | sed -n 's/^ *lastUpdateTime=\([0-9: -]*\)$/installed \1/p' | head -n 1)"
}

gallery_pid() {
  adb shell pidof "$GALLERY" 2>/dev/null | tr -d '\r' || true
}

# Opens the gallery on page $2, runs part $1 with the checks $3 and adds its lines to $work/results.
run_part() {
  local out="$work/part-$1" pid
  adb shell am force-stop "$GALLERY"
  # HyperOS 4 (Android 17) does not deliver Back to an app started right after it was stopped in
  # front.
  sleep 1
  PROP_SET=1
  adb shell setprop "$RENDERER_PROP" "report=0,open=$2"
  adb shell am start -W -n "$GALLERY/.MainActivity" >/dev/null
  pid="$(gallery_pid)"
  LIMIT_S="$PART_LIMIT_S" adb shell am instrument -w -r -e part "$1" "$CHECK_APP/.AccessibilityCheck" \
    >"$out" 2>/dev/null || true
  parse_checks "$3" <"$out" >>"$work/results"
  if [ -n "$pid" ] && [ "$(gallery_pid)" = "$pid" ]; then
    echo "ok $1-process the gallery's process lived through the part" >>"$work/results"
  else
    echo "FAIL $1-process the gallery's process ended or never started" >>"$work/results"
  fi
}

# Reports caught failures and crashes in the phone's log since phone time $1.
check_log() {
  local errors crashes line
  if ! adb logcat -d -T "$1" -s Framebind:I >"$work/log" 2>/dev/null ||
    ! adb logcat -b crash -d -T "$1" >"$work/crash" 2>/dev/null; then
    echo "FAIL app-log could not be read" >>"$work/results"
    return 0
  fi
  errors="$(parse_app_errors <"$work/log" | sort | uniq -c)"
  crashes="$(count_crashes <"$work/crash")"
  if [ -z "$errors" ] && [ "$crashes" = 0 ]; then
    echo "ok app-log no a11y_error, no panic, no crash" >>"$work/results"
    return 0
  fi
  echo "FAIL app-log $crashes crashes, and the lines below" >>"$work/results"
  while read -r line; do
    if [ -n "$line" ]; then echo "  log: $line" >>"$work/results"; fi
  done <<<"$errors"
}

summary() {
  local passed failed skipped
  command cat "$work/results"
  passed="$(grep -c '^ok ' "$work/results" || true)"
  failed="$(grep -c '^FAIL ' "$work/results" || true)"
  skipped="$(grep -c '^SKIP ' "$work/results" || true)"
  echo "SUMMARY a11y-check: $passed ok, $failed failed, $skipped not possible on this phone"
  [ "$failed" = 0 ]
}

# `exit 0` runs only when the script is not sourced and `return` fails.
# shellcheck disable=SC2317
if [ "${A11Y_CHECK_SOURCE_ONLY:-}" = "1" ]; then return 0 2>/dev/null || exit 0; fi

case "$#:${1:-}" in
  0: | 1:--build-only) ;;
  *)
    echo "usage: $0 [--build-only]" >&2
    exit 2
    ;;
esac

umask 077
work="$(mktemp -d "${TMPDIR:-/tmp}/a11y-check.XXXXXX")"
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP

if [ "${1:-}" = "--build-only" ]; then
  build_check_app
  echo "ok build ($(wc -c <"$work/check.apk" | tr -d ' ') bytes)"
  exit 0
fi

require_phone
build_check_app
: >"$work/results"
started="$(adb shell "date '+%m-%d %H:%M:%S.000'" | tr -d '\r')"
TOUCHED=1
# A check app left by a killed run has another key, which would refuse the install.
if is_installed "$CHECK_APP"; then LIMIT_S="$INSTALL_LIMIT_S" adb uninstall "$CHECK_APP" >/dev/null; fi
if ! LIMIT_S="$INSTALL_LIMIT_S" adb install "$work/check.apk" >"$work/step.log" 2>&1; then
  command cat "$work/step.log" >&2
  fail "the phone did not install the check app"
fi
run_part fields fields "$CHECKS_FIELDS"
run_part list list "$CHECKS_LIST"
check_log "$started"
summary
