#!/usr/bin/env bash
# Build a Framebind app's APK. The app's Gradle root does the work: the plugin dev.framebind.app
# (android/build-logic) checks the app's manifest, builds the app's Rust library with cargo ndk,
# checks its JNI entry point and packages it. The script then checks the APK with the SDK's
# zipalign (build-tools 36.0.0): every uncompressed library starts on a 16 KB boundary.
# Usage: build-android.sh [debug|release] [--app <folder>] [--abi arm64-v8a|x86_64|all|device] [--allow-screenshots]
#                        [--lab-https-ca <pem>] [--codegen forge|llvm]
#   --app                The folder that holds the app's framebind-app.properties, relative to the
#                        current folder. Default: the gallery (android/gallery). The manifest's
#                        app.android.project names the Gradle root that builds the app,
#                        app.android.module its app module (default :app), and app.rust.workspace
#                        its Cargo workspace.
#   --abi                The processor type(s) the APK carries. Default: arm64-v8a (phones), so
#                        an APK holds no library its phone cannot run. `x86_64` is for the
#                        emulator, `all` packages both, and `device` asks the one attached
#                        device for its type (`adb shell getprop ro.product.cpu.abi`).
#   --allow-screenshots  local test builds only: skips FLAG_SECURE and adds a
#                        "-screenshots" version suffix. Never use for a store build.
#   --lab-https-ca       Measure builds only: the throwaway certificate (PEM) of the HTTPS plugin's
#                        measure server, relative to the current folder. Passed to Gradle as
#                        -Pframebind.labHttpsCa=<absolute path>; the gallery then trusts it for
#                        localhost alone and allows the plugin that host. A build without it
#                        carries no such anchor. Never use for a store build.
#   --codegen            The codegen of the arm64 library for this build. Default: codegen= in
#                        scripts/forge/pin.txt. With forge, and only when the app is the gallery or
#                        ../mobile/app and arm64-v8a is among the processor types, the script runs
#                        scripts/forge-pin.sh check, passes Gradle -Pframebind.forgeWrapper and
#                        -Pframebind.forgePlugin (the plugin then builds through scripts/forge-rustc.sh
#                        into <workspace>/target/forge, LTO off), and after the build runs
#                        scripts/forge-units.sh check and reads the APK's arm64 library with the NDK's
#                        llvm-readelf: no PT_TLS segment, no TLS relocation, .eh_frame and
#                        .eh_frame_hdr present. Any other app and an x86_64-only build stay on LLVM.
# One build at a time: two builds that compile a changed build-logic at once can fail, so a
# second invocation exits while the lock folder android/build-logic/.gradle/app-build.lock exists.
set -euo pipefail

usage() {
  echo "usage: $0 [debug|release] [--app <folder>] [--abi arm64-v8a|x86_64|all|device] [--allow-screenshots] [--lab-https-ca <pem>] [--codegen forge|llvm]" >&2
  exit 2
}

# The value of key $1 in the manifest $2 (`key = value`, the last one wins), or nothing. The
# plugin reads and checks the whole manifest; the script needs these values before Gradle runs.
manifest_value() {
  awk -v key="$1" '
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
  ' "$2"
}

fail_setup() {
  echo "error: $1" >&2
  exit 2
}

fail_check() {
  echo "error: $1" >&2
  exit 1
}

