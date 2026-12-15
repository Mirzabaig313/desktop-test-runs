#!/usr/bin/env bash
# The probe for GPU energy on a Pixel through Firebase Test Lab (lab tooling, never shipped).
# It checks that the release gallery APK exists (it does not build it: scripts/build-android.sh
# release does), builds the probe's two APKs with Gradle (module :lab-energy), and prints the
# `gcloud firebase test android run` command that runs the probe on a Test Lab Pixel. With
# --run it runs that command.
# Usage: lab-energy.sh [--probe 1|2|3|4|5|6|7|8|9|10|11|12] [--run] [--no-build] [--gallery <apk>]
#                      [--compose <apk>] [--flutter <apk>] [--device <spec>]
#   --probe       12: the Live Updates measure (plan 2026-12-03-live-updates-plugin.md; design
#                 section 12) in the gallery (its Plugins page) and the Compose twin (`--es open
#                 live-update`), release builds, 20 rounds each. Probe 10's answer decides what is
#                 measured: a trace marker the test writes before each tap, system_server's
#                 `enqueueNotificationWithTag` slice, scheduling and binder. The first arm compiles
#                 both apps; each arm grants POST_NOTIFICATIONS with `pm grant` where it is lacking (revoked at the
#                 end where the probe granted it), rehearses one Start and one Advance with
#                 accessibility on, switches accessibility off, and runs the rounds; each round is a
#                 Perfetto trace of its own (Start, 3.5 s, Advance, 2.5 s). Files in
#                 /sdcard/Download/framebind-probe12/; read them with
#                 `bun scripts/lab-energy-live-report.ts <folder>`. Needs the Compose twin's APK and no
#                 Flutter APK; adds `--environment-variables probe=12`, `--timeout 15m` (the test
#                 takes about 9 minutes; the probe starts no arm or round after 12) and
#                 `--no-record-video`, since the recorder is a virtual display that SurfaceFlinger
#                 composes with the GPU. Takes no `--animations`.
#                 11: the transition's GPU energy per push-and-pop cycle, the gallery's against the
#                 Compose twin's: probe 9's workload (tap the first "Open", Back, every 4 s), scripts and
#                 recording, with only `Gtransition` and `Ctransition`, taking turns six times each
#                 (G, C, G, C, G, C, then C, G, C, G, C, G; 12 arms of 40 s), and with Test Lab's screen
#                 recording off: the recorder is a virtual display that SurfaceFlinger composes with the
#                 GPU, and its client composition rose in the middle of three of five probe 9 runs.
#                 Files in /sdcard/Download/framebind-probe11/; read them with
#                 `bun scripts/lab-energy-cpu-report.ts <folder> --gpu-floor <mW>`. Needs the Compose
#                 twin's APK and no Flutter APK; adds `--environment-variables probe=11`,
#                 `--timeout 25m` and `--no-record-video` (only this probe gets the flag).
#                 10: the source probe of the Live Updates measure (plan
#                 2026-12-03-live-updates-plugin.md, task 8; design section 12): which of three Perfetto
#                 sources reach a trace recorded from the test on a user build while a live update is
#                 started and advanced: `android.input.inputevent`, the ftrace event
#                 `binder/binder_transaction`, and the atrace category `aidl`. Two arms, the gallery
#                 (its Plugins page) and the Compose twin (`--es open live-update`), each: grant
#                 POST_NOTIFICATIONS with `pm grant` (revoked at the end when the app did not have
#                 it), start a trace, tap Start and Advance twice, stop the trace, and write what
#                 `dumpsys notification` holds for the app. Files in /sdcard/Download/framebind-probe10/;
#                 read them with `bun scripts/lab-energy-sources-report.ts <folder>`. Needs the
#                 Compose twin's APK and no Flutter APK; adds `--environment-variables probe=10` and
#                 `--timeout 10m`. Takes no `--animations`.
#                 9: what the navigator's darkened dim and the gallery's opaque path do to the
#                 transition's GPU cost per frame: the transition screen (tap the first "Open",
#                 Back, every 4 s) in the gallery (Gtransition), the gallery with the old blended
#                 dim, `dim=blend` (GtransitionBlend), the gallery with `opaque=0`
#                 (GtransitionNoOpaque) and the Compose twin (Ctransition), 12 arms of 40 s in
#                 three passes (the second backwards). Each arm records what probe 8's arms
#                 record (the rails, SurfaceFlinger's presented frames for the app's layer, the
#                 /proc CPU), so the GPU energy per presented frame can be computed. Files in /sdcard/Download/framebind-probe9/;
#                 read them with `bun scripts/lab-energy-cpu-report.ts <folder>`. Needs the Compose
#                 twin's APK and no Flutter APK; adds `--environment-variables probe=9` and
#                 `--timeout 25m`.
#                 8: what the compositor does per presented frame of each app's own layer: the
#                 feed and the transition screens in the gallery, the Compose twin and the
#                 Flutter twin, 12 arms of 40 s (each app and screen twice, the second pass
#                 backwards). Each arm records SurfaceFlinger's frame counts for the app's layer,
#                 `dumpsys SurfaceFlinger` whole (the composition type of each layer), the /proc CPU
#                 of the app, surfaceflinger and system_server, and the rails. Files in
#                 /sdcard/Download/framebind-probe8/; read them with
#                 `bun scripts/lab-energy-cpu-report.ts <folder>`. Needs the twins' APKs; adds
#                 `--environment-variables probe=8` and `--timeout 25m`.
#                 7: why the gallery's S6 and S7 cost as much as drawing every refresh: 8 arms of
#                 40 s (S6 three times, S7 three times, the List at rest twice, rotating order),
#                 the gallery only (no twin APKs). Each arm records the gallery's own `frames=`
#                 lines, SurfaceFlinger's frame counts for its layer, and a thread-history trace
#                 that starts before the gallery does (thread creation and renames). Files in
#                 /sdcard/Download/framebind-probe7/; read them with
#                 `bun scripts/lab-energy-cpu-report.ts <folder>`. Adds
#                 `--environment-variables probe=7` and `--timeout 20m`.
#                 6: resting screens, no input, 12 arms of 60 s in three rotating passes: the
#                 gallery's List page (rest), S6 (the feed with a spinner), S6 with runs and no
#                 depth (S6r), and with stage 3's partial redraw too (S6p). Files in
#                 /sdcard/Download/framebind-probe6/; read them with the cpu report.
#                 5: the heavy screens in the gallery (G), the Compose twin (C) and the Flutter
#                 twin (F): feed, sheets and transition, and the sheets with the island dialog in
#                 G and C (Gisland, Cisland): 22 arms of 40 s in two passes (the second
#                 backwards). The sheets and transition arms tap positions found before the
#                 window. Files in /sdcard/Download/framebind-probe5/; read them with
#                 `bun scripts/lab-energy-cpu-report.ts <folder>`. Probes 5 and 6 add
#                 `--environment-variables probe=<n>`, the twins' APKs and `--timeout 30m` (probe 5: 35m).
#                 4: where the CPU power goes: 14 arms of 60 s in two passes (the second backwards):
#                 floor (the probe's empty activity), G, GF (the card feed), C, F, GF0 (the feed,
#                 stage 2 off), rest (the gallery's List with no input). Besides the rails trace,
#                 each arm records /proc readings of every thread of the app, surfaceflinger and
#                 system_server, the cpufreq time in state, and a Perfetto scheduling trace. Files
#                 in /sdcard/Download/framebind-probe4/; read them with
#                 `bun scripts/lab-energy-cpu-report.ts <folder>`. Adds
#                 `--environment-variables probe=4`, the twins' APKs, and `--timeout 30m`.
#                 3: the energy A/B, 16 arms of 60 s (the gallery with the renderer property empty
#                 and with opaque=0, the Compose twin, the Flutter twin; two rounds of G, G0, C,
#                 F, F, C, G0, G), files in /sdcard/Download/framebind-probe3/; read them with
#                 `bun scripts/lab-energy-report.ts <folder>`. Probe 3 adds
#                 `--environment-variables probe=3`, installs the twins' release APKs beside the
#                 gallery, and sets `--timeout 30m` (the test takes about 24 minutes).
#                 1 (default): the shell probe, files in /sdcard/Download/framebind-probe/.
#                 2: the probe of the routes that work on a user build (a Perfetto trace of the
#                 power rails, `dumpsys powerstats`, the gallery started, flung and killed from
#                 the test itself), files in /sdcard/Download/framebind-probe2/. Probe 2 adds
#                 `--environment-variables probe=2`, which gcloud passes to `am instrument` as
#                 `-e probe 2`; the runner reads it.
#                 Every arm probe (3 to 9 and 11) starts with an unmeasured warm-up arm of 120 s, which runs
#                 the first arm's workload and writes `00-warmup.txt` and no arm files, because the
#                 first arms of a run read high for every app; it adds about 2.5 minutes inside the
#                 timeouts above. Probe 5 (22 arms of 40 s, about 1,815 s with the warm-up) takes
#                 `--timeout 35m` instead of 30m, with its own guard of 32 minutes in ArmPlan.kt.
#   --run         run the command with gcloud, after printing it
#   --animations  probes 3 to 9 and 11: `set` (default) or `keep`. The probe records the phone's three
#                 animation scales (`00-animation-scales.txt`, hundredths in the log), sets all
#                 three to 1 for the run and restores them at the end; `keep` adds
#                 `animations=keep` to `--environment-variables` and leaves them as they are
#   --no-build    skip the Gradle build; the two probe APKs must exist already
#   --gallery    the gallery's release APK, which Test Lab installs beside the probe
#                 (default: android/gallery/build/outputs/apk/release/gallery-release.apk)
#   --compose     probes 3 to 6 and 8 to 12: the Compose twin's release APK (default:
#                 benchmarks/android-compose/app/build/outputs/apk/release/app-release.apk;
#                 build it with the "Native twin tests and builds" line of AGENTS.md)
#   --flutter     probes 3 to 6 and 8: the Flutter twin's release APK (default:
#                 benchmarks/android-flutter/build/app/outputs/flutter-apk/app-arm64-v8a-release.apk;
#                 build it as benchmarks/android-flutter/README.md says)
#   --device      the Test Lab device, as gcloud's --device value (default: model=shiba,version=36;
#                 `gcloud firebase test android models list` shows the models)
# The Firebase project and the sign-in come from the maintainer's own gcloud configuration
# (`gcloud auth login`, `gcloud config set project <id>`); this script reads and prints no
# credential and no project id. The probe's files come back under Cloud Storage in the results
# folder named after the run's date; `--directories-to-pull /sdcard/Download` copies the folder
# /sdcard/Download/framebind-probe/ (probe 2: framebind-probe2/) that the probe writes.
# For tests: LAB_ENERGY_ANDROID_DIR (default: android/ beside this script's folder) is the Gradle
# root, and LAB_ENERGY_STAMP (default: the current date and time) is the results folder's date.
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

