#!/usr/bin/env bash
# Asks the gallery on a connected phone what a screen reader asks, and performs a screen reader's
# actions, with no screen reader on. For a change of the Android accessibility adapter
# (vendor/accesskit_android), of `jni` or of the code that calls them: only a device shows that
# every JNI call still works. Prints one line for each check and exits 1 when one fails.
#
# Usage: a11y-check.sh               check the gallery that is installed (the phone awake and unlocked)
#        a11y-check.sh --build-only  compile and sign the check app; touches no phone
#
# It compiles the small instrumentation app in scripts/a11y-check/ with the SDK's own tools (JDK 17
# or later; sdk.dir in the framework's android/local.properties, else ANDROID_HOME, else
# ~/Library/Android/sdk), signs it with a key made for this run, installs it, runs it twice (the
# gallery's Fields page, then its List and Widgets pages) and uninstalls it. The app reads the
# screen through UiAutomation, acts only while the gallery's window is in front, and reports names
# from CHECKS_* below, fixed words and numbers, never a text from the screen.
#
# What it changes on the phone, and puts back on every exit: debug.framebind.renderer (it must be
# empty before), the check app (uninstalled), touch exploration (on for about a second, by the
# check app; Android turns it off when that app ends). The gallery is stopped. The phone's log is
# read from the start of the run and never cleared.
#
# With more than one device attached, ANDROID_SERIAL=<serial> selects the phone.
# Tests: scripts/a11y-check-test.sh (stub tools, no device).
set -euo pipefail

scripts_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# measure.sh's helpers are reused (attached_devices, manual_setprop_command, focus_is).
# shellcheck source=scripts/measure.sh
MEASURE_SOURCE_ONLY=1 source "$scripts_dir/measure.sh" debug

GALLERY="dev.framebind.gallery"
CHECK_APP="dev.framebind.accessibilitycheck"
RENDERER_PROP="debug.framebind.renderer"
MIN_SDK=30
# Every check of a part, in order: the names in AccessibilityCheck.java. One that does not report
# is a failure.
CHECKS_FIELDS="fields-window tree-size tree-ends tree-roles tree-bounds tree-links reader-focus refused-click hit-test input-focus event-text set-selection move-by-character refused-selection password-masked event-no-password click-button set-progress"
CHECKS_LIST="list-window list-collection refused-scroll scroll-forward scroll-back click-checkbox"
# Limits in seconds. The check app stops itself after 40 s a part; this one is for an app that hangs.
PART_LIMIT_S=48
CALL_LIMIT_S=10
INSTALL_LIMIT_S=30

fail() {
  echo "error: $1" >&2
  exit 1
}

# Every adb call ends at a limit: the alarm outlives the exec and stops adb.
adb() {
  perl -e 'alarm shift; exec @ARGV or exit 127' "${LIMIT_S:-$CALL_LIMIT_S}" adb "$@" </dev/null
}

# --- Reading the output (tested without a device) ---

# The checks of a part from `am instrument -r` output on stdin, as "<ok|FAIL|SKIP> <name> <detail>"
# lines in the order of $1, the names expected. A name that never came is a FAIL, and so are one
# that is not expected, one that came twice and a status that is none of the three. A detail keeps
# plain characters only.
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

# The lines of the gallery's log (tag Framebind) on stdin that name a caught failure: the kind and
# the entry only, never the rest of the line.
parse_app_errors() {
  LC_ALL=C grep -oE '(a11y_error|panic|panic_at)=[A-Za-z0-9_./:-]+' || true
}

# The number of crashes of the gallery in the crash buffer on stdin, Java's and native.
count_crashes() {
  LC_ALL=C grep -cE "(Process: ${GALLERY//./\\.}(,|[[:space:]]*\$)|>>> ${GALLERY//./\\.} <<<)" || true
}

# --- Building the check app ---

# The Android SDK's folder: the same file, key and order as build-android.sh, whose
# manifest_value reads a `key = value` line this way (the last one wins).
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

# The newest entry of folder $1 whose name is $2 and a version ("36.0.0", "android-36").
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

# Puts a JDK 17 or later first on the PATH, where d8 and apksigner look for java too.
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

# Builds and signs the check app as $work/check.apk. A tool's output is shown only when it fails.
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
  # The key is for this run alone and goes with the folder; its password never reaches a command line.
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

# --- The phone ---

is_installed() {
  local path
  path="$(adb shell pm path "$1" 2>/dev/null)" || return 1
  case "$path" in package:*) return 0 ;; *) return 1 ;; esac
}

# One secure setting of accessibility ("null" when it is not set).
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

# "null" and "0" both mean off: Android writes a 0 where nothing was.
settings_are_back() {
  local now
  now="$(reader_settings)" || return 1
  [ "${now//null/0}" = "${SETTINGS_BEFORE//null/0}" ]
}

PROP_SET=0
TOUCHED=0
work=""
# Runs however the script ends: puts the phone back, says what it could not, removes the folder.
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
  # The time tells an old gallery from the one just built.
  echo "phone API $sdk; gallery $(adb shell dumpsys package "$GALLERY" | tr -d '\r' | sed -n 's/^ *lastUpdateTime=\([0-9: -]*\)$/installed \1/p' | head -n 1)"
}

gallery_pid() {
  adb shell pidof "$GALLERY" 2>/dev/null | tr -d '\r' || true
}

# Starts the gallery on the page $2 and runs part $1, whose checks are $3. Its lines go to
# $work/results.
run_part() {
  local out="$work/part-$1" pid
  adb shell am force-stop "$GALLERY"
  # HyperOS 4 (Android 17) loses the Back of an app started right after it was stopped in front: the app
  # is left and never asked. A native Compose app shows the same (2026-12-26).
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

# The gallery's own log since phone time $1: caught failures and crashes.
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

# A false positive on `exit 0`: it runs when the script is not sourced and `return` fails.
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
# One left by a run that was killed has another key, which would refuse the install.
if is_installed "$CHECK_APP"; then LIMIT_S="$INSTALL_LIMIT_S" adb uninstall "$CHECK_APP" >/dev/null; fi
if ! LIMIT_S="$INSTALL_LIMIT_S" adb install "$work/check.apk" >"$work/step.log" 2>&1; then
  command cat "$work/step.log" >&2
  fail "the phone did not install the check app"
fi
run_part fields fields "$CHECKS_FIELDS"
run_part list list "$CHECKS_LIST"
check_log "$started"
summary