# After a forge build: every crate of the library has a forge line of this build's profile in
# the units log (scripts/forge-units.sh, run only once Gradle has passed), then the arm64 library
# as the APK packages it, stripped: readelf must read it (a LOAD segment and the section table),
# and it holds no TLS segment and no TLS relocation, as the LLVM build holds none, and keeps the
# unwind tables, which panics need to unwind (spec section 9.2).
check_forge_build() {
  local cargo_profile library scratch copy elf
  cargo_profile=release
  if [ "$profile" = debug ]; then cargo_profile=android-dev; fi
  if ! "$framebind_dir/scripts/forge-units.sh" check "$workspace_dir/target/forge/framebind-forge-units.log" \
    aarch64-linux-android "$(manifest_value app.rust.crate "$manifest")" "$cargo_profile" "$workspace_dir"; then
    fail_check "a crate of the library was not compiled by forge (scripts/forge-units.sh)"
  fi
  library="lib/arm64-v8a/lib$(manifest_value app.rust.crate "$manifest" | tr - _).so"
  scratch="$(mktemp -d "${TMPDIR:-/tmp}/build-android-forge.XXXXXX")"
  # This trap takes over the lock's trap (set after the lock folder was made), so it removes the
  # lock too: drop neither command.
  # shellcheck disable=SC2064 # the folders are fixed now, so the trap names them now
  trap "rm -rf '$scratch'; rmdir '$lock'" EXIT
  copy="$scratch/${library##*/}"
  if ! unzip -p "$apk" "$library" >"$copy" 2>/dev/null || [ ! -s "$copy" ]; then
    fail_check "$apk holds no $library"
  fi
  if ! elf="$("$readelf" -l -S -r "$copy" 2>/dev/null)" ||
    ! grep -q '^Section Headers:' <<<"$elf" || ! grep -qE '^ +LOAD ' <<<"$elf"; then
    fail_check "llvm-readelf could not read $library in $apk"
  fi
  if grep -qE '^ +TLS ' <<<"$elf"; then fail_check "$library has a PT_TLS segment"; fi
  if grep -q 'R_AARCH64_TLS' <<<"$elf"; then fail_check "$library has a TLS relocation"; fi
  if ! grep -qE '^ +\[ *[0-9]+\] \.eh_frame ' <<<"$elf"; then fail_check "$library has no .eh_frame section"; fi
  if ! grep -qE '^ +\[ *[0-9]+\] \.eh_frame_hdr ' <<<"$elf"; then
    fail_check "$library has no .eh_frame_hdr section"
  fi
  echo "forge: $library has no TLS and keeps .eh_frame and .eh_frame_hdr"
}

profile="debug"
if [ $# -gt 0 ] && [ "${1#--}" = "$1" ]; then
  profile="$1"
  shift
fi
abi_choice="arm64-v8a"
app_dir=""
lab_ca=""
codegen=""
gradle_props=()
while [ $# -gt 0 ]; do
  case "$1" in
    --allow-screenshots) gradle_props+=(-Pframebind.allowScreenshots=true) ;;
    --abi | --app | --lab-https-ca | --codegen)
      if [ $# -lt 2 ]; then usage; fi
      case "$1" in
        --abi) abi_choice="$2" ;;
        --app) app_dir="$2" ;;
        --codegen) codegen="$2" ;;
        *) lab_ca="$2" ;;
      esac
      shift
      ;;
    *) usage ;;
  esac
  shift
done
case "$profile" in
  debug) gradle_task="assembleDebug" ;;
  release) gradle_task="assembleRelease" ;;
  *) usage ;;
esac
case "$abi_choice" in
  arm64-v8a | x86_64 | all | device) ;;
  *) usage ;;
esac
case "$codegen" in
  "" | forge | llvm) ;;
  *) usage ;;
esac

framebind_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# Resolved against the caller's folder, before anything changes folder. Gradle gets the absolute
# path, as one argument, so a path with a space stays whole.
if [ -n "$lab_ca" ]; then
  if [ ! -f "$lab_ca" ]; then fail_setup "$lab_ca is not a file (--lab-https-ca)"; fi
  # `--` and an empty CDPATH: a name that starts with "-" is a name, and cd prints nothing.
  lab_ca="$(CDPATH='' cd -- "$(dirname -- "$lab_ca")" && pwd)/$(basename -- "$lab_ca")"
  gradle_props+=("-Pframebind.labHttpsCa=$lab_ca")
fi
if [ -z "$app_dir" ]; then
  app_dir="$framebind_dir/android/gallery"
fi
if [ ! -f "$app_dir/framebind-app.properties" ]; then
  fail_setup "$app_dir has no framebind-app.properties"
