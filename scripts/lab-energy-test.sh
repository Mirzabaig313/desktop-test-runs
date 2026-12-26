#!/usr/bin/env bash
# Tests lab-energy.sh without Gradle, gcloud or a device: the argument handling, the printed
# command and the run path (a stub gradlew and a stub gcloud log their arguments), and the
# probe's step scripts (android/lab-energy/src/androidTest/assets/) against stub phone commands,
# which checks that they write their files and print only `word=number` lines, the only lines
# the probe logs.
# Usage: scripts/lab-energy-test.sh (exits non-zero when a case fails)
# The stubs are written with printf from single-quoted text on purpose: their variables expand
# when a stub runs, not here.
# shellcheck disable=SC2016
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
assets="$here/../android/lab-energy/src/androidTest/assets"
work="$(mktemp -d "${TMPDIR:-/tmp}/lab-energy-test.XXXXXX")"
work="$(cd "$work" && pwd)"
trap 'rm -rf "$work"' EXIT

failures=0
check() {
  local name="$1" actual="$2" expected="$3"
  if [ "$actual" = "$expected" ]; then
    echo "ok   $name"
  else
    echo "FAIL $name"
    echo "  expected: $expected"
    echo "  actual:   $actual"
    failures=$((failures + 1))
  fi
}

# A Gradle root with the three APKs in place and a stub gradlew that logs its arguments.
android="$work/android"
mkdir -p "$android/gallery/build/outputs/apk/release" \
  "$android/lab-energy/build/outputs/apk/debug" \
  "$android/lab-energy/build/outputs/apk/androidTest/debug" "$work/log" "$work/bin" "$work/empty"
compose_apk="$work/benchmarks/android-compose/app/build/outputs/apk/release/app-release.apk"
flutter_apk="$work/benchmarks/android-flutter/build/app/outputs/flutter-apk/app-arm64-v8a-release.apk"
mkdir -p "$(dirname "$compose_apk")" "$(dirname "$flutter_apk")"
: >"$compose_apk"
: >"$flutter_apk"
: >"$android/gallery/build/outputs/apk/release/gallery-release.apk"
: >"$android/lab-energy/build/outputs/apk/debug/lab-energy-debug.apk"
: >"$android/lab-energy/build/outputs/apk/androidTest/debug/lab-energy-debug-androidTest.apk"
printf '%s\n' '#!/usr/bin/env bash' 'printf "%s\n" "$*" >>"$STUB_LOG/gradle"' >"$android/gradlew"
chmod +x "$android/gradlew"
printf '%s\n' '#!/usr/bin/env bash' 'printf "%s\n" "$*" >>"$STUB_LOG/gcloud"' >"$work/bin/gcloud"
chmod +x "$work/bin/gcloud"

export STUB_LOG="$work/log"
export LAB_ENERGY_ANDROID_DIR="$android"
export LAB_ENERGY_STAMP="2026-11-30-120000"
script="$here/lab-energy.sh"

run_script() { # prints "<exit> <stdout>" and leaves stderr in $work/err
  local out code=0
  out="$("$script" "$@" 2>"$work/err")" || code=$?
  printf '%s|%s' "$code" "$out"
}

expected_command="gcloud firebase test android run --type instrumentation"
expected_command+=" --app $android/lab-energy/build/outputs/apk/debug/lab-energy-debug.apk"
expected_command+=" --test $android/lab-energy/build/outputs/apk/androidTest/debug/lab-energy-debug-androidTest.apk"
expected_command+=" --additional-apks $android/gallery/build/outputs/apk/release/gallery-release.apk"
expected_command+=" --device model=shiba,version=36 --timeout 10m"
expected_command+=" --directories-to-pull /sdcard/Download"
expected_command+=" --results-dir framebind-lab-energy-probe-2026-11-30-120000"

check "prints the command" "$(run_script --no-build)" "0|$expected_command"
check "no build skips gradle" "$(test -e "$work/log/gradle" && echo built || echo none)" "none"
check "no project flag" "$(run_script --no-build | grep -c -e '--project' || true)" "0"

run_script >/dev/null
check "build runs the two Gradle tasks" "$(command cat "$work/log/gradle")" \
  ":lab-energy:assembleDebug :lab-energy:assembleDebugAndroidTest"
check "no gcloud call without --run" "$(test -e "$work/log/gcloud" && echo called || echo none)" "none"

PATH="$work/bin:$PATH" run_script --no-build --run >/dev/null
check "--run passes the printed arguments to gcloud" "$(command cat "$work/log/gcloud")" \
  "${expected_command#gcloud }"

expected_probe2="${expected_command/ --timeout/ --environment-variables probe=2 --timeout}"
expected_probe2="${expected_probe2/probe-2026/probe2-2026}"
check "probe 2 prints its command" "$(run_script --no-build --probe 2)" "0|$expected_probe2"
check "probe 1 by name is the default" "$(run_script --no-build --probe 1)" "0|$expected_command"
PATH="$work/bin:$PATH" run_script --no-build --probe 2 --run >/dev/null
check "--probe 2 --run passes its arguments to gcloud" "$(tail -n 1 "$work/log/gcloud")" \
  "${expected_probe2#gcloud }"
check "--probe needs a value" "$(run_script --no-build --probe | cut -d'|' -f1)" "2"
check "--probe 13 is refused" "$(run_script --no-build --probe 13 | cut -d'|' -f1)" "2"

# Probe 3: the twins' APKs join the gallery's, the timeout is 30 minutes.
expected_probe3="gcloud firebase test android run --type instrumentation"
expected_probe3+=" --app $android/lab-energy/build/outputs/apk/debug/lab-energy-debug.apk"
expected_probe3+=" --test $android/lab-energy/build/outputs/apk/androidTest/debug/lab-energy-debug-androidTest.apk"
expected_probe3+=" --additional-apks $android/gallery/build/outputs/apk/release/gallery-release.apk"
expected_probe3+=",$compose_apk,$flutter_apk"
expected_probe3+=" --device model=shiba,version=36 --environment-variables probe=3 --timeout 30m"
expected_probe3+=" --directories-to-pull /sdcard/Download"
expected_probe3+=" --results-dir framebind-lab-energy-probe3-2026-11-30-120000"
check "probe 3 prints its command" "$(run_script --no-build --probe 3)" "0|$expected_probe3"
expected_probe4="${expected_probe3/probe=3/probe=4}"
expected_probe4="${expected_probe4/probe3-2026/probe4-2026}"
check "probe 4 prints its command" "$(run_script --no-build --probe 4)" "0|$expected_probe4"
PATH="$work/bin:$PATH" run_script --no-build --probe 4 --run >/dev/null
check "--probe 4 --run passes its arguments to gcloud" "$(tail -n 1 "$work/log/gcloud")" \
  "${expected_probe4#gcloud }"
check "probe 4 refuses a missing twin APK" \
  "$(run_script --no-build --probe 4 --flutter "$work/none.apk" | cut -d'|' -f1)" "1"
# Probe 7 needs the gallery only: no twin APKs in the command, no refusal for their absence, and a
# 20-minute timeout.
expected_probe7="gcloud firebase test android run --type instrumentation"
expected_probe7+=" --app $android/lab-energy/build/outputs/apk/debug/lab-energy-debug.apk"
expected_probe7+=" --test $android/lab-energy/build/outputs/apk/androidTest/debug/lab-energy-debug-androidTest.apk"
expected_probe7+=" --additional-apks $android/gallery/build/outputs/apk/release/gallery-release.apk"
expected_probe7+=" --device model=shiba,version=36 --environment-variables probe=7 --timeout 20m"
expected_probe7+=" --directories-to-pull /sdcard/Download"
expected_probe7+=" --results-dir framebind-lab-energy-probe7-2026-11-30-120000"
check "probe 7 prints its command" "$(run_script --no-build --probe 7)" "0|$expected_probe7"
check "probe 7 needs no twin APK" \
  "$(run_script --no-build --probe 7 --compose "$work/none.apk" --flutter "$work/none.apk" | cut -d'|' -f1)" "0"
PATH="$work/bin:$PATH" run_script --no-build --probe 7 --run >/dev/null
check "--probe 7 --run passes its arguments to gcloud" "$(tail -n 1 "$work/log/gcloud")" \
  "${expected_probe7#gcloud }"
# Probe 8 needs the twins' APKs, like probes 3 to 6, and a 25-minute timeout.
expected_probe8="${expected_probe3/probe=3/probe=8}"
expected_probe8="${expected_probe8/probe3-2026/probe8-2026}"
expected_probe8="${expected_probe8/--timeout 30m/--timeout 25m}"
check "probe 8 prints its command" "$(run_script --no-build --probe 8)" "0|$expected_probe8"
check "probe 8 refuses a missing twin APK" \
  "$(run_script --no-build --probe 8 --compose "$work/none.apk" | cut -d'|' -f1)" "1"
PATH="$work/bin:$PATH" run_script --no-build --probe 8 --run >/dev/null
check "--probe 8 --run passes its arguments to gcloud" "$(tail -n 1 "$work/log/gcloud")" \
  "${expected_probe8#gcloud }"
# Probe 9 runs the gallery and the Compose twin only: the Compose APK joins the gallery's, the
# Flutter APK is neither needed nor installed, and the timeout is 25 minutes like probe 8's.
expected_probe9="gcloud firebase test android run --type instrumentation"
expected_probe9+=" --app $android/lab-energy/build/outputs/apk/debug/lab-energy-debug.apk"
expected_probe9+=" --test $android/lab-energy/build/outputs/apk/androidTest/debug/lab-energy-debug-androidTest.apk"
expected_probe9+=" --additional-apks $android/gallery/build/outputs/apk/release/gallery-release.apk,$compose_apk"
expected_probe9+=" --device model=shiba,version=36 --environment-variables probe=9 --timeout 25m"
expected_probe9+=" --directories-to-pull /sdcard/Download"
expected_probe9+=" --results-dir framebind-lab-energy-probe9-2026-11-30-120000"
check "probe 9 prints its command" "$(run_script --no-build --probe 9)" "0|$expected_probe9"
check "probe 9 refuses a missing Compose APK" \
  "$(run_script --no-build --probe 9 --compose "$work/none.apk" | cut -d'|' -f1)" "1"
check "probe 9 needs no Flutter APK" \
  "$(run_script --no-build --probe 9 --flutter "$work/none.apk" | cut -d'|' -f1)" "0"
PATH="$work/bin:$PATH" run_script --no-build --probe 9 --run >/dev/null
check "--probe 9 --run passes its arguments to gcloud" "$(tail -n 1 "$work/log/gcloud")" \
  "${expected_probe9#gcloud }"
expected_keep9="${expected_probe9/probe=9/probe=9,animations=keep}"
check "--animations keep works for probe 9" \
  "$(run_script --no-build --probe 9 --animations keep)" "0|$expected_keep9"
# Probe 10 (the source probe) runs the gallery and the Compose twin only, like probe 9: the Compose
# APK joins the gallery's, the Flutter APK is neither needed nor installed, the timeout is 10
# minutes, and it takes no --animations (it does not touch the scales).
expected_probe10="${expected_probe9/probe=9/probe=10}"
expected_probe10="${expected_probe10/probe9-2026/probe10-2026}"
expected_probe10="${expected_probe10/--timeout 25m/--timeout 10m}"
check "probe 10 prints its command" "$(run_script --no-build --probe 10)" "0|$expected_probe10"
check "probe 10 refuses a missing Compose APK" \
  "$(run_script --no-build --probe 10 --compose "$work/none.apk" | cut -d'|' -f1)" "1"
check "probe 10 needs no Flutter APK" \
  "$(run_script --no-build --probe 10 --flutter "$work/none.apk" | cut -d'|' -f1)" "0"
PATH="$work/bin:$PATH" run_script --no-build --probe 10 --run >/dev/null
check "--probe 10 --run passes its arguments to gcloud" "$(tail -n 1 "$work/log/gcloud")" \
  "${expected_probe10#gcloud }"
check "--animations keep is refused for probe 10" \
  "$(run_script --no-build --probe 10 --animations keep | cut -d'|' -f1)" "2"
