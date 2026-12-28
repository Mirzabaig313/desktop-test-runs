#!/usr/bin/env bash
# Measures energy, CPU and frames of the gallery and its twins on a Pixel in Firebase Test Lab. It
# builds the probe's two APKs (Gradle module :lab-energy) and prints the `gcloud firebase test
# android run` command, or runs it with --run.
# Usage: lab-energy.sh [--probe <n>] [--run] [--no-build] [--animations set|keep]
#                      [--gallery <apk>] [--compose <apk>] [--flutter <apk>] [--device <spec>]
#   --probe       what to measure (default 1). C and F need the Compose and the Flutter twin's APK.
#        1        what a shell can read on the phone
#        2        what works on a user build: power rails, `dumpsys powerstats`, starting an app
#        3  C F   energy at a List fling, the gallery with and without its opaque path
#        4  C F   CPU power by thread and process
#        5  C F   the heavy screens: feed, sheets, transition, island dialog
#        6  C F   resting screens
#        7        the gallery's own frames on its resting screens
#        8  C F   the compositor's work per presented frame
#        9  C     the transition's GPU cost per frame, with the old dim and without the opaque path
#        10 C     which trace sources see a live update
#        11 C     the transition's GPU energy per push and pop
#        12 C     the cost of starting and advancing a live update
#   --run         run the command with gcloud, after printing it
#   --no-build    use the probe's APKs of the last build
#   --animations  probes 3 to 9 and 11: `set` (default) puts the phone's three animation scales to 1
#                 for the run, `keep` leaves them
#   --gallery, --compose, --flutter   the release APKs (default: where each build writes it)
#   --device      gcloud's --device value (default: model=shiba,version=36)
#
# The gallery and the twins are not built here (scripts/build-android.sh release, AGENTS.md
# "Commands", benchmarks/android-flutter/README.md). gcloud has to be signed in to a Firebase
# project. This script reads and prints no credential and no project id.
#
# The probe's files come back in the results bucket, from /sdcard/Download/framebind-probe<n>/. Read
# them with bun: scripts/lab-energy-report.ts for probe 3, lab-energy-cpu-report.ts for 4 to 9 and
# 11, lab-energy-sources-report.ts for 10 and lab-energy-live-report.ts for 12. Probes 3 to 9 and 11
# start with a warm-up of 120 s that is not measured, since the first arm reads high for every app.
#
# LAB_ENERGY_ANDROID_DIR (the Gradle root) and LAB_ENERGY_STAMP (the date in the results folder's
# name) are for the tests.
set -euo pipefail

usage() {
  echo "usage: $0 [--probe 1|2|3|4|5|6|7|8|9|10|11|12] [--animations set|keep] [--run] [--no-build]" \
    "[--gallery <apk>] [--compose <apk>] [--flutter <apk>] [--device <spec>]" >&2
  exit 2
}

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
android_dir="$(cd "${LAB_ENERGY_ANDROID_DIR:-$script_dir/../android}" && pwd)"
gallery_apk="$android_dir/gallery/build/outputs/apk/release/gallery-release.apk"
framebind_dir="$(dirname "$android_dir")"
compose_apk="$framebind_dir/benchmarks/android-compose/app/build/outputs/apk/release/app-release.apk"
flutter_apk="$framebind_dir/benchmarks/android-flutter/build/app/outputs/flutter-apk/app-arm64-v8a-release.apk"
device="model=shiba,version=36"
do_run=0
do_build=1
probe=1
animations="set"

while [ $# -gt 0 ]; do
  case "$1" in
    --animations)
      [ $# -ge 2 ] || usage
      case "$2" in
        set | keep) animations="$2" ;;
        *) usage ;;
      esac
      shift
      ;;
    --probe)
      [ $# -ge 2 ] || usage
      case "$2" in
        1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | 12) probe="$2" ;;
        *) usage ;;
      esac
      shift
      ;;
    --run) do_run=1 ;;
    --no-build) do_build=0 ;;
    --gallery)
      [ $# -ge 2 ] || usage
      gallery_apk="$2"
      shift
      ;;
    --compose)
      [ $# -ge 2 ] || usage
      compose_apk="$2"
      shift
      ;;
    --flutter)
      [ $# -ge 2 ] || usage
      flutter_apk="$2"
      shift
      ;;
    --device)
      [ $# -ge 2 ] || usage
      device="$2"
      shift
      ;;
    *) usage ;;
  esac
  shift
done

if [ "$animations" = keep ] && { [ "$probe" -lt 3 ] || [ "$probe" -eq 10 ] || [ "$probe" -eq 12 ]; }; then
  echo "error: --animations keep applies to probes 3 to 9 and 11 (probes 1, 2, 10 and 12 do not touch the scales)" >&2
  exit 2