fi
app_dir="$(cd "$app_dir" && pwd)"
manifest="$app_dir/framebind-app.properties"

project="$(manifest_value app.android.project "$manifest")"
module="$(manifest_value app.android.module "$manifest")"
workspace="$(manifest_value app.rust.workspace "$manifest")"
if [ -z "$project" ]; then fail_setup "$manifest has no app.android.project"; fi
if [ -z "$workspace" ]; then fail_setup "$manifest has no app.rust.workspace"; fi
module="${module:-:app}"
if [[ ! "$module" =~ ^(:[A-Za-z0-9_][A-Za-z0-9_.-]*)+$ ]]; then
  fail_setup "$manifest: app.android.module is not a Gradle project path such as :app"
fi
if [ ! -f "$app_dir/$project/settings.gradle.kts" ]; then
  fail_setup "$app_dir/$project has no settings.gradle.kts (app.android.project in $manifest)"
fi
root="$(cd "$app_dir/$project" && pwd)"
if [ ! -f "$app_dir/$workspace/Cargo.toml" ]; then
  fail_setup "$app_dir/$workspace has no Cargo.toml (app.rust.workspace in $manifest)"
fi
workspace_dir="$(cd "$app_dir/$workspace" && pwd)"
module_folder="${module#:}"
module_folder="${module_folder//://}"
module_name="${module##*:}"

# The SDK as Gradle finds it: sdk.dir in the root's local.properties, else ANDROID_HOME.
sdk_dir=""
if [ -f "$root/local.properties" ]; then
  sdk_dir="$(manifest_value sdk.dir "$root/local.properties")"
fi
sdk_dir="${sdk_dir:-${ANDROID_HOME:-}}"
if [ -z "$sdk_dir" ]; then
  fail_setup "no Android SDK: set sdk.dir in $root/local.properties or ANDROID_HOME"
fi
# The build-tools AGP 9.5.1 uses when a module sets no buildToolsVersion
# (ToolsRevisionUtils.DEFAULT_BUILD_TOOLS_REVISION).
zipalign="$sdk_dir/build-tools/36.0.0/zipalign"
if [ ! -x "$zipalign" ]; then
  fail_setup "$zipalign not found: install the Android SDK build-tools 36.0.0"
fi

case "$abi_choice" in
  arm64-v8a | x86_64) abis=("$abi_choice") ;;
  all) abis=(arm64-v8a x86_64) ;;
  device)
    # Split at the tab before the state: a phone on wireless debugging found by mDNS has a space
    # in its serial.
    devices="$(adb devices | awk -F '\t' 'NR > 1 && $2 == "device" { print $1 }')"
    if [ "$(printf '%s\n' "$devices" | awk 'NF' | wc -l | tr -d ' ')" != 1 ]; then
      echo "error: --abi device needs exactly one attached device" >&2
      exit 1
    fi
    device_abi="$(adb shell getprop ro.product.cpu.abi | tr -d '\r')"
    case "$device_abi" in
      arm64-v8a | x86_64) abis=("$device_abi") ;;
      *)
        echo "error: the device's processor type '$device_abi' is not built (arm64-v8a or x86_64)" >&2
        exit 1
        ;;
    esac
    ;;
esac
# The plugin builds and packages exactly these (`abiFilters`, `cargo ndk -t`).
gradle_props+=("-Pframebind.abis=$(IFS=,; echo "${abis[*]}")")

# forge compiles the arm64 library of our own two apps, the gallery and the first-party app,
# whose known-answer, tamper, wrong-key and wipe tests pass on forge-built code (D-PROC-18).
# The pin's switch, else this build's --codegen.
first_party_app="$(cd "$framebind_dir/../mobile/app" 2>/dev/null && pwd)" || first_party_app=""
pin="$framebind_dir/scripts/forge/pin.txt"
if [ -z "$codegen" ]; then
  if [ ! -f "$pin" ]; then fail_setup "$pin not found"; fi
  codegen="$(manifest_value codegen "$pin")"
  case "$codegen" in
    forge | llvm) ;;
    *) fail_setup "$pin: codegen is neither forge nor llvm" ;;
  esac