# Probe 11 (the transition per cycle) runs the gallery and the Compose twin only, like probe 9, with
# the same 25-minute timeout, and Test Lab's screen recording off: the recorder is a virtual display
# that SurfaceFlinger composes with the GPU. Only probes 11 and 12 get `--no-record-video` (the exact
# commands of probes 8, 9 and 10 above hold none), right after the timeout.
expected_probe11="${expected_probe9/probe=9/probe=11}"
expected_probe11="${expected_probe11/probe9-2026/probe11-2026}"
expected_probe11="${expected_probe11/--timeout 25m/--timeout 25m --no-record-video}"
check "probe 11 prints its command" "$(run_script --no-build --probe 11)" "0|$expected_probe11"
check "probe 11 refuses a missing Compose APK" \
  "$(run_script --no-build --probe 11 --compose "$work/none.apk" | cut -d'|' -f1)" "1"
check "probe 11 needs no Flutter APK" \
  "$(run_script --no-build --probe 11 --flutter "$work/none.apk" | cut -d'|' -f1)" "0"
PATH="$work/bin:$PATH" run_script --no-build --probe 11 --run >/dev/null
check "--probe 11 --run passes its arguments to gcloud" "$(tail -n 1 "$work/log/gcloud")" \
  "${expected_probe11#gcloud }"
expected_keep11="${expected_probe11/probe=11/probe=11,animations=keep}"
check "--animations keep works for probe 11" \
  "$(run_script --no-build --probe 11 --animations keep)" "0|$expected_keep11"
check "no other probe records Test Lab's screen" \
  "$(for n in 1 2 3 4 5 6 7 8 9 10; do run_script --no-build --probe $n | grep -c -e '--no-record-video' || true; done | tr '\n' ' ')" \
  "0 0 0 0 0 0 0 0 0 0 "
check "probes 11 and 12 record no video of the screen: both add the flag" \
  "$(for n in 11 12; do run_script --no-build --probe $n | grep -c -e '--no-record-video'; done | tr '\n' ' ')" "1 1 "
# Probe 12 (the Live Updates measure) runs the same two apps as probe 10: the Compose APK joins the
# gallery's, no Flutter APK, no --animations (it does not touch the scales). Its test needs about
# 9 minutes (two arms of 20 rounds of about 10 s, a rehearsal each and one compile), so the
# timeout is 15 minutes and the Kotlin time guard 12 (checked below), and the recorder is off.
expected_probe12="${expected_probe9/probe=9/probe=12}"
expected_probe12="${expected_probe12/probe9-2026/probe12-2026}"
expected_probe12="${expected_probe12/--timeout 25m/--timeout 15m --no-record-video}"
check "probe 12 prints its command" "$(run_script --no-build --probe 12)" "0|$expected_probe12"
check "probe 12 refuses a missing Compose APK" \
  "$(run_script --no-build --probe 12 --compose "$work/none.apk" | cut -d'|' -f1)" "1"
check "probe 12 needs no Flutter APK" \
  "$(run_script --no-build --probe 12 --flutter "$work/none.apk" | cut -d'|' -f1)" "0"
PATH="$work/bin:$PATH" run_script --no-build --probe 12 --run >/dev/null
check "--probe 12 --run passes its arguments to gcloud" "$(tail -n 1 "$work/log/gcloud")" \
  "${expected_probe12#gcloud }"
check "--animations keep is refused for probe 12" \
  "$(run_script --no-build --probe 12 --animations keep | cut -d'|' -f1)" "2"
# Probe 5 has a 35-minute timeout (22 arms of 40 s and a 120 s warm-up, checked with the printed
# command of probes 5 and 6 below); probes 3, 4 and 6 keep 30.
check "probes 3, 4 and 6 keep 30 minutes" \
  "$(for n in 3 4 6; do run_script --no-build --probe $n | grep -c -e '--timeout 30m'; done | tr '\n' ' ')" "1 1 1 "
# --animations: the default adds nothing (the probe sets the scales to 1); keep adds
# animations=keep to the same --environment-variables value, for probes 3 to 9 only.
check "--animations set is the default" "$(run_script --no-build --probe 8 --animations set)" \
  "0|$expected_probe8"
expected_keep="${expected_probe8/probe=8/probe=8,animations=keep}"
check "--animations keep passes animations=keep" \
  "$(run_script --no-build --probe 8 --animations keep)" "0|$expected_keep"
check "--animations keep also works for probe 3" \
  "$(run_script --no-build --probe 3 --animations keep | grep -c -- '--environment-variables probe=3,animations=keep ')" "1"
PATH="$work/bin:$PATH" run_script --no-build --probe 8 --animations keep --run >/dev/null
check "--animations keep --run passes the argument to gcloud" "$(tail -n 1 "$work/log/gcloud")" \
  "${expected_keep#gcloud }"
check "--animations refuses another value" \
  "$(run_script --no-build --probe 8 --animations off | cut -d'|' -f1)" "2"
check "--animations refuses a missing value" \
  "$(run_script --no-build --probe 8 --animations | cut -d'|' -f1)" "2"
check "--animations keep is refused for probe 2" \
  "$(run_script --no-build --probe 2 --animations keep | cut -d'|' -f1)" "2"
for n in 5 6; do
  expected="${expected_probe3/probe=3/probe=$n}"
  expected="${expected/probe3-2026/probe$n-2026}"
  if [ "$n" -eq 5 ]; then expected="${expected/--timeout 30m/--timeout 35m}"; fi
  check "probe $n prints its command" "$(run_script --no-build --probe "$n")" "0|$expected"
  check "probe $n refuses a missing twin APK" \
    "$(run_script --no-build --probe "$n" --compose "$work/none.apk" | cut -d'|' -f1)" "1"
  PATH="$work/bin:$PATH" run_script --no-build --probe "$n" --run >/dev/null
  check "--probe $n --run passes its arguments to gcloud" "$(tail -n 1 "$work/log/gcloud")" \
    "${expected#gcloud }"
done
# The twins' APKs can be anywhere: the command names the ones it was given.
night="$work/night"
mkdir -p "$night"
: >"$night/compose-release.apk"
: >"$night/flutter-release.apk"
check "probe 5 names the APKs it is given" \
  "$(run_script --no-build --probe 5 --compose "$night/compose-release.apk" --flutter "$night/flutter-release.apk" |
    grep -c "gallery-release.apk,$night/compose-release.apk,$night/flutter-release.apk --device")" "1"
PATH="$work/bin:$PATH" run_script --no-build --probe 3 --run >/dev/null
check "--probe 3 --run passes its arguments to gcloud" "$(tail -n 1 "$work/log/gcloud")" \
  "${expected_probe3#gcloud }"
check "--compose and --flutter are passed on" \
  "$(run_script --no-build --probe 3 --compose "$compose_apk" --flutter "$flutter_apk" | grep -c "release/gallery-release.apk,$compose_apk,$flutter_apk")" "1"
check "--compose needs a value" "$(run_script --no-build --probe 3 --compose | cut -d'|' -f1)" "2"
check "--flutter needs a value" "$(run_script --no-build --probe 3 --flutter | cut -d'|' -f1)" "2"
check "probe 3 refuses a missing Flutter APK" \
  "$(run_script --no-build --probe 3 --flutter "$work/none.apk" | cut -d'|' -f1)" "1"
check "missing twin names where to build it" "$(grep -c 'android-flutter/README.md' "$work/err")" "1"
check "probe 3 refuses a missing Compose APK" \
  "$(run_script --no-build --probe 3 --compose "$work/none.apk" | cut -d'|' -f1)" "1"
check "probe 1 needs no twin APK" \
  "$(run_script --no-build --compose "$work/none.apk" --flutter "$work/none.apk" | cut -d'|' -f1)" "0"

check "a device spec is passed on" \
  "$(run_script --no-build --device model=oriole,version=33 | grep -c -- '--device model=oriole,version=33')" "1"

# Refusals.
check "unknown argument" "$(run_script --bogus | cut -d'|' -f1)" "2"
check "--device needs a value" "$(run_script --no-build --device | cut -d'|' -f1)" "2"
check "--gallery needs a value" "$(run_script --no-build --gallery | cut -d'|' -f1)" "2"
check "bad device spec" "$(run_script --no-build --device 'model=x;rm' | cut -d'|' -f1)" "2"
check "missing gallery APK" "$(run_script --no-build --gallery "$work/none.apk" | cut -d'|' -f1)" "1"
check "missing gallery names the build script" \
  "$(grep -c 'scripts/build-android.sh release' "$work/err")" "1"
rm "$android/lab-energy/build/outputs/apk/debug/lab-energy-debug.apk"
check "missing probe APK" "$(run_script --no-build | cut -d'|' -f1)" "1"
: >"$android/lab-energy/build/outputs/apk/debug/lab-energy-debug.apk"
check "--run without gcloud" \
  "$(PATH="$work/empty:/usr/bin:/bin" run_script --no-build --run | cut -d'|' -f1)" "1"

# The probe's step scripts against stub phone commands. The stubs keep the lab property in a file.
for name in dumpsys wm am input; do
  printf '%s\n' '#!/bin/sh' 'echo "$0 $*" >>"$STUB_LOG/phone"' >"$work/bin/$name"
  chmod +x "$work/bin/$name"
done
printf '%s\n' '#!/bin/sh' \
  'if [ "$1" = "-l" ]; then echo android.hardware.power.stats.IPowerStats/default; exit 0; fi' \
  'case "$1" in' \
  '  window) echo "  mCurrentFocus=Window{1 u0 dev.framebind.gallery/dev.framebind.gallery.MainActivity}";;' \
  '  *IPowerStats*) echo " [S2S_VDD_G3D]:GPU 12345.00 mWs";;' \
  '  powerstats) echo "G3D 5.00";;' \
  '  thermalservice) printf "IsStatusOverride: false\nThermal Status: 2\nOther: 7\n";;' \
  '  SurfaceFlinger)' \
  '    if [ -n "$STUB_SF_REFUSE" ]; then echo "Permission Denial: nope"; exit 1; fi' \
  '    case "$2" in' \
  '      --timestats) if [ "$3" = "-dump" ]; then printf "layerName = dev.framebind.gallery/dev.framebind.gallery.MainActivity#123\ntotalFrames = 320\ndroppedFrames = 2\nlayerName = other/x#1\ntotalFrames = 9\n"; fi;;' \
  '      --list) printf "RequestedLayerState{dev.framebind.gallery/dev.framebind.gallery.MainActivity#123 parentId=5}\nRequestedLayerState{Background for SurfaceView parentId=6}\nRequestedLayerState{dev.framebind.gallery/dev.framebind.gallery.MainActivity#124 parentId=5}\n"; if [ -n "$STUB_SF_SURFACEVIEW" ]; then printf "RequestedLayerState{ab12 SurfaceView[dev.framebind.gallery/dev.framebind.gallery.MainActivity]@0(BLAST)#99 parentId=3}\n"; fi;;' \
  '      "") printf "Display 1 HWC layers:\n-----\n Layer name\n  Z | Window Type | Comp Type | Transform\n-----\n dev.framebind.gallery/dev.framebind.gallery.MainActivity#123\n  rel 0 | 1 | DEVICE | 0\n-----\n other#1\n  rel 0 | 1 | CLIENT | 0\n";;' \
  '      --latency) printf "16666666\n1000000000 1000000000 1000000000\n1100000000 1125000000 1130000000\n";;' \
  '    esac;;' \
  '  notification)' \
  '    printf "  NotificationRecord(0x1: pkg=dev.framebind.gallery user=UserHandle{0} id=1 tag=null importance=3)\n  NotificationRecord(0x2: pkg=other.app user=UserHandle{0} id=2 tag=null importance=3)\n";;' \
  '  package)' \
  '    printf "  Package [%s]\n    sharedUserId=nope\n" "$2"' \
  '    if [ -n "$STUB_APPID" ]; then echo "    appId=10234"; else echo "    userId=10234"; fi;;' \
  '  batterystats)' \
  '    if [ -n "$STUB_BSTATS_REFUSE" ]; then echo "Permission Denial: nope"; exit 1; fi' \
  '    if [ "$2" = "--checkin" ]; then' \
  '      printf "9,0,i,uid,10234,dev.framebind.gallery\n9,10234,l,pwi,uid,0.5\n9,10999,l,cpu,1,2\n9,0,l,bt,1\n"' \
  '    fi;;' \
  'esac' >"$work/bin/dumpsys"
printf '%s\n' '#!/bin/sh' 'echo "Physical size: 1080x2400"' >"$work/bin/wm"
printf '%s\n' '#!/bin/sh' '[ "$1" = start ] && echo "Status: ok"; exit 0' >"$work/bin/am"
printf '%s\n' '#!/bin/sh' \
  'echo "$2" >"$STUB_LOG/prop-$1"' \
  '[ "$1" != debug.framebind.renderer ] || echo "$2" >"$STUB_LOG/property"' >"$work/bin/setprop"