# A device spec is gcloud's key=value pairs; refuse anything else before it reaches a command line.
case "$device" in
  *[!A-Za-z0-9=,._-]* | "") echo "error: --device takes gcloud's key=value pairs, such as model=shiba,version=36" >&2; exit 2 ;;
esac

if [ ! -f "$gallery_apk" ]; then
  echo "error: the gallery's release APK is missing: $gallery_apk" >&2
  echo "build it first: scripts/build-android.sh release" >&2
  exit 1
fi

additional_apks="$gallery_apk"
# Probes 3 to 6 and 8 install both twins beside the gallery, probes 9 to 12 only the Compose twin
# (they run the gallery and Compose arms); gcloud takes the list comma-separated.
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

# --app is the probe's small app and --test its instrumentation APK, which targets the app's
# package and so can reach the other apps, which are installed as extra APKs.
cmd=(
  gcloud firebase test android run
  --type instrumentation
  --app "$app_apk"
  --test "$test_apk"
  --additional-apks "$additional_apks"
  --device "$device"
)
if [ "$probe" -ge 2 ]; then
  # gcloud mirrors these as `am instrument -e probe <n>`; the runner picks the probe from it.
  env_vars="probe=$probe"
  if [ "$animations" = keep ]; then
    # Read by the arm probes (3 to 9 and 11).
    env_vars="$env_vars,animations=keep"
  fi
  cmd+=(--environment-variables "$env_vars")
fi
cmd+=(--timeout "$timeout")
if [ "$probe" -eq 11 ] || [ "$probe" -eq 12 ]; then
  # Test Lab records the screen by default; the recorder is a virtual display that SurfaceFlinger
  # composes with the GPU, which would move the rails probe 11 reads and add load to what probe 12
  # times.
  cmd+=(--no-record-video)
fi
cmd+=(
  --directories-to-pull /sdcard/Download
  --results-dir "$results_dir"
)

# Quote only what the shell would change, so the printed line reads cleanly and pastes as is.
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