fi
forge=0
if [ "$codegen" = forge ] &&
  { [ "$app_dir" = "$framebind_dir/android/gallery" ] || [ "$app_dir" = "$first_party_app" ]; } &&
  [[ " ${abis[*]} " == *" arm64-v8a "* ]]; then
  forge=1
fi
if [ "$forge" = 1 ]; then
  # The NDK of the plugin's NDK_VERSION, read from its one source, whose llvm-readelf reads the
  # library.
  plugin_java="$framebind_dir/android/build-logic/src/main/java/dev/framebind/gradle/FramebindAppPlugin.java"
  ndk_version=""
  if [ -f "$plugin_java" ]; then
    ndk_version="$(sed -n 's/^ *public static final String NDK_VERSION = "\([0-9][0-9.]*\)";$/\1/p' "$plugin_java")"
  fi
  case "$ndk_version" in
    "" | *$'\n'*) fail_setup "$plugin_java: no single NDK_VERSION line" ;;
  esac
  ndk_dir="$sdk_dir/ndk/$ndk_version"
  readelf=""
  for candidate in "$ndk_dir"/toolchains/llvm/prebuilt/*/bin/llvm-readelf; do
    if [ -x "$candidate" ]; then
      readelf="$candidate"
      break
    fi
  done
  if [ -z "$readelf" ]; then fail_setup "llvm-readelf not found under $ndk_dir: install NDK $ndk_version"; fi
  plugin_path="$(manifest_value plugin "$pin")"
  if [ -z "$plugin_path" ]; then fail_setup "$pin has no plugin line"; fi
  # forge-pin.sh check reads the same forge home and exits 2 with one line when the plugin is not
  # the pinned one.
  "$framebind_dir/scripts/forge-pin.sh" check || exit 2
  gradle_props+=("-Pframebind.forgeWrapper=$framebind_dir/scripts/forge-rustc.sh"
    "-Pframebind.forgePlugin=${FORGE_HOME:-$HOME/.forge}/$plugin_path")
  echo "codegen: forge (aarch64-linux-android)"
else
  echo "codegen: llvm"
fi

# mkdir is atomic: of two invocations, one makes the folder and the other finds it. The trap is
# set only after this invocation made it, so a lock another invocation holds is never removed.
lock_parent="$framebind_dir/android/build-logic/.gradle"
lock="$lock_parent/app-build.lock"
mkdir -p "$lock_parent"
if ! mkdir "$lock" 2>/dev/null; then
  echo "error: another build-android.sh is running (remove $lock if none is)" >&2
  exit 1
fi
trap 'rmdir "$lock"' EXIT

# Gradle's Cargo runs are --locked --offline: they never rewrite Cargo.lock and never download.
# The crates the lock names are fetched here, so a fresh checkout's first build has them.
(cd "$workspace_dir" && cargo fetch --locked)

"$framebind_dir/android/gradlew" -p "$root" "${gradle_props[@]}" "$gradle_task"

apk="$root/$module_folder/build/outputs/apk/$profile/$module_name-$profile.apk"
if [ ! -f "$apk" ]; then
  echo "error: the build made no APK at $apk" >&2
  exit 1
fi
# Phones with 16 KB memory pages map each uncompressed library straight from the APK, so each
# must start on a 16 KB boundary (Google Play requires 16 KB support for app updates from
# 2027-02-01). The plugin's checkNativeLibrary<Variant> checks each library's own LOAD segments.
if ! zipalign_out="$("$zipalign" -c -P 16 -v 4 "$apk" 2>&1)"; then
  printf '%s\n' "$zipalign_out" | grep 'BAD' >&2 || true
  echo "error: $apk is not aligned for 16 KB pages (zipalign -c -P 16 -v 4)" >&2
  exit 1
fi
if [ "$forge" = 1 ]; then
  check_forge_build
fi

echo "APK: $apk"