printf '%s\n' '#!/bin/sh' \
  'if [ -e "$STUB_LOG/prop-$1" ]; then cat "$STUB_LOG/prop-$1"; elif [ "$1" = "debug.framebind.renderer" ]; then cat "$STUB_LOG/property" 2>/dev/null; else echo "value-$1"; fi' \
  >"$work/bin/getprop"
# A sleep of 10 ms whatever it is asked for: the scripts' waits stay short, and a process that was
# sent a signal has time to die before a loop looks again.
printf '%s\n' '#!/bin/sh' 'exec /bin/sleep 0.01' >"$work/bin/sleep"
chmod +x "$work/bin/dumpsys" "$work/bin/wm" "$work/bin/am" "$work/bin/setprop" \
  "$work/bin/getprop" "$work/bin/sleep"

probe_dir="$work/probe"
: >"$work/log/phone"
all_lines=""
for step in "$assets"/probe-[1-5]*.sh "$assets"/probe-cleanup.sh; do
  # The group the app wraps a step in, with the same stdin and prelude.
  script="{
exec </dev/null
$(command cat "$assets/probe-0-prelude.sh")
$(command cat "$step")
}"
  out="$(PATH="$work/bin:$PATH" FRAMEBIND_PROBE_DIR="$probe_dir" sh -c "$script")"
  bad="$(printf '%s\n' "$out" | grep -c -v -E '^[a-z0-9_]+=[0-9]+( [a-z0-9_]+=[0-9]+)*$' || true)"
  check "$(basename "$step") prints only word=number lines" "$bad" "0"
  all_lines+="$out"$'\n'
done

for line in powerstats_listed=1 meter_rows=1 g3d_rows=1 refused_words=0 set_exit=0 \
  after_set_is_open_s6=1 after_clear_bytes=1 gallery_focused=1 flings_sent=5 list_opened=1 \
  screen_w=1080 screen_h=2400 cleanup_done=1; do
  found="$(printf '%s\n' "$all_lines" | grep -c -E "(^| )$line( |\$)" || true)"
  check "output has $line" "$([ "$found" -ge 1 ] && echo yes || echo no)" "yes"
done

for file in 01-dumpsys-list.txt 02-power-stats-dump.txt 03a-property-before.txt \
  03b-property-set.txt 03c-property-after-set.txt 03d-property-clear.txt \
  03e-property-after-clear.txt 04a-s6-am-start.txt 04b-s6-focus.txt 04c-s6-rest-t05.txt \
  04d-s6-rest-t25.txt 04e-s6-after-flings.txt 04f-list-am-start.txt 04g-list-focus.txt \
  04h-list-before-flings.txt 04i-list-after-flings.txt 05-device-facts.txt; do
  check "writes $file" "$(test -e "$probe_dir/$file" && echo yes || echo no)" "yes"
done
check "the property ends empty" "$(wc -c <"$work/log/property" | tr -d ' ')" "1"
check "ten flings sent" "$(grep -c 'input.* swipe' "$work/log/phone")" "10"
check "device facts keep the model" "$(grep -c '^ro.product.model=value-ro.product.model$' "$probe_dir/05-device-facts.txt")" "1"

# Probe 2's shell scripts, run as the app runs them: the caller's variables, the prelude, then
# the scripts. A stub perfetto records the config it gets and writes a trace to the -o file.
printf '%s\n' '#!/bin/sh' \
  'out=""; cfg=""' \
  'while [ $# -gt 0 ]; do case "$1" in -o) out="$2"; shift;; -c) cfg="$2"; shift;; esac; shift; done' \
  'if [ "$cfg" = - ]; then cat >"$STUB_LOG/perfetto-stdin"; else cp "$cfg" "$STUB_LOG/perfetto-file"; fi' \
  'echo "rails S2S_VDD_G3D" >"$out"' >"$work/bin/perfetto"
printf '%s\n' '#!/bin/sh' 'echo 4242' >"$work/bin/pidof"
chmod +x "$work/bin/perfetto" "$work/bin/pidof"

probe2_dir="$work/probe2"
trace_dir="$work/traces"
config_dir="$work/tmp"
mkdir -p "$trace_dir" "$config_dir"

run_probe2() { # run_probe2 "<variable lines>" <asset>... : stdout of the scripts
  local vars="$1"
  shift
  local body
  body="$vars
$(command cat "$assets/probe-0-prelude.sh")"
  for asset in "$@"; do
    body+=$'\n'"$(command cat "$assets/$asset")"
  done
  PATH="$work/bin:$PATH" FRAMEBIND_PROBE_DIR="$probe2_dir" FRAMEBIND_TRACE_DIR="$trace_dir" \
    FRAMEBIND_CONFIG_DIR="$config_dir" sh -c "{
exec </dev/null
$body
}"
}

pairs_only() { # prints the number of lines that are not word=number pairs
  grep -c -v -E '^[a-z0-9_]+=[0-9]+( [a-z0-9_]+=[0-9]+)*$' || true
}

out="$(run_probe2 "" probe2-0-config.sh probe2-1-perfetto-rails.sh)"
check "perfetto step prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
check "perfetto exits 0" "$(printf '%s\n' "$out" | grep -c '^perfetto_exit=0 ')" "1"
check "trace copied" "$(printf '%s\n' "$out" | grep -c '^trace_copied_bytes=[1-9]')" "1"
check "trace left the trace folder" "$(find "$trace_dir" -type f | wc -l | tr -d ' ')" "0"
check "trace file written" "$(test -s "$probe2_dir/01b-rails.perfetto-trace" && echo yes || echo no)" "yes"
for field in 'name: "android.power"' 'battery_poll_ms: 1000' 'collect_power_rails: true' \
  'duration_ms: 10000'; do
  check "stdin config has $field" "$(grep -c -F "$field" "$STUB_LOG/perfetto-stdin")" "1"
done

# The second route: the config as a file, then the plain command, then the copy.
out="$(run_probe2 "" probe2-0-config.sh probe2-1b-perfetto-config-file.sh)"
check "config file step prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
check "config file equals the stdin config" \
  "$(cmp -s "$config_dir/fb-rails.cfg" "$STUB_LOG/perfetto-stdin" && echo same || echo different)" "same"
PATH="$work/bin:$PATH" perfetto --txt -c "$config_dir/fb-rails.cfg" \
  -o "$trace_dir/fb-rails-plain.perfetto-trace"
out="$(run_probe2 "" probe2-0-config.sh probe2-1c-perfetto-plain-copy.sh)"
check "plain copy prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
check "plain trace copied" "$(printf '%s\n' "$out" | grep -c 'plain_trace_bytes=[1-9]')" "1"
check "plain route cleans up" \
  "$(find "$trace_dir" "$config_dir" -type f | wc -l | tr -d ' ')" "0"

# A failing perfetto leaves no trace: the line the app looks for to take the second route.
printf '%s\n' '#!/bin/sh' 'exit 1' >"$work/bin/perfetto"
out="$(run_probe2 "" probe2-0-config.sh probe2-1-perfetto-rails.sh)"
check "no trace prints trace_copied_bytes=0" "$(printf '%s\n' "$out" | grep -c -x 'trace_copied_bytes=0')" "1"
check "perfetto failure is recorded" "$(printf '%s\n' "$out" | grep -c '^perfetto_exit=1 ')" "1"

out="$(run_probe2 "" probe2-2-powerstats-service.sh)"
check "powerstats step prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
check "powerstats rows counted" "$(printf '%s\n' "$out" | grep -c '^g3d_rows=1$')" "1"

out="$(run_probe2 "VALUE='open=s6'
SET_FILE='a-set.txt'
READ_FILE='a-read.txt'" probe2-property.sh)"
check "property step prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
check "property set to open=s6" "$(printf '%s\n' "$out" | grep -c '^property_is_open_s6=1$')" "1"
out="$(run_probe2 "VALUE=''
SET_FILE='b-set.txt'
READ_FILE='b-read.txt'" probe2-property.sh)"
check "property cleared" "$(printf '%s\n' "$out" | grep -c -E '^property_set_exit=0 property_read_bytes=1$')" "1"

out="$(run_probe2 "FOCUS_FILE='f.txt'" probe2-focus.sh)"
check "focus step prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
check "focus finds the gallery" "$(printf '%s\n' "$out" | grep -c '^gallery_focused=1$')" "1"
check "focus finds no lab window" "$(printf '%s\n' "$out" | grep -c '^lab_focused=0$')" "1"
out="$(run_probe2 "PIDS_FILE='p.txt'" probe2-pids.sh)"
check "pids step prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
check "pids counted" "$(printf '%s\n' "$out" | grep -c 'gallery_pids=1$')" "1"

# Probe 3's two window scripts, as the app runs them around a window. The perfetto stub takes the
# config on stdin (`-c -`) or from a file, notes which, prints a line like perfetto's pid and
# writes a trace; STUB_PERFETTO_FAILS makes it exit 1 with no trace; STUB_PERFETTO_REJECT_INPUT makes it
# refuse a config that holds the input source's section (as a perfetto that does not know the field);
# each start that gets that far adds a line to $STUB_LOG/perfetto-starts. The pidof stub finds a
# perfetto process only while STUB_PERFETTO_RUNNING is set.
printf '%s\n' '#!/bin/sh' \
  'out=""; cfg=""' \
  'while [ $# -gt 0 ]; do case "$1" in -o) out="$2"; shift;; -c) cfg="$2"; shift;; esac; shift; done' \
  '[ -z "$STUB_PERFETTO_FAILS" ] || { echo "perfetto: could not start" >&2; exit 1; }' \
  'if [ "$cfg" = - ]; then cat >"$STUB_LOG/perfetto-stdin"; else cp "$cfg" "$STUB_LOG/perfetto-file"; fi' \
  'echo started >>"$STUB_LOG/perfetto-starts"' \
  'if [ -n "$STUB_PERFETTO_REJECT_INPUT" ] && grep -q android_input_event_config "$STUB_LOG/perfetto-stdin"; then echo "perfetto: unknown field android_input_event_config" >&2; exit 1; fi' \
  '[ ! -e "$STUB_LOG/perfetto-stdin" ] || cp "$STUB_LOG/perfetto-stdin" "$STUB_LOG/perfetto-stdin-${out##*/}"' \
  'echo 4242' \
  'echo "rails S2S_VDD_G3D" >"$out"' >"$work/bin/perfetto"
printf '%s\n' '#!/bin/sh' \
  '[ "$1" = perfetto ] && { [ -n "$STUB_PERFETTO_RUNNING" ] && echo 4242 && exit 0; exit 1; }' \
  '[ "$1" = surfaceflinger ] && { echo 600; exit 0; }' \
  '[ "$1" = system_server ] && { [ -n "$STUB_NO_SYSTEM_SERVER" ] || echo 700; exit 0; }' \
  '[ "$1" = dev.framebind.gallery ] && { echo 1234; exit 0; }' \
  'echo 4242' >"$work/bin/pidof"
window_vars="PREFIX='arm-01'
PKG='dev.framebind.gallery'
APP_UID='10234'
TRACE_MS='67000'
SETTLE_S='0'
MAX_WAIT_S='3'
TRACE_STARTED='1'"
rm -f "$STUB_LOG/perfetto-stdin" "$STUB_LOG/perfetto-file"
out="$(run_probe2 "$window_vars" probe2-0-config.sh probe3-before-window.sh)"
check "the config goes to perfetto on stdin" "$(test -s "$STUB_LOG/perfetto-stdin" && echo yes || echo no)" "yes"
check "no config file is given to perfetto" "$(test -e "$STUB_LOG/perfetto-file" && echo file || echo none)" "none"
check "no config file is left in the config folder" "$(find "$config_dir" -type f | wc -l | tr -d ' ')" "0"
check "perfetto's own output is copied to the output folder" \
  "$(grep -c '^4242$' "$probe2_dir/arm-01-perfetto-start.txt")" "1"
check "perfetto's own output is not left in the trace folder" \
  "$(find "$trace_dir" -name 'fb-start-*' | wc -l | tr -d ' ')" "0"