fi

# Refuse anything but key=value pairs before it reaches a command line.
case "$device" in
  *[!A-Za-z0-9=,._-]* | "") echo "error: --device takes gcloud's key=value pairs, such as model=shiba,version=36" >&2; exit 2 ;;
esac

if [ ! -f "$gallery_apk" ]; then
  echo "error: the gallery's release APK is missing: $gallery_apk" >&2
  echo "build it first: scripts/build-android.sh release" >&2
  exit 1
fi

additional_apks="$gallery_apk"
# Probes 3 to 6 and 8 need both twins, 9 to 12 only the Compose twin.
twin_apks=()
if { [ "$probe" -ge 3 ] && [ "$probe" -le 6 ]; } || [ "$probe" -eq 8 ]; then
  twin_apks=("$compose_apk" "$flutter_apk")
elif [ "$probe" -ge 9 ]; then
  twin_apks=("$compose_apk")
fi
for apk in ${twin_apks[@]+"${twin_apks[@]}"}; do
  if [ ! -f "$apk" ]; then
    echo "error: a twin's release APK is missing: $apk" >&2
    echo "build it first: see the Compose twin's line in AGENTS.md (Commands) and" >&2
    echo "benchmarks/android-flutter/README.md (Build and test)" >&2
    exit 1
  fi
  additional_apks="$additional_apks,$apk"
done
case "$additional_apks" in
  *" "*) echo "error: a path with a space cannot go in --additional-apks" >&2; exit 2 ;;
esac

if [ "$do_build" -eq 1 ]; then
  (cd "$android_dir" && ./gradlew :lab-energy:assembleDebug :lab-energy:assembleDebugAndroidTest)
fi

app_apk="$android_dir/lab-energy/build/outputs/apk/debug/lab-energy-debug.apk"
test_apk="$android_dir/lab-energy/build/outputs/apk/androidTest/debug/lab-energy-debug-androidTest.apk"
for apk in "$app_apk" "$test_apk"; do
  if [ ! -f "$apk" ]; then
    echo "error: the probe's APK is missing: $apk" >&2
    exit 1
  fi
done

stamp="${LAB_ENERGY_STAMP:-$(date +%Y-%m-%d-%H%M%S)}"
results_dir="framebind-lab-energy-probe-$stamp"
timeout="10m"
if [ "$probe" -ge 2 ]; then
  results_dir="framebind-lab-energy-probe$probe-$stamp"
fi
if [ "$probe" -ge 3 ]; then
  timeout="30m"
fi
if [ "$probe" -eq 5 ]; then
  timeout="35m"
fi
if [ "$probe" -eq 7 ]; then
  timeout="20m"
fi
if [ "$probe" -eq 8 ] || [ "$probe" -eq 9 ] || [ "$probe" -eq 11 ]; then
  timeout="25m"
fi
if [ "$probe" -eq 10 ]; then
  timeout="10m"
fi
if [ "$probe" -eq 12 ]; then
  timeout="15m"
fi

# --app is the probe's small app. --test instruments that app and reaches the others, which are
# installed as extra APKs.
cmd=(
  gcloud firebase test android run
  --type instrumentation
  --app "$app_apk"
  --test "$test_apk"
  --additional-apks "$additional_apks"
  --device "$device"
)
if [ "$probe" -ge 2 ]; then
  # gcloud passes these on as `am instrument -e probe <n>`.
  env_vars="probe=$probe"
  if [ "$animations" = keep ]; then
    env_vars="$env_vars,animations=keep"
  fi
  cmd+=(--environment-variables "$env_vars")
fi
cmd+=(--timeout "$timeout")
if [ "$probe" -eq 11 ] || [ "$probe" -eq 12 ]; then
  # Test Lab's recorder is a virtual display that SurfaceFlinger composes with the GPU, which would
  # change what probes 11 and 12 read.
  cmd+=(--no-record-video)
fi
cmd+=(
  --directories-to-pull /sdcard/Download
  --results-dir "$results_dir"
)

# Quote only what the shell would change, so the printed line pastes as it is.
quote() {
  case "$1" in
    "" | *[!A-Za-z0-9_./=:,+@%-]*) printf '%q' "$1" ;;
    *) printf '%s' "$1" ;;
  esac
}
line="$(quote "${cmd[0]}")"
for word in "${cmd[@]:1}"; do
  line+=" $(quote "$word")"
done
echo "$line"

if [ "$do_run" -eq 1 ]; then
  if ! command -v gcloud >/dev/null 2>&1; then
    echo "error: gcloud is not installed or not on PATH" >&2
    exit 1
  fi
  "${cmd[@]}"
fi