check "the uid came from the caller" "$(printf '%s\n' "$out" | grep -c '^uid_from_caller=1$')" "1"
check "before-window prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
check "thermal status read before" "$(printf '%s\n' "$out" | grep -c '^thermal_before=2$')" "1"
check "uid found" "$(printf '%s\n' "$out" | grep -c '^uid_found=1$')" "1"
check "the uid is the package's" "$(tr -d '\n' <"$probe2_dir/arm-01-uid.txt")" "10234"
check "batterystats reset accepted" "$(printf '%s\n' "$out" | grep -c '^bstats_reset_exit=0 ')" "1"
check "perfetto started in the background" "$(printf '%s\n' "$out" | grep -c '^perfetto_start_exit=0 ')" "1"
check "trace length is the arm's" "$(grep -c -F 'duration_ms: 67000' "$STUB_LOG/perfetto-stdin")" "1"
out="$(run_probe2 "$window_vars" probe2-0-config.sh probe3-after-window.sh)"
check "after-window prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
check "thermal status read after" "$(printf '%s\n' "$out" | grep -c '^thermal_after=2$')" "1"
check "checkin keeps the app's uid lines" "$(printf '%s\n' "$out" | grep -c '^bstats_uid_lines=2$')" "1"
check "other uids are dropped" "$(grep -c '10999\|,bt,' "$probe2_dir/arm-01-bstats-uid.txt")" "0"
check "the app's energy line is kept" "$(grep -c 'pwi,uid,0.5' "$probe2_dir/arm-01-bstats-uid.txt")" "1"
check "the whole checkin is kept too" "$(grep -c '10999\|,bt,' "$probe2_dir/arm-01-bstats-checkin.txt")" "2"
check "trace ended before the copy" "$(printf '%s\n' "$out" | grep -c 'trace_still_running=0$')" "1"
check "trace copied" "$(printf '%s\n' "$out" | grep -c '^trace_copied_bytes=[1-9]')" "1"
check "trace and config removed" "$(find "$trace_dir" "$config_dir" -type f | wc -l | tr -d ' ')" "0"

# A trace still running at the wait limit is reported; one that never started is not waited for.
out="$(STUB_PERFETTO_RUNNING=1 run_probe2 "$window_vars" probe2-0-config.sh probe3-after-window.sh)"
check "a running trace is waited for up to the limit" \
  "$(printf '%s\n' "$out" | grep -c '^trace_wait_s=3 trace_still_running=1$')" "1"
out="$(STUB_PERFETTO_RUNNING=1 run_probe2 "${window_vars/TRACE_STARTED=\'1\'/TRACE_STARTED=\'0\'}" \
  probe2-0-config.sh probe3-after-window.sh)"
check "a trace that did not start is not waited for" \
  "$(printf '%s\n' "$out" | grep -c '^trace_wait_s=0 ')" "1"

# A failing perfetto start is recorded.
out="$(STUB_PERFETTO_FAILS=1 run_probe2 "$window_vars" probe2-0-config.sh probe3-before-window.sh)"
check "a failed start prints its exit code" "$(printf '%s\n' "$out" | grep -c '^perfetto_start_exit=1 ')" "1"
check "a failed start prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"

# The uid from dumpsys package when the caller has none: userId= on older builds, appId= on 16.
no_uid_vars="${window_vars/APP_UID=\'10234\'/APP_UID=\'\'}"
out="$(run_probe2 "$no_uid_vars" probe2-0-config.sh probe3-before-window.sh)"
check "uid falls back to a userId= line" "$(tr -d '\n' <"$probe2_dir/arm-01-uid.txt")" "10234"
check "the fallback is reported" "$(printf '%s\n' "$out" | grep -c '^uid_from_caller=0$')" "1"
: >"$probe2_dir/arm-01-uid.txt"
out="$(STUB_APPID=1 run_probe2 "$no_uid_vars" probe2-0-config.sh probe3-before-window.sh)"
check "uid falls back to an appId= line" "$(tr -d '\n' <"$probe2_dir/arm-01-uid.txt")" "10234"
check "an appId= line is found" "$(printf '%s\n' "$out" | grep -c '^uid_found=1$')" "1"

# A refused batterystats is logged and the window script goes on.
out="$(STUB_BSTATS_REFUSE=1 run_probe2 "$window_vars" probe2-0-config.sh probe3-before-window.sh)"
check "refused reset is counted" "$(printf '%s\n' "$out" | grep -c '^bstats_reset_refused=1$')" "1"
check "refused reset still starts the trace" "$(printf '%s\n' "$out" | grep -c '^perfetto_start_exit=0 ')" "1"
out="$(STUB_BSTATS_REFUSE=1 run_probe2 "$window_vars" probe2-0-config.sh probe3-after-window.sh)"
check "refused checkin is counted" "$(printf '%s\n' "$out" | grep -c '^bstats_checkin_refused=1$')" "1"
check "refused checkin keeps no uid lines" "$(printf '%s\n' "$out" | grep -c '^bstats_uid_lines=0$')" "1"

# Probe 4's scripts around a window: the CPU snapshots, the scheduling trace, and their order.
# A fake /proc and cpufreq folder holds what the snapshot reads.
fake_proc="$work/fakeproc"
fake_cpufreq="$work/fakecpufreq"
mkdir -p "$fake_proc/1234/task/1234" "$fake_proc/1234/task/1240" "$fake_proc/600/task/600" \
  "$fake_proc/700/task/700" "$fake_cpufreq/policy0/stats" "$fake_cpufreq/policy4/stats"
printf '%s\n' '100.50 400.00' >"$fake_proc/uptime"
printf '%s\n' 'cpu  1 1 1 1 1 1 1 1' 'cpu0 100 0 50 800 50 0 0 0' 'cpu4 10 0 10 70 10 0 0 0' \
  'intr 1 2 3' >"$fake_proc/stat"
printf '%s\n' '1234 (dev.framebind.gallery) S 1 1234 0 0 -1 4194560 100 0 0 0 300 100 0 0' \
  >"$fake_proc/1234/task/1234/stat"
printf '%s\n' '1240 (RenderThread) S 1 1234 0 0 -1 4194560 100 0 0 0 50 10 0 0' \
  >"$fake_proc/1234/task/1240/stat"
printf '%s\n' '600 (surfaceflinger) S 1 600 0 0 -1 4194560 100 0 0 0 20 20 0 0' \
  >"$fake_proc/600/task/600/stat"
printf '%s\n' '700 (system_server) S 1 700 0 0 -1 4194560 100 0 0 0 90 90 0 0' \
  >"$fake_proc/700/task/700/stat"
printf '%s\n' '0 1 2 3' >"$fake_cpufreq/policy0/related_cpus"
printf '%s\n' '500000 1000' '1000000 3000' >"$fake_cpufreq/policy0/stats/time_in_state"
printf '%s\n' '4 5 6 7' >"$fake_cpufreq/policy4/related_cpus"
printf '%s\n' '2000000 4000' >"$fake_cpufreq/policy4/stats/time_in_state"

run_probe4() { # run_probe4 "<variable lines>" <asset>... : the scripts with the fake /proc
  FRAMEBIND_PROC_DIR="$fake_proc" FRAMEBIND_CPUFREQ_DIR="$fake_cpufreq" run_probe2 "$@"
}
probe4_vars="$window_vars
SCHED_MS='63000'
SKIP_WM_SIZE='1'"
rm -f "$STUB_LOG"/perfetto-stdin*
out="$(run_probe4 "$probe4_vars" probe2-0-config.sh probe4-0-snapshot.sh probe4-0-sched-config.sh \
  probe3-before-window.sh probe4-sched-start.sh)"
check "probe 4 before prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
check "both traces start" "$(printf '%s\n' "$out" | grep -c -E '^(perfetto|sched)_start_exit=0 ')" "2"
sched_config_text="$STUB_LOG/perfetto-stdin-fb-sched-arm-01.perfetto-trace"
for field in 'name: "linux.ftrace"' 'ftrace_events: "sched/sched_switch"' \
  'ftrace_events: "power/cpu_frequency"' 'ftrace_events: "power/cpu_idle"' 'enabled: false' \
  'name: "linux.process_stats"' 'scan_all_processes_on_start: true' 'target_buffer: 1' \
  'fill_policy: RING_BUFFER' 'duration_ms: 63000'; do
  check "sched config has $field" "$(grep -c -F "$field" "$sched_config_text")" "1"
done
check "the rails trace keeps its own config" \
  "$(grep -c -F 'duration_ms: 67000' "$STUB_LOG/perfetto-stdin-fb-rails-arm-01.perfetto-trace")" "1"
check "no config file for the sched trace either" "$(test -e "$STUB_LOG/perfetto-file" && echo file || echo none)" "none"
snapshot="$probe2_dir/arm-01-cpu-before.txt"
for section in '## uptime' '## stat' '## policy policy0 related=0 1 2 3' \
  '## policy policy4 related=4 5 6 7' '## proc dev.framebind.gallery 1234' \
  '## proc surfaceflinger 600' '## proc system_server 700'; do
  check "the before snapshot has $section" "$(grep -c -x -F "$section" "$snapshot")" "1"
done
check "the snapshot has both threads of the app" "$(grep -c -E '^(1234|1240) \(' "$snapshot")" "2"
check "the snapshot keeps /proc/stat's CPU lines only" "$(grep -c '^intr' "$snapshot")" "0"
check "the snapshot is the last output line group" \
  "$(printf '%s\n' "$out" | tail -n 2 | head -n 1 | grep -c '^cpu_before_bytes=')" "1"
check "the sched trace's own output is kept" "$(test -e "$probe2_dir/arm-01-sched-start.txt" && echo yes || echo no)" "yes"

out="$(run_probe4 "$probe4_vars" probe2-0-config.sh probe4-0-snapshot.sh probe4-snap-after.sh \
  probe3-after-window.sh probe4-sched-copy.sh)"
check "probe 4 after prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
check "the CPU snapshot is the first thing after the window" \
  "$(printf '%s\n' "$out" | head -n 1 | grep -c '^cpu_after_bytes=')" "1"
check "the sched trace is copied" "$(printf '%s\n' "$out" | grep -c '^sched_trace_bytes=[1-9]')" "1"
check "the sched trace is removed from the trace folder" \
  "$(find "$trace_dir" -type f | wc -l | tr -d ' ')" "0"
check "the after snapshot is written" "$(test -s "$probe2_dir/arm-01-cpu-after.txt" && echo yes || echo no)" "yes"

# Probes 5 and 6: the same snapshots and the rails trace, and no scheduling trace.
rm -f "$STUB_LOG"/perfetto-stdin* "$probe2_dir/arm-01-cpu-before.txt" "$probe2_dir/arm-01-cpu-after.txt"
out="$(run_probe4 "$probe4_vars" probe2-0-config.sh probe4-0-snapshot.sh probe3-before-window.sh \
  probe5-snap-before.sh)"
check "probe 5 before prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
check "probe 5 starts the rails trace only" \
  "$(printf '%s\n' "$out" | grep -c -E '^(perfetto|sched)_start_exit=')" "1"
check "probe 5 has no sched config" "$(find "$STUB_LOG" -name 'perfetto-stdin-fb-sched*' | wc -l | tr -d ' ')" "0"
check "probe 5 takes the before snapshot last" \
  "$(printf '%s\n' "$out" | tail -n 2 | head -n 1 | grep -c '^cpu_before_bytes=')" "1"
out="$(run_probe4 "$probe4_vars" probe2-0-config.sh probe4-0-snapshot.sh probe4-snap-after.sh \
  probe3-after-window.sh)"
check "probe 5 after prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
check "probe 5 copies no sched trace" "$(printf '%s\n' "$out" | grep -c '^sched_')" "0"
check "probe 5 keeps the rails trace and the snapshots" \
  "$(test -s "$probe2_dir/arm-01-rails.perfetto-trace" && test -s "$probe2_dir/arm-01-cpu-after.txt" && echo yes || echo no)" "yes"

# Probe 7: the thread-history trace (started before the gallery, stopped after the window), the
# compositor's readings, the gallery's frame lines and the frame-stats property.
printf '%s\n' '#!/bin/sh' \
  'echo "1764590001.000  4242  4250 I Framebind: frames=8 ui_avg_us=120 ui_p99_us=300 render_avg_us=450 render_p99_us=900 atlas=4"' \
  'echo "1764590002.000  4242  4250 I Framebind: frames=7 ui_avg_us=110 ui_p99_us=280 render_avg_us=430 render_p99_us=800 atlas=4"' \
  >"$work/bin/logcat"
chmod +x "$work/bin/logcat"
rm -f "$STUB_LOG"/perfetto-stdin* "$probe2_dir"/arm-01-task* "$probe2_dir"/arm-01-sf*
task_vars="PREFIX='arm-01'
PKG='dev.framebind.gallery'
TASK_MS='85000'"
out="$(run_probe4 "$task_vars" probe2-0-config.sh probe7-0-task-config.sh probe7-task-start.sh)"
check "task start prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
check "the task trace starts" "$(printf '%s\n' "$out" | grep -c '^task_start_exit=0 ')" "1"
task_config_text="$STUB_LOG/perfetto-stdin-fb-task-arm-01.perfetto-trace"
for field in 'ftrace_events: "task/task_newtask"' 'ftrace_events: "task/task_rename"' \
  'ftrace_events: "sched/sched_switch"' 'enabled: false' 'write_into_file: true' \
  'scan_all_processes_on_start: true' 'target_buffer: 1' 'duration_ms: 85000'; do
  check "task config has $field" "$(grep -c -F "$field" "$task_config_text")" "1"
done
check "the trace pid is kept" "$(tr -d '\n' <"$probe2_dir/arm-01-task-pid.txt")" "4242"
check "the pid is found" "$(printf '%s\n' "$out" | grep -c '^task_pid_found=1$')" "1"

# The stop script ends a real process with SIGINT; the stub sleep of the stubbed PATH is not used.
# (started from a subshell, so that it is reparented and reaped when it dies, as the daemon is)
sleeper="$(/bin/sleep 30 >/dev/null 2>&1 & echo $!)"
printf '%s' "$sleeper" >"$probe2_dir/arm-01-task-pid.txt"
out="$(run_probe4 "$task_vars" probe2-0-config.sh probe7-task-stop.sh)"
check "task stop prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
# The sleeper is a background job of this script and so ignores SIGINT: SIGTERM ends it.
check "SIGINT is sent first, then SIGTERM" \
  "$(printf '%s\n' "$out" | grep -c -E '^task_kill_exit=0$|^task_term_sent=1 task_still_running=0$')" "2"
check "the process is gone" "$(kill -0 "$sleeper" 2>/dev/null && echo alive || echo gone)" "gone"
printf '' >"$probe2_dir/arm-01-task-pid.txt"
out="$(run_probe4 "$task_vars" probe2-0-config.sh probe7-task-stop.sh)"
check "no pid, no kill" "$(printf '%s\n' "$out" | grep -c '^task_kill_exit')" "0"

out="$(run_probe4 "$task_vars" probe2-0-config.sh probe7-task-copy.sh)"
check "task copy prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
check "the task trace is copied and removed" \
  "$(test -s "$probe2_dir/arm-01-task.perfetto-trace" && test ! -e "$trace_dir/fb-task-arm-01.perfetto-trace" && echo yes || echo no)" "yes"

out="$(run_probe4 "$task_vars" probe2-0-config.sh probe7-sf-before.sh)"
check "sf before prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
check "timestats are enabled and cleared" \
  "$(printf '%s\n' "$out" | grep -c -E '^sf_timestats_enable_exit=0 |^sf_timestats_clear_exit=0$')" "2"
out="$(run_probe4 "$task_vars" probe2-0-config.sh probe7-sf-after.sh)"
check "sf after prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
check "timestats of the gallery's layer are read" \
  "$(printf '%s\n' "$out" | grep -c '^sf_timestats_layer_records=1$')" "1"
check "the layer is found and has two candidates" \
  "$(printf '%s\n' "$out" | grep -c 'sf_layer_found=1 sf_layer_candidates=2$')" "1"
check "the first layer is read with --latency" "$(printf '%s\n' "$out" | grep -c '^sf_latency_exit=0 sf_latency_rows=3$')" "1"
check "the layer name goes to a file" "$(head -n 1 "$probe2_dir/arm-01-sf-layer.txt")" \
  "dev.framebind.gallery/dev.framebind.gallery.MainActivity#123"
out="$(STUB_SF_REFUSE=1 run_probe4 "$task_vars" probe2-0-config.sh probe7-sf-after.sh)"
check "a refused SurfaceFlinger is recorded and the script goes on" \
  "$(printf '%s\n' "$out" | grep -c -E '^sf_timestats_exit=1 |sf_layer_found=0 ')" "2"
check "a refused SurfaceFlinger prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"

# A Flutter-style app has a SurfaceView buffer layer: it comes first, ahead of the window layers.
out="$(STUB_SF_SURFACEVIEW=1 run_probe4 "$task_vars" probe2-0-config.sh probe7-sf-after.sh)"
check "a SurfaceView layer is preferred" "$(printf '%s\n' "$out" | grep -c '^sf_layer_is_surfaceview=1$')" "1"
check "the SurfaceView layer is the first candidate of three" \
  "$(printf '%s\n' "$out" | grep -c 'sf_layer_found=1 sf_layer_candidates=3$')" "1"
check "its name keeps the hex token" "$(head -n 1 "$probe2_dir/arm-01-sf-layer.txt" | cut -c1-13)" "ab12 SurfaceV"
check "the timestats records of SurfaceView layers are counted" \
  "$(printf '%s\n' "$out" | grep -c '^sf_timestats_layer_records=1$')" "1"
out="$(run_probe4 "$task_vars" probe2-0-config.sh probe7-sf-after.sh)"
check "without a SurfaceView the window layer is used" \
  "$(printf '%s\n' "$out" | grep -c '^sf_layer_is_surfaceview=0$')" "1"

# Probe 8: the whole SurfaceFlinger dump, kept in a file; the line holds counts only.
out="$(run_probe4 "$task_vars" probe2-0-config.sh probe8-sf-dump.sh)"
check "the sf dump prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
check "the sf dump is kept whole" "$(grep -c 'DEVICE' "$probe2_dir/arm-01-sf-dump.txt")" "1"
check "the sf dump counts its tables and rows" \
  "$(printf '%s\n' "$out" | grep -c -E '^sf_dump_comp_type_headers=1$|^sf_dump_device_rows=1 sf_dump_client_rows=1$')" "2"
out="$(STUB_SF_REFUSE=1 run_probe4 "$task_vars" probe2-0-config.sh probe8-sf-dump.sh)"
check "a refused sf dump is recorded" "$(printf '%s\n' "$out" | grep -c '^sf_dump_exit=1 ')" "1"

out="$(run_probe4 "$task_vars" probe2-0-config.sh probe7-logcat.sh)"
check "logcat prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
check "the frames lines are kept" "$(printf '%s\n' "$out" | grep -c '^logcat_frames_lines=2$')" "1"
check "logcat is asked for epoch times" "$(grep -c 'Framebind: frames=8' "$probe2_dir/arm-01-framebind-log.txt")" "1"

out="$(run_probe4 "FS_VALUE='1'
FS_FILE='00-frame-stats-set.txt'" probe2-0-config.sh probe7-frame-stats.sh)"
check "frame stats are turned on" "$(printf '%s\n' "$out" | grep -c '^frame_stats_is_1=1$')" "1"
check "frame stats print only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
out="$(run_probe4 "FS_VALUE=''
FS_FILE='00-frame-stats-set.txt'" probe2-0-config.sh probe7-frame-stats.sh)"
check "frame stats are turned off" "$(printf '%s\n' "$out" | grep -c '^frame_stats_is_1=0$')" "1"

# The arm plans (ArmPlan.kt): every script a plan names exists, and probe 8's plan is the one asked
# for: 40 s windows, the SurfaceFlinger dump after the window, the gallery's frame stats on, no
# Probe 10: the source probe's trace (started after the page is open, ended and copied by probe 7's
# stop and copy scripts, which its start script shares file names with) and its positive control.
rm -f "$STUB_LOG"/perfetto-stdin* "$probe2_dir"/arm-01-task* "$probe2_dir"/arm-01-app-pid.txt
source_vars="PREFIX='arm-01'
PKG='dev.framebind.gallery'
SOURCE_MS='120000'"
out="$(run_probe4 "$source_vars" probe2-0-config.sh probe10-0-source-config.sh probe10-source-start.sh)"
check "source start prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
check "the source trace starts and its pid is kept" \
  "$(printf '%s\n' "$out" | grep -c -E '^source_start_exit=0 |^source_pid_found=1$') $(tr -d '\n' <"$probe2_dir/arm-01-task-pid.txt")" "2 4242"
check "the app's pid is found and kept" \
  "$(printf '%s\n' "$out" | grep -c '^app_pid_found=1$') $(tr -d '\n' <"$probe2_dir/arm-01-app-pid.txt")" "1 1234"
source_config_text="$STUB_LOG/perfetto-stdin-fb-task-arm-01.perfetto-trace"
for field in 'name: "android.input.inputevent"' 'mode: TRACE_MODE_USE_RULES' 'trace_level: TRACE_LEVEL_REDACTED' \
  'trace_dispatcher_input_events: true' 'ftrace_events: "binder/binder_transaction"' \
  'ftrace_events: "task/task_newtask"' \
  'atrace_categories: "aidl"' 'atrace_apps: "dev.framebind.gallery"' 'atrace_apps: "dev.framebind.composetwin"' \
  'name: "linux.process_stats"' 'scan_all_processes_on_start: true' 'write_into_file: true' \
  'flush_period_ms: 1000' 'duration_ms: 120000' 'target_buffer: 0' 'target_buffer: 1' 'target_buffer: 2'; do
  check "source config has $field" "$(grep -c -F "$field" "$source_config_text")" "1"
done
check "the source config has one buffer for each source" "$(grep -c '^buffers {$' "$source_config_text")" "3"
# The input source's rule has no matcher: with no rule, the source's default mode traces nothing.
check "the input rule matches every event" \
  "$(sed -n '/^      rules {$/,/^      }$/p' "$source_config_text" | grep -c -E 'match_')" "0"
check "a started source trace says it had the input section, after one attempt" \
  "$(printf '%s\n' "$out" | grep -c -E '^source_start_attempts=1$|^source_input_section=1$')" "2"
# One rejected line must not lose all three sources: the start is retried without the input section.
rm -f "$STUB_LOG"/perfetto-stdin* "$STUB_LOG/perfetto-starts"
out="$(STUB_PERFETTO_REJECT_INPUT=1 run_probe4 "$source_vars" probe2-0-config.sh probe10-0-source-config.sh probe10-source-start.sh)"
check "a refused input section is retried without it, and the log says so" \
  "$(printf '%s\n' "$out" | grep -c -E '^source_start_exit=0 |^source_start_attempts=2$|^source_input_section=0$|^source_pid_found=1$')" "4"
check "the retried config keeps binder, aidl and the thread events, and has no input section" \
  "$(grep -c -E 'binder/binder_transaction|atrace_categories: "aidl"|task/task_newtask|name: "linux.process_stats"' "$source_config_text") $(grep -c -E 'android_input_event_config|android.input.inputevent' "$source_config_text") $(wc -l <"$STUB_LOG/perfetto-starts" | tr -d ' ')" "4 0 2"
check "the refused attempt's output is kept" "$(grep -c 'unknown field' "$probe2_dir/arm-01-task-start-first.txt")" "1"
out="$(run_probe4 "$source_vars" probe2-0-config.sh probe7-task-copy.sh)"
check "the source trace is copied and removed" \
  "$(test -s "$probe2_dir/arm-01-task.perfetto-trace" && test ! -e "$trace_dir/fb-task-arm-01.perfetto-trace" && echo yes || echo no)" "yes"
rm -f "$STUB_LOG"/perfetto-stdin* "$STUB_LOG/perfetto-starts"
out="$(STUB_PERFETTO_FAILS=1 run_probe4 "$source_vars" probe2-0-config.sh probe10-0-source-config.sh probe10-source-start.sh)"
check "when both attempts fail the start says so and finds no pid" \
  "$(printf '%s\n' "$out" | grep -c -E '^source_start_exit=1 |^source_start_attempts=2$|^source_pid_found=0$')" "3"
out="$(run_probe4 "$source_vars
STAGE='start'" probe2-0-config.sh probe10-notifications.sh)"
check "notifications step prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
check "the app's one record is counted and no other app's" \
  "$(printf '%s\n' "$out" | grep -c '^notification_records_start=1$') $(grep -c 'other.app' "$probe2_dir/arm-01-notifications-start.txt")" "1 0"
out="$(run_probe4 "PREFIX='arm-01'
PKG='dev.framebind.composetwin'
STAGE='advance'" probe2-0-config.sh probe10-notifications.sh)"
check "an app with no record counts 0" "$(printf '%s\n' "$out" | grep -c '^notification_records_advance=0$')" "1"
check "the notification dump is asked without --noredact (the record's package is not redacted)" \
  "$(grep -c -e '--noredact' "$assets/probe10-notifications.sh" || true)" "0"
out="$(run_probe4 "PREFIX='99'
PKG='dev.framebind.gallery|dev.framebind.composetwin'
STAGE='cleanup'" probe2-0-config.sh probe10-notifications.sh)"
check "one line counts the records of both packages after the cleanup" \
  "$(printf '%s\n' "$out" | grep -c '^notification_records_cleanup=1$') $(grep -c 'other.app' "$probe2_dir/99-notifications-cleanup.txt")" "1 0"

# thread-history trace started at the arm's start.
plan_kt="$here/../android/lab-energy/src/androidTest/java/dev/framebind/lab/energy/ArmPlan.kt"
missing=0
for name in $(grep -o '"probe[A-Za-z0-9_-]*\.sh"' "$plan_kt" | tr -d '"' | sort -u); do
  [ -f "$assets/$name" ] || missing=$((missing + 1))
done
check "every script an arm plan names exists" "$missing" "0"
eight="$(sed -n '/val EIGHT = ArmPlan(/,/^        )$/p' "$plan_kt")"
check "probe 8 has 40 s windows" "$(printf '%s\n' "$eight" | grep -c 'armMs = 40_000L')" "1"
check "probe 8 dumps SurfaceFlinger after the window (the shared COMPOSITOR_AFTER list)" \
  "$(printf '%s\n' "$eight" | grep -c 'afterScripts = COMPOSITOR_AFTER') $(grep -c 'probe8-sf-dump.sh' "$plan_kt")" "1 1"
check "probe 8 turns the frame stats on" "$(printf '%s\n' "$eight" | grep -c 'frameStats = true')" "1"
check "probe 8 starts no trace at the arm's start" "$(printf '%s\n' "$eight" | grep -c 'armStartScripts\|probe7-task')" "0"
check "probe 8 runs each app and screen twice, the second pass backwards" \
  "$(printf '%s\n' "$eight" | grep -c 'passes = listOf(EIGHT_FIRST, EIGHT_FIRST.reversed())')" "1"
check "probe 8's screens are the feed and the transition of three apps" \
  "$(grep -c 'listOf("feed", "transition").flatMap' "$plan_kt")" "1"

# Probe 5 also runs the sheets with the island dialog in the gallery (open=s9) and the Compose twin
# (extra open=sheets-island), once per pass, as the sheets workload; the window is 40 s so that its
# 22 arms fit in the 27 minutes.
five="$(sed -n '/val FIVE = ArmPlan(/,/^        )$/p' "$plan_kt")"
arm_probe_kt="$here/../android/lab-energy/src/androidTest/java/dev/framebind/lab/energy/ArmProbe.kt"
check "probe 5 has 40 s windows" "$(printf '%s\n' "$five" | grep -c 'armMs = 40_000L')" "1"
check "probe 5 runs the island arms once in each pass, the second pass backwards" \
  "$(grep -c 'listOf("Gisland", "Cisland")' "$plan_kt") $(printf '%s\n' "$five" | grep -c 'passes = listOf(FIVE_FIRST, FIVE_FIRST.reversed())')" "1 1"
check "the gallery's island arm opens S9" \
  "$(grep -c '"Gisland" to app(GALLERY, "report=0,open=s9", ArmKind.SHEETS)' "$arm_probe_kt")" "1"
check "the Compose twin's island arm opens sheets-island" \
  "$(grep -c '"Cisland" to app(COMPOSE, "", ArmKind.SHEETS, "sheets-island")' "$arm_probe_kt")" "1"
check "there is no Flutter island arm" \
  "$(cat "$plan_kt" "$arm_probe_kt" | grep -c 'Fisland' || true)" "0"
check "the report compares Gisland with Cisland" \
  "$(grep -c '\["Gisland", "Cisland"\]' "$here/lab-energy-report.ts")" "1"

# Probe 9: what the gallery's transition costs per frame, and what its dim and its opaque path add.
# The transition workload of probes 5 and 8 in the gallery with the renderer's own defaults, with
# the old blended dim (dim=blend) and with opaque=0, and in the Compose twin; three passes, the second
# backwards, of 40 s windows; the scripts of probe 8, so that the frames each app presents and the
# rails give the energy per presented frame.
nine="$(sed -n '/val NINE = ArmPlan(/,/^        )$/p' "$plan_kt")"
check "probe 9 has 40 s windows" "$(printf '%s\n' "$nine" | grep -c 'armMs = 40_000L')" "1"
check "probe 9 runs its four arms in three passes, the second backwards" \
  "$(printf '%s\n' "$nine" | grep -c 'passes = listOf(NINE_FIRST, NINE_FIRST.reversed(), NINE_FIRST)') \
$(grep -c -F 'listOf("Gtransition", "GtransitionBlend", "GtransitionNoOpaque", "Ctransition")' "$plan_kt")" "1 1"
check "probe 9 uses probe 8's scripts around the window" \
  "$(printf '%s\n' "$nine" | grep -c 'beforeScripts = COMPOSITOR_BEFORE') $(printf '%s\n' "$nine" | grep -c 'afterScripts = COMPOSITOR_AFTER') $(printf '%s\n' "$eight" | grep -c 'beforeScripts = COMPOSITOR_BEFORE') $(printf '%s\n' "$eight" | grep -c 'afterScripts = COMPOSITOR_AFTER')" "1 1 1 1"
check "probe 9 turns the frame stats on and starts no trace at the arm's start" \
  "$(printf '%s\n' "$nine" | grep -c 'frameStats = true') $(printf '%s\n' "$nine" | grep -c 'armStartScripts\|probe7-task')" "1 0"
check "the scripts of probes 8 and 9 dump SurfaceFlinger's table and count the presented frames" \
  "$(sed -n '/val COMPOSITOR_AFTER/,/^        )$/p' "$plan_kt" | grep -c -e 'probe8-sf-dump.sh' -e 'probe7-sf-after.sh') $(sed -n '/val COMPOSITOR_BEFORE/,/^        )$/p' "$plan_kt" | grep -c 'probe7-sf-before.sh')" "2 1"
check "probe 9's gallery arms are the transition (open=s7) with the blended dim and with opaque=0, and depth=0 stays in the table" \
  "$(grep -c -e '"GtransitionBlend" to app(GALLERY, "report=0,open=s7,dim=blend", ArmKind.TRANSITION)' \
    -e '"GtransitionNoOpaque" to app(GALLERY, "report=0,open=s7,opaque=0", ArmKind.TRANSITION)' \
    -e '"GtransitionNoDepth" to app(GALLERY, "report=0,open=s7,depth=0", ArmKind.TRANSITION)' "$arm_probe_kt")" "3"
check "probe 9's Gtransition and Ctransition come from the heavy-screen table" \
  "$(grep -c -e 'heavy(ArmKind.TRANSITION, "s7", "transition")' "$arm_probe_kt")" "1"
check "depth and opaque are renderer lab keys, dim is a lab key and open=s7 is a lab screen" \
  "$(grep -c -e 'b"depth" => set_once' -e 'b"opaque" => set_once' -e 'b"dim" => set_once' "$here/../crates/framebind-host/src/lab_property/mod.rs") $(grep -c -e 'b"s7"' "$here/../crates/framebind-host/src/lab_property/mod.rs")" "3 1"

# Probe 11: the transition per push-and-pop cycle. The probe 9 workload and scripts with Gtransition and
# Ctransition taking turns, six each: G, C, G, C, G, C in the first pass and C, G, C, G, C, G in the
# second, so neither app always runs first.
eleven="$(sed -n '/val ELEVEN = ArmPlan(/,/^        )$/p' "$plan_kt")"
check "probe 11 has 40 s windows" "$(printf '%s\n' "$eleven" | grep -c 'armMs = 40_000L')" "1"
check "probe 11 runs Gtransition and Ctransition in turn, the second pass starting with Ctransition" \
  "$(printf '%s\n' "$eleven" | grep -c 'passes = listOf(ELEVEN_FIRST, ELEVEN_FIRST.reversed())') \
$(grep -c -F 'List(3) { listOf("Gtransition", "Ctransition") }.flatten()' "$plan_kt")" "1 1"
check "probe 11 uses probe 9's scripts around the window and turns the frame stats on" \
  "$(printf '%s\n' "$eleven" | grep -c 'beforeScripts = COMPOSITOR_BEFORE') $(printf '%s\n' "$eleven" | grep -c 'afterScripts = COMPOSITOR_AFTER') $(printf '%s\n' "$eleven" | grep -c 'frameStats = true') $(printf '%s\n' "$eleven" | grep -c 'armStartScripts\|probe7-task')" "1 1 1 0"
check "probe 11 writes its own folder" \
  "$(printf '%s\n' "$eleven" | grep -c 'outputDir = "/sdcard/Download/framebind-probe11"')" "1"
instrumentation_kt="$here/../android/lab-energy/src/androidTest/java/dev/framebind/lab/energy/EnergyProbeInstrumentation.kt"
check "the runner maps probe=11 to the plan" \
  "$(grep -c -E 'PROBE_ELEVEN = "11"|PROBE_ELEVEN ->' "$instrumentation_kt") $(grep -c -F 'ArmPlan.ELEVEN, keep)' "$instrumentation_kt")" "2 1"

# The gallery turns its frame report on itself unless the lab property holds `report=0`, and the
# twins pay nothing for it, so every gallery arm (and so the warm-up, which reads the same table)
# starts its property with `report=0`, as `compare.sh` does. The property has 91 bytes at most.
gallery_arms="$(grep -c 'app(GALLERY, "' "$arm_probe_kt" || true)"
report_off_arms="$(grep -c 'app(GALLERY, "report=0\(,[a-z0-9=,$]*\)\?"' "$arm_probe_kt" || true)"
check "the table has gallery arms" "$([ "$gallery_arms" -ge 11 ] && echo yes || echo no)" "yes"
check "every gallery arm's property starts with report=0" "$report_off_arms" "$gallery_arms"
check "no gallery arm leaves the report to the app's default" \
  "$(grep 'app(GALLERY, "' "$arm_probe_kt" | grep -c 'app(GALLERY, "\(open\|opaque\|depth\|partial\)\|app(GALLERY, ""' || true)" "0"
too_long=0
while IFS= read -r value; do
  [ "${#value}" -le 91 ] || too_long=$((too_long + 1))
done < <(grep -o 'app(GALLERY, "[^"]*"' "$arm_probe_kt" | sed 's/^app(GALLERY, "//; s/"$//; s/[$]key/s2/')
check "every gallery property fits the 91 bytes" "$too_long" "0"
check "the arms that ask for more than the report keep their keys" \
  "$(grep -c -e '"report=0,open=s2,opaque=0"' -e '"report=0,open=s6,depth=0,partial=1"' -e '"report=0,opaque=0"' \
    "$arm_probe_kt")" "3"

# The warm-up arm: the first arm of every arm probe reads high for every app (the 2026-12-03
# feed rerun), so probes 3, 4, 6, 7, 8, 9 and 11 start with an unmeasured arm of 120 s that runs the first
# measured arm's workload (probe 4's first arm is the floor, an empty activity, so its warm-up is
# the gallery's List flings). Probe 5 has none: 22 arms of 40 s leave no room under its guard.
plan_block() { sed -n "/val $1 = ArmPlan(/,/^        )\$/p" "$plan_kt"; }
check "the warm-up is 120 s" "$(grep -c 'const val WARM_UP_MS = 120_000L' "$plan_kt")" "1"
for entry in THREE:G FOUR:G FIVE:Gfeed SIX:rest SEVEN:S6 EIGHT:Gfeed NINE:Gtransition ELEVEN:Gtransition; do
  name="${entry%%:*}"
  label="${entry#*:}"
  check "the $name plan starts with a warm-up of the $label arm" \
    "$(plan_block "$name" | grep -c -F "warmUp = WarmUp(\"$label\", WARM_UP_MS)")" "1"
done
# Probe 5: 22 arms of 40 s and the warm-up come to about 1,815 s, so its timeout is 35 minutes and
# its guard 32 minutes (the other probes keep 27 and their own timeouts).
check "probe 5's guard is 32 minutes, the others' the default 27" \
  "$(plan_block FIVE | grep -c -F 'maxTestMs = 32 * 60_000L') $(grep -c 'maxTestMs = ' "$plan_kt") $(grep -c -F 'const val DEFAULT_MAX_TEST_MS = 27 * 60_000L' "$plan_kt")" "1 1 1"
check "the arm guard reads the plan's own limit" \
  "$(grep -c -F 'plan.maxTestMs' "$arm_probe_kt") $(grep -c -F 'const val MAX_TEST_MS' "$arm_probe_kt")" "1 0"
check "a warm-up case runs between the pin step and the first arm" \
  "$(grep -c -F 'warmUpCases + armCases' "$arm_probe_kt")" "1"
check "the warm-up writes a record and no arm's meta file" \
  "$(grep -c -F '"00-warmup.txt"' "$arm_probe_kt") $(grep -c 'writeMeta(' "$arm_probe_kt")" "1 2"
warm_up_fun="$(sed -n '/private fun runWarmUp/,/^    }$/p' "$arm_probe_kt")"
check "the warm-up runs no window script and no start script" \
  "$(printf '%s\n' "$warm_up_fun" | grep -c 'windowScript\|startArmScripts\|writeMeta')" "0"
check "the warm-up stops the apps and sets the arm's property" \
  "$(printf '%s\n' "$warm_up_fun" | grep -c 'stopAllApps()\|setProperty(')" "2"
check "the window length is a parameter, the warm-up's own" \
  "$(grep -c -F 'runWindow(app.kind, prepared.points, warmUp.ms)' "$arm_probe_kt")" "1"

# The compile step: the Test Lab probes install the APKs and never compiled them, so the JVM apps
# (the Compose twin above all) ran interpreted or JIT-compiled in their first arm (the 2026-12-04
# fair rerun). `compare.sh run` compiles every app with `cmd package compile -m speed -f` before
# its window; every arm probe does the same, in the pin step, which runs before the warm-up and
# the first arm. A plain `executeShellCommand` reaches `cmd` where a script in `sh` does not.
pin_fun="$(sed -n '/private fun pinBrightness/,/^    }$/p' "$arm_probe_kt")"
compile_fun="$(sed -n '/private fun compileApps/,/^    }$/p' "$arm_probe_kt")"
check "compare.sh compiles with -m speed -f" \
  "$(grep -c -F 'cmd package compile -m speed -f "$(app_pkg "$app")"' "$here/compare.sh")" "1"
check "every arm probe compiles its apps with -m speed -f, as compare.sh does" \
  "$(printf '%s\n' "$compile_fun" | grep -c -F 'cmd package compile -m speed -f $packageName')" "1"
check "the compile goes through the plain shell form" \
  "$(printf '%s\n' "$compile_fun" | grep -c 'shell.runPlain(')" "1"
check "the apps compiled are the plan's own: every label of every pass and the warm-up's" \
  "$(printf '%s\n' "$compile_fun" | grep -c -F 'plan.passes.flatten()') $(printf '%s\n' "$compile_fun" | grep -c -F 'plan.warmUp')" "1 1"
check "the probe's own empty activity is not compiled" \
  "$(printf '%s\n' "$compile_fun" | grep -c -F '!= LAB')" "1"
check "the pin step compiles the apps" "$(printf '%s\n' "$pin_fun" | grep -c 'compileApps()')" "1"
check "the pin step is the first case, before the warm-up and the arms" \
  "$(grep -c -F 'return listOf(ProbeCase("p${plan.tag}s0", "pinBrightness", ::pinBrightness)) +' "$arm_probe_kt")" "1"
check "the compile is recorded in 00-compile.txt, one line per app" \
  "$(printf '%s\n' "$compile_fun" | grep -c -F '"00-compile.txt"')" "1"
check "a failed compile is recorded and does not stop the run" \
  "$(printf '%s\n' "$compile_fun" | grep -c -E 'throw|error\(|require\(|check\(')" "0"
check "the compile log words are numbers only" \
  "$(printf '%s\n' "$compile_fun" | grep -c -E 'compile_apps=[$]|compile_failed=[$]')" "1"
# Every arm probe (3 to 9 and 11) builds its cases with ArmProbe, so each one compiles.
check "all eight arm plans run through the one ArmProbe" \
  "$(grep -c -E 'ArmProbe\(this, shell, assets, automation, ArmPlan\.[A-Z]+, keep\)' \
    "$(dirname "$arm_probe_kt")/EnergyProbeInstrumentation.kt") $(grep -c -E 'val [A-Z]+ = ArmPlan\(' "$plan_kt")" "8 8"

# The animation scales are set from Kotlin (a `settings` call from `sh` is a `cmd` call, which the
# shell route of Test Lab refuses, as `am`): no script to run against stubs, so the sources are read.
kt_dir="$here/../android/lab-energy/src/androidTest/java/dev/framebind/lab/energy"
scales_kt="$kt_dir/AnimationScales.kt"
arm_kt="$kt_dir/ArmProbe.kt"
check "the three scales are read and written as global settings" \
  "$(grep -c -E 'Settings.Global.(WINDOW|TRANSITION)_ANIMATION_SCALE|Settings.Global.ANIMATOR_DURATION_SCALE' \
    "$scales_kt" | awk '{ print ($1 >= 6) ? "yes" : "no" }')" "yes"
check "the scales are written with putFloat and, failing that, settings put global" \
  "$(grep -c -E 'Settings.Global.putFloat|settings put global (window|transition)_animation_scale|settings put global animator_duration_scale' \
    "$scales_kt")" "6"
check "the setup case records the scales to 00-animation-scales.txt" \
  "$(grep -c '"00-animation-scales.txt"' "$arm_kt")" "1"
check "the setup case sets all three to 1 unless the run keeps them" \
  "$(grep -c 'keepAnimationScales || animationScales.set(AnimationScales.NORMAL)' "$arm_kt")" "1"
check "the cleanup case restores the recorded scales and logs a read-back" \
  "$(grep -c -E 'animationScales.set\(old\)|animation_now_window_x100' "$arm_kt")" "2"
check "the logged scale words are numbers only" \
  "$(grep -o -E 'animation_(old|now)_(window|transition|animator)_x100=[$][a-z]+' "$arm_kt" | wc -l | tr -d ' ')" "6"
check "the runner reads animations=keep and gives it to every arm probe" \
  "$(grep -c -E 'ANIMATIONS_ARGUMENT|ArmPlan\.[A-Z]+, keep\)' "$kt_dir/EnergyProbeInstrumentation.kt")" "10"

# Probe 10 is written in Kotlin (ProbeTen.kt) around the scripts tested above: the sources are read.
ten_kt="$kt_dir/ProbeTen.kt"
# The permission, page and button steps of probes 10 and 12 are LiveUpdatePage.kt's, built by both.
page_kt="$kt_dir/LiveUpdatePage.kt"
missing=0
for name in $(grep -o '"probe[A-Za-z0-9_-]*\.sh"' "$ten_kt" | tr -d '"' | sort -u); do
  [ -f "$assets/$name" ] || missing=$((missing + 1))
done
check "every script probe 10 names exists" "$missing" "0"
check "the runner starts ProbeTen for probe=10" \
  "$(grep -c -E 'PROBE_TEN = "10"|PROBE_TEN -> ProbeTen\(this, shell, assets, automation\)' "$kt_dir/EnergyProbeInstrumentation.kt")" "2"
check "probe 10 logs nothing (Kotlin never logs)" "$(grep -c -E 'Log\.|println|Timber' "$ten_kt" || true)" "0"
check "the permission is granted with pm grant, plain form first, and checked by the package manager" \
  "$(grep -c -F 'shell.runPlain("pm grant $packageName $PERMISSION")' "$page_kt") $(grep -c -F 'packageManager.checkPermission(PERMISSION, packageName)' "$page_kt")" "1 1"
check "probe 10 builds the page steps from LiveUpdatePage and holds no copy of them" \
  "$(grep -c -F 'LiveUpdatePage(instrumentation, shell, automation, OUTPUT_DIR)' "$ten_kt") $(grep -c -E 'fun (grant|revoke|hasPermission|isClear|dragPage|bringIntoView|lookForButtons|openPluginsPage|systemBarPx)\(|class (LiveApp|Buttons)\b' "$ten_kt" || true)" "1 0"
# The checks below read the Kotlin as text, so each one reads the block its behaviour has to sit in
# (the lines between a start pattern and an end pattern), not the whole file: moving the line out of
# its guard fails the check. The limit: a block is found by its indentation, and a check cannot tell
# a line from a comment or a string of the same text.
block() { sed -n "/$2/,/$3/p" "$1"; }
had_block="$(block "$ten_kt" '^        if (!had) {$' '^        }$')"
check "the grant, and the record of it, sit inside the guard that the app lacks the permission" \
  "$(printf '%s\n' "$had_block" | grep -c -F 'grantedByProbe.add(app.packageName)') $(printf '%s\n' "$had_block" | grep -c -F 'held = page.grant(app.packageName, prefix)') $(grep -c -F 'grantedByProbe.add' "$ten_kt")" "1 1 1"
cleanup_block="$(block "$ten_kt" '^    fun cleanup(): String {$' '^    }$')"
check "the cleanup revokes exactly what the probe granted, and nothing else" \
  "$(printf '%s\n' "$cleanup_block" | grep -c -F 'for (packageName in grantedByProbe) log.appendLine(page.revoke(packageName))') $(grep -c -F 'revoke(' "$ten_kt")" "1 1"
check "the cleanup counts the notification records once, for both packages, after the revoke" \
  "$(printf '%s\n' "$cleanup_block" | grep -n -E 'revoke\(|notificationRecordsAfterCleanup\(' | cut -d: -f2 | tr -d ' ' | tr '\n' ',')" \
  "for(packageNameingrantedByProbe)log.appendLine(page.revoke(packageName)),log.appendLine(notificationRecordsAfterCleanup()),"
check "the cleanup's count is one line for both packages" \
  "$(grep -c -F '"STAGE" to "cleanup"' "$ten_kt") $(grep -c -F '"PKG" to "$GALLERY|$COMPOSE"' "$ten_kt")" "1 1"
check "the gallery arm sets report=0 and opens the page through Plugins, the twin through its open extra" \
  "$(grep -c -F 'LiveUpdateApp("G", GALLERY, "report=0", null, viaPlugins = true)' "$ten_kt") $(grep -c -F 'LiveUpdateApp("C", COMPOSE, "", "live-update", viaPlugins = false)' "$ten_kt")" "1 1"
check "the buttons the probe taps exist in the gallery's card and the twin's page" \
  "$(grep -c -E 'start_button\("Start"|button\("Advance"\)' "$here/../crates/framebind-gallery/src/plugins/live_update/mod.rs") $(grep -c -E 'AppButton\("Advance"|"Start" to Sample.PROGRESS' "$here/../benchmarks/android-compose/app/src/main/java/dev/framebind/composetwin/LiveUpdateScreen.kt")" "2 2"
check "Home lists a Plugins button, and the twin opens on live-update" \
  "$(grep -c -F 'Page::Plugins => "Plugins"' "$here/../crates/framebind-gallery/src/lib.rs") $(grep -c -F '"live-update" -> Screen.LIVE_UPDATE' "$here/../benchmarks/android-compose/app/src/main/java/dev/framebind/composetwin/StartScreen.kt")" "1 1"
tap_block="$(block "$ten_kt" '^    private fun tapWithTrace($' '^    }$')"
check "the trace starts before the first tap and is stopped in the finally" \
  "$(printf '%s\n' "$tap_block" | grep -n -E 'startTrace\(|runningTrace = prefix|input.tap\(buttons.start\)|} finally \{|stopTrace\(' | cut -d: -f2 | tr -d ' ' | tr '\n' ',')" \
  "log.appendLine(startTrace(prefix,app,meta)),runningTrace=prefix,valstart=input.tap(buttons.start),}finally{,log.appendLine(stopTrace(prefix)),"
check "the cleanup ends a trace an arm left running" \
  "$(printf '%s\n' "$cleanup_block" | grep -c -F 'runningTrace?.let { log.appendLine(stopTrace(it)) }')" "1"
check "the arm taps Start once and Advance twice, each time where Advance is now, 2.5 s apart" \
  "$(printf '%s\n' "$tap_block" | grep -c -E 'input.tap\(buttons.start\)') $(printf '%s\n' "$tap_block" | grep -c -F 'input.tap(currentAdvance(') $(printf '%s\n' "$tap_block" | grep -c -E 'input.tap\(buttons.advance\)' || true) $(grep -c -F 'const val ADVANCE_GAP_MS = 2_500L' "$ten_kt")" "1 2 0 1"
arm_block="$(block "$ten_kt" '^    private fun runArm(' '^    }$')"
check "the arm's meta file is written in a finally, so an arm that threw is still listed" \
  "$(printf '%s\n' "$arm_block" | sed -n '/} finally {/,$p' | grep -c -F 'shell.writeText(OUTPUT_DIR, "$prefix-meta.txt"') $(printf '%s\n' "$arm_block" | grep -c -F 'shell.writeText(OUTPUT_DIR, "$prefix-meta.txt"')" "1 1"
check "an arm past the time guard is skipped before it starts anything, below Test Lab's 10 minutes" \
  "$(printf '%s\n' "$arm_block" | sed -n '/try {/,/} finally {/p' | grep -c -F 'if (pastDeadline())') $(grep -c -E 'const val MAX_TEST_MS = (3|4|5|6|7|8)[0-9]{2}_000L' "$ten_kt")" "1 1"
check "the page is moved with a drag that holds before it lifts, never a fling" \
  "$(grep -c -E 'input\.fling\(' "$page_kt") $(grep -c -F 'input.drag(' "$page_kt") $(block "$kt_dir/ProbeInput.kt" '^    fun drag(' '^    }$' | grep -c -E 'Thread.sleep\(holdMs\)')" "0 2 1"
check "Start and Advance are accepted anywhere on screen when both are clear of the system bars" \
  "$(grep -c -E 'START_BAND_(TOP|BOTTOM)' "$page_kt") $(grep -c -F 'isClear(' "$page_kt" | awk '{ print ($1 >= 3) ? "yes" : "no" }') $(grep -c -E 'status_bar_height|navigation_bar_height' "$page_kt")" "0 yes 2"

# Probe 12: one trace per round (config and start scripts), then the Kotlin around them.
rm -f "$STUB_LOG"/perfetto-stdin* "$STUB_LOG/perfetto-starts" "$probe2_dir"/arm-01-r03* "$trace_dir"/fb-task-arm-01-r03*
round_vars="PREFIX='arm-01-r03'
PKG='dev.framebind.gallery'
LIVE_MS='30000'"
out="$(run_probe4 "$round_vars" probe2-0-config.sh probe12-0-live-config.sh probe12-live-start.sh)"
check "round start prints only word=number lines" "$(printf '%s\n' "$out" | pairs_only)" "0"
check "the round trace starts, its pid is kept, and so is the app's" \
  "$(printf '%s\n' "$out" | grep -c -E '^live_start_exit=0 |^live_pid_found=1$|^app_pid_found=1$') $(tr -d '\n' <"$probe2_dir/arm-01-r03-task-pid.txt") $(tr -d '\n' <"$probe2_dir/arm-01-r03-app-pid.txt")" "3 4242 1234"
round_config_text="$STUB_LOG/perfetto-stdin-fb-task-arm-01-r03.perfetto-trace"
for field in 'ftrace_events: "sched/sched_switch"' 'ftrace_events: "task/task_newtask"' \
  'ftrace_events: "binder/binder_transaction"' 'atrace_categories: "aidl"' \
  'atrace_apps: "dev.framebind.lab.energy"' 'name: "linux.process_stats"' 'scan_all_processes_on_start: true' \
  'write_into_file: true' 'flush_period_ms: 1000' 'duration_ms: 30000' 'target_buffer: 0' 'target_buffer: 1'; do
  check "round config has $field" "$(grep -c -F "$field" "$round_config_text")" "1"
done
check "sched_switch is a plain event: compact_sched is off" \
  "$(sed -n '/compact_sched {/,/}/p' "$round_config_text" | grep -c -F 'enabled: false')" "1"
check "the round config has two buffers, no input source, and names no app but the test's" \
  "$(grep -c '^buffers {$' "$round_config_text") $(grep -c -E 'android_input_event_config|android.input.inputevent' "$round_config_text") $(grep -c 'atrace_apps' "$round_config_text")" "2 0 1"
check "the round config's app is the lab APK's application id" \
  "$(grep -c -F 'applicationId = "dev.framebind.lab.energy"' "$here/../android/lab-energy/build.gradle.kts")" "1"
out="$(run_probe4 "$round_vars" probe2-0-config.sh probe7-task-copy.sh)"
check "the round trace is copied under its round's name and removed" \
  "$(test -s "$probe2_dir/arm-01-r03-task.perfetto-trace" && test ! -e "$trace_dir/fb-task-arm-01-r03.perfetto-trace" && echo yes || echo no)" "yes"
rm -f "$STUB_LOG"/perfetto-stdin* "$STUB_LOG/perfetto-starts"
out="$(STUB_PERFETTO_FAILS=1 run_probe4 "$round_vars" probe2-0-config.sh probe12-0-live-config.sh probe12-live-start.sh)"
check "a round trace that does not start says so and finds no pid" \
  "$(printf '%s\n' "$out" | grep -c -E '^live_start_exit=1 |^live_pid_found=0$')" "2"

twelve_kt="$kt_dir/ProbeTwelve.kt"
missing=0
for name in $(grep -o '"probe[A-Za-z0-9_-]*\.sh"' "$twelve_kt" | tr -d '"' | sort -u); do
  [ -f "$assets/$name" ] || missing=$((missing + 1))
done
check "every script probe 12 names exists" "$missing" "0"
check "the runner starts ProbeTwelve for probe=12" \
  "$(grep -c -E 'PROBE_TWELVE = "12"|PROBE_TWELVE ->|ProbeTwelve\(this, shell, assets, automation\)' "$kt_dir/EnergyProbeInstrumentation.kt")" "3"
check "probe 12 logs nothing (Kotlin never logs)" \
  "$(grep -c -E 'Log\.|println|Timber' "$twelve_kt" "$kt_dir/LiveUpdatePage.kt" | tr '\n' ' ')" \
  "$twelve_kt:0 $kt_dir/LiveUpdatePage.kt:0 "
check "the marker names are the reader's" \
  "$(grep -o -E 'MARKER_(START|ADVANCE) = "[a-z_]+"' "$twelve_kt" | tr '\n' ',') $(grep -o -E 'MARKER_(START|ADVANCE) = "[a-z_]+"' "$here/lab-energy-live.ts" | tr '\n' ',')" \
  'MARKER_START = "fb_tap_start",MARKER_ADVANCE = "fb_tap_advance", MARKER_START = "fb_tap_start",MARKER_ADVANCE = "fb_tap_advance",'
check "20 rounds an app, Advance 3.5 s after Start, the compile as the arm probes do" \
  "$(grep -c -F 'const val ROUNDS = 20' "$twelve_kt") $(grep -c -F 'const val POST_WAIT_MS = 3_500L' "$twelve_kt") $(grep -c -F 'shell.runPlain("cmd package compile -m speed -f $packageName")' "$twelve_kt")" "1 1 1"
timeout_min="$(printf '%s' "$expected_probe12" | sed -n 's/.*--timeout \([0-9]*\)m.*/\1/p')"
guard_ms="$(sed -n 's/.*const val MAX_TEST_MS = \([0-9_]*\)L.*/\1/p' "$twelve_kt" | tr -d _)"
check "the time guard leaves two minutes of the timeout for the cleanup" \
  "$([ $((guard_ms / 60000 + 2)) -le "$timeout_min" ] && echo yes || echo no)" "yes"
tap_block="$(block "$twelve_kt" '^    private fun tapWithMarker($' '^    }$')"
check "the clock stamp, the marker and then the tap, nothing between the marker and the tap" \
  "$(printf '%s\n' "$tap_block" | grep -n -E 'elapsedRealtimeNanos|Trace.beginSection\(marker\)|Trace.endSection\(\)|input.tap\(at\)' | cut -d: -f2 | tr -d ' ' | tr '\n' ',')" \
  "valstamp=SystemClock.elapsedRealtimeNanos(),Trace.beginSection(marker),Trace.endSection(),valcounts=input.tap(at),"
round_block="$(block "$twelve_kt" '^    private fun oneRound($' '^    }$')"
check "a round starts its trace before the first tap and stops it in the finally" \
  "$(printf '%s\n' "$round_block" | grep -n -E 'startTrace\(|runningTrace = round|MARKER_START|} finally \{|stopTrace\(' | cut -d: -f2 | tr -d ' ' | tr '\n' ',')" \
  "log.appendLine(startTrace(round,app)),runningTrace=round,valstart=tapWithMarker(MARKER_START,buttons.start,input,\"\${key}_start_ns\",meta),}finally{,log.appendLine(stopTrace(round)),"
check "a round reads no screen, no notification dump and no accessibility connection" \
  "$(printf '%s\n' "$round_block" | grep -c -E 'findStart|findAdvance|reader|recordNotifications|dumpsys|withAccessibility|roots\(')" "0"
rounds_block="$(block "$twelve_kt" '^    private fun runRounds($' '^    }$')"
check "accessibility goes off before the first round, and the records are read after the last" \
  "$(printf '%s\n' "$rounds_block" | grep -n -E 'withoutAccessibility\(\)|oneRound\(|checkButtonsAfterRounds\(|recordNotifications\(' | cut -d: -f2 | tr -d ' ' | tr '\n' ',')" \
  "log.appendLine(\"accessibility_off_ok=\${flag(automation.withoutAccessibility())}\"),oneRound(app,prefix,done+1,buttons,input,log,meta),log.appendLine(checkButtonsAfterRounds(buttons,meta)),log.appendLine(recordNotifications(prefix,app,\"last\")),"
moved_block="$(block "$twelve_kt" '^    private fun checkButtonsAfterRounds($' '^    }$')"
check "after the rounds accessibility goes on, Start and Advance are found again, and the meta file says if they moved" \
  "$(printf '%s\n' "$moved_block" | grep -n -E 'withAccessibility\(\)|findStart\(\)|findAdvance\(\)|meta.add\("start_moved|meta.add\("advance_moved' | cut -d: -f2 | tr -d ' ' | tr '\n' ',')" \
  'automation.withAccessibility(),valstart=page.findStart(),valadvance=page.findAdvance(),meta.add("start_moved=$startMoved"),meta.add("advance_moved=$advanceMoved"),'
twelve_arm="$(block "$twelve_kt" '^    private fun runArm(' '^    }$')"
check "the arm's meta file is written in a finally, and no arm starts past the guard" \
  "$(printf '%s\n' "$twelve_arm" | sed -n '/} finally {/,$p' | grep -c -F 'shell.writeText(OUTPUT_DIR, "$prefix-meta.txt"') $(printf '%s\n' "$twelve_arm" | sed -n '/try {/,/} finally {/p' | grep -c -F 'if (pastDeadline())')" "1 1"
twelve_had="$(block "$twelve_kt" '^        if (!had) {$' '^        }$')"
twelve_cleanup="$(block "$twelve_kt" '^    fun cleanup(): String {$' '^    }$')"
check "the permission is granted only where the app lacks it, and the cleanup revokes exactly that" \
  "$(printf '%s\n' "$twelve_had" | grep -c -F 'grantedByProbe.add(app.packageName)') $(grep -c -F 'grantedByProbe.add' "$twelve_kt") $(printf '%s\n' "$twelve_cleanup" | grep -c -F 'for (packageName in grantedByProbe) log.appendLine(page.revoke(packageName))') $(printf '%s\n' "$twelve_cleanup" | grep -c -F 'runningTrace?.let { log.appendLine(stopTrace(it)) }')" "1 1 1 1"
check "the gallery arm opens through Plugins with report=0, the twin through its open extra" \
  "$(grep -c -F 'LiveUpdateApp("G", GALLERY, "report=0", null, viaPlugins = true)' "$twelve_kt") $(grep -c -F 'LiveUpdateApp("C", COMPOSE, "", "live-update", viaPlugins = false)' "$twelve_kt")" "1 1"

# A process that is not running has no section; the other processes are still read.
out="$(STUB_NO_SYSTEM_SERVER=1 run_probe4 "$probe4_vars" probe2-0-config.sh probe4-0-snapshot.sh \
  probe4-snap-after.sh)"
check "a missing process is not an error" "$(printf '%s\n' "$out" | grep -c 'cpu_after_processes=2')" "1"

if [ "$failures" -ne 0 ]; then
  echo "$failures case(s) failed" >&2
  exit 1
fi
echo "all cases passed"
