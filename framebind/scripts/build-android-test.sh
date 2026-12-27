#!/usr/bin/env bash
# Tests build-android.sh's argument and manifest handling without Gradle, Cargo or a device. The
# script is copied into a temporary tree laid out as the repository is (scripts/, android/), so its
# lock folder and its default app are the tree's own. android/gradlew and cargo are stubs that
# log their arguments and folder: a case that must stop before them checks the logs are empty.
# Usage: scripts/build-android-test.sh (exits non-zero when a case fails)
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/build-android-test.XXXXXX")"
# The folder as the script's `cd ... && pwd` prints it (TMPDIR may end in a slash).
work="$(cd "$work" && pwd)"
trap 'rm -rf "$work"' EXIT

fb="$work/framebind"
mkdir -p "$fb/scripts" "$fb/android" "$work/bin"
cp "$here/build-android.sh" "$fb/scripts/build-android.sh"
# The plugin's source, where the script reads NDK_VERSION for the NDK whose llvm-readelf it runs.
plugin_java="android/build-logic/src/main/java/dev/framebind/gradle/FramebindAppPlugin.java"
mkdir -p "$fb/$(dirname "$plugin_java")"
cp "$here/../$plugin_java" "$fb/$plugin_java"
ndk_version="$(sed -n 's/^ *public static final String NDK_VERSION = "\([0-9.]*\)";$/\1/p' "$fb/$plugin_java")"
lock="$fb/android/build-logic/.gradle/app-build.lock"

# The stubs, written from quoted here-documents: their variables expand when a stub runs, not
# here. GRADLE_EXIT sets the stub Gradle's exit status; ZIPALIGN_EXIT and ZIPALIGN_OUT the stub
# zipalign's status and output. The stub SDK is the one the script finds through ANDROID_HOME.
cat >"$fb/android/gradlew" <<'STUB'
#!/usr/bin/env bash
printf "%s\n" "$*" >>"$STUB_LOG/gradle"
printf "%s\n" "$@" >>"$STUB_LOG/gradle-args"
if [ -d "$LOCK_TO_SEE" ]; then echo locked >>"$STUB_LOG/gradle"; fi
exit "${GRADLE_EXIT:-0}"
STUB
cat >"$work/bin/cargo" <<'STUB'
#!/usr/bin/env bash
printf "%s | %s\n" "$PWD" "$*" >>"$STUB_LOG/cargo"
STUB
sdk="$work/sdk"
mkdir -p "$sdk/build-tools/36.0.0"
cat >"$sdk/build-tools/36.0.0/zipalign" <<'STUB'
#!/usr/bin/env bash
printf "%s\n" "$*" >>"$STUB_LOG/zipalign"
if [ -n "${ZIPALIGN_OUT:-}" ]; then printf "%s\n" "$ZIPALIGN_OUT"; fi
exit "${ZIPALIGN_EXIT:-0}"
STUB
# The stub adb answers `devices` with ADB_DEVICES and the processor type with ADB_ABI, for
# --abi device; any other call is logged as unexpected.
cat >"$work/bin/adb" <<'STUB'
#!/usr/bin/env bash
case "$*" in
  devices) printf "%s" "${ADB_DEVICES:-}" ;;
  "shell getprop ro.product.cpu.abi") printf "%s\r\n" "${ADB_ABI:-}" ;;
  *)
    printf "%s\n" "$*" >>"$STUB_LOG/adb-unexpected"
    exit 1
    ;;
esac
STUB
# The forge stubs: forge-pin.sh and forge-units.sh log their arguments (forge-pin.sh also whether
# Gradle had run) and exit with FORGE_PIN_EXIT and FORGE_UNITS_EXIT; the NDK's llvm-readelf logs
# its arguments, prints the file READELF_OUT and exits with READELF_EXIT. The pin starts at
# codegen=llvm, so the cases above the forge section build as they did before forge.
ndk_bin="$sdk/ndk/$ndk_version/toolchains/llvm/prebuilt/darwin-x86_64/bin"
mkdir -p "$fb/scripts/forge" "$ndk_bin"
write_pin() { printf 'plugin=backend/librustc_codegen_forge.dylib\ncodegen=%s\n' "$1" >"$fb/scripts/forge/pin.txt"; }
write_pin llvm
: >"$fb/scripts/forge-rustc.sh"
cat >"$fb/scripts/forge-pin.sh" <<'STUB'
#!/usr/bin/env bash
gradle_before=no
if [ -e "$STUB_LOG/gradle" ]; then gradle_before=yes; fi
printf "%s gradle-before=%s\n" "$*" "$gradle_before" >>"$STUB_LOG/forge-pin"
exit "${FORGE_PIN_EXIT:-0}"
STUB
cat >"$fb/scripts/forge-units.sh" <<'STUB'
#!/usr/bin/env bash
printf "%s\n" "$*" >>"$STUB_LOG/forge-units"
exit "${FORGE_UNITS_EXIT:-0}"
STUB
cat >"$ndk_bin/llvm-readelf" <<'STUB'
#!/usr/bin/env bash
printf "%s\n" "$*" >>"$STUB_LOG/readelf"
if [ -n "${READELF_OUT:-}" ]; then cat "$READELF_OUT"; fi
exit "${READELF_EXIT:-0}"
STUB
chmod +x "$fb/android/gradlew" "$work/bin/cargo" "$work/bin/adb" "$sdk/build-tools/36.0.0/zipalign" \
  "$fb/scripts/forge-pin.sh" "$fb/scripts/forge-units.sh" "$ndk_bin/llvm-readelf"
export STUB_LOG="$work/log" LOCK_TO_SEE="$lock" ANDROID_HOME="$sdk" FORGE_HOME="$work/forge-home"
mkdir -p "$STUB_LOG"

failures=0
fail() {
  echo "FAIL: $1" >&2
  failures=$((failures + 1))
}

# Writes an app: a Gradle root at $1/android with settings.gradle.kts, a Cargo workspace at $1,
# and the manifest $1/app/framebind-app.properties holding the lines $2.
write_app() {
  mkdir -p "$1/app" "$1/android"
  : >"$1/android/settings.gradle.kts"
  : >"$1/Cargo.toml"
  printf '%s\n' "$2" >"$1/app/framebind-app.properties"
}

APP_LINES=$'app.android.id = dev.framebind.example\napp.android.project = ../android\napp.rust.workspace = ..\napp.rust.crate = example-app-android'

# Runs the script from folder $1 with the remaining arguments; sets out, err and status.
run() {
  local folder="$1"
  shift
  rm -f "$STUB_LOG/gradle" "$STUB_LOG/gradle-args" "$STUB_LOG/cargo" "$STUB_LOG/zipalign" \
    "$STUB_LOG/forge-pin" "$STUB_LOG/forge-units" "$STUB_LOG/readelf"
  status=0
  (cd "$folder" && PATH="$work/bin:$PATH" bash "$fb/scripts/build-android.sh" "$@") \
    >"$work/out" 2>"$work/err" || status=$?
  out="$(command cat "$work/out")"
  err="$(command cat "$work/err")"
}

expect_status() {
  if [ "$status" != "$2" ]; then fail "$1: exit $status, expected $2 (stderr: $err)"; fi
}

expect_err() {
  if [[ "$err" != *"$2"* ]]; then fail "$1: stderr lacks '$2' (stderr: $err)"; fi
}

expect_no_build() {
  if [ -e "$STUB_LOG/gradle" ] || [ -e "$STUB_LOG/cargo" ]; then fail "$1: reached cargo or Gradle"; fi
}

log_of() { command cat "$STUB_LOG/$1" 2>/dev/null || true; }

# The stub Gradle builds nothing: a case that reaches the APK check gets its APK from here.
make_apk() {
  mkdir -p "$(dirname "$1")"
  : >"$1"
}

# --- Refusals: none reaches cargo or Gradle ---------------------------------------------------
write_app "$work/good" "$APP_LINES"

run "$work" --frobnicate
expect_status "unknown argument" 2
expect_err "unknown argument" "usage: "
expect_no_build "unknown argument"

run "$work" debug --app
expect_status "--app without a folder" 2
expect_err "--app without a folder" "usage: "
expect_no_build "--app without a folder"

run "$work" debug --abi mips --app good/app
expect_status "unknown --abi" 2
expect_no_build "unknown --abi"

mkdir -p "$work/empty"
run "$work" --app empty
expect_status "folder without a manifest" 2
expect_err "folder without a manifest" "error: empty has no framebind-app.properties"
expect_no_build "folder without a manifest"

write_app "$work/no-project" $'app.android.id = dev.framebind.example\napp.rust.workspace = ..'
run "$work" --app no-project/app
expect_status "manifest without app.android.project" 2
expect_err "manifest without app.android.project" "has no app.android.project"
expect_no_build "manifest without app.android.project"

write_app "$work/no-settings" "$APP_LINES"
rm "$work/no-settings/android/settings.gradle.kts"
run "$work" --app no-settings/app
expect_status "project without settings.gradle.kts" 2
expect_err "project without settings.gradle.kts" "/no-settings/app/../android has no settings.gradle.kts"
expect_no_build "project without settings.gradle.kts"

write_app "$work/no-workspace" "$APP_LINES"
rm "$work/no-workspace/Cargo.toml"
run "$work" --app no-workspace/app
expect_status "workspace without Cargo.toml" 2
expect_err "workspace without Cargo.toml" "has no Cargo.toml (app.rust.workspace in"
expect_no_build "workspace without Cargo.toml"

write_app "$work/bad-module" "$APP_LINES"$'\napp.android.module = app'
run "$work" --app bad-module/app
expect_status "module that is not a Gradle path" 2
expect_err "module that is not a Gradle path" "app.android.module is not a Gradle project path"
expect_no_build "module that is not a Gradle path"

unset ANDROID_HOME
run "$work" --app good/app
export ANDROID_HOME="$sdk"
expect_status "no Android SDK" 2
expect_err "no Android SDK" "error: no Android SDK: set sdk.dir in $work/good/android/local.properties or ANDROID_HOME"
expect_no_build "no Android SDK"

mkdir -p "$work/sdk-without-tools"
export ANDROID_HOME="$work/sdk-without-tools"
run "$work" --app good/app
export ANDROID_HOME="$sdk"
expect_status "no zipalign" 2
expect_err "no zipalign" "error: $work/sdk-without-tools/build-tools/36.0.0/zipalign not found"
expect_no_build "no zipalign"

mkdir -p "$lock"
run "$work" --app good/app
expect_status "lock held by another build" 1
expect_err "lock held by another build" "error: another build-android.sh is running (remove $lock if none is)"
expect_no_build "lock held by another build"
if [ ! -d "$lock" ]; then fail "lock held by another build: the other build's lock was removed"; fi
rmdir "$lock"

# --- Builds: cargo fetch in the workspace, then Gradle in the app's root ------------------------
mkdir -p "$work/elsewhere"
good_release="$work/good/android/app/build/outputs/apk/release/app-release.apk"
good_debug="$work/good/android/app/build/outputs/apk/debug/app-debug.apk"
make_apk "$good_release"
make_apk "$good_debug"
run "$work/elsewhere" release --app ../good/app --abi x86_64 --allow-screenshots
expect_status "release build" 0
if [ "$(log_of cargo)" != "$work/good | fetch --locked" ]; then
  fail "release build: cargo ran as '$(log_of cargo)'"
fi
expected_gradle="-p $work/good/android -Pframebind.allowScreenshots=true -Pframebind.abis=x86_64 assembleRelease"
if [ "$(log_of gradle)" != "$expected_gradle"$'\nlocked' ]; then
  fail "release build: Gradle ran as '$(log_of gradle)', not with the lock held as '$expected_gradle'"
fi
if [[ "$out" != *"APK: $work/good/android/app/build/outputs/apk/release/app-release.apk" ]]; then
  fail "release build: printed '$out'"
fi
if [ -e "$lock" ]; then fail "release build: the lock is left behind"; fi
if [ "$(log_of zipalign)" != "-c -P 16 -v 4 $good_release" ]; then
  fail "release build: zipalign ran as '$(log_of zipalign)'"
fi

# A library not on a 16 KB boundary: zipalign's BAD line and the error, no APK line.
export ZIPALIGN_EXIT=1
export ZIPALIGN_OUT=$'      4096 lib/arm64-v8a/libexample.so (BAD - 4096)\nVerification FAILED'
run "$work" debug --app good/app
unset ZIPALIGN_EXIT ZIPALIGN_OUT
expect_status "APK not aligned for 16 KB pages" 1
expect_err "APK not aligned for 16 KB pages" "lib/arm64-v8a/libexample.so (BAD - 4096)"
expect_err "APK not aligned for 16 KB pages" "error: $good_debug is not aligned for 16 KB pages"
if [[ "$out" == *"APK: "* ]]; then fail "APK not aligned for 16 KB pages: printed an APK"; fi
if [ -e "$lock" ]; then fail "APK not aligned for 16 KB pages: the lock is left behind"; fi

write_app "$work/no-apk" "$APP_LINES"
run "$work" --app no-apk/app
expect_status "Gradle made no APK" 1
expect_err "Gradle made no APK" "error: the build made no APK at $work/no-apk/android/app/build/outputs/apk/debug/app-debug.apk"
if [ -n "$(log_of zipalign)" ]; then fail "Gradle made no APK: zipalign ran"; fi

run "$work" debug --app good/app --abi all
expect_status "both processor types" 0
if [[ "$(log_of gradle)" != *"-Pframebind.abis=arm64-v8a,x86_64 assembleDebug"* ]]; then
  fail "both processor types: Gradle ran as '$(log_of gradle)'"
fi

# --abi device builds the processor type of the one ready device. A phone on wireless debugging
# found by mDNS has a space in its serial; `adb devices` puts a tab before the state, and a device
# that is not ready (unauthorized, offline) does not count.
export ADB_ABI=x86_64
export ADB_DEVICES=$'List of devices attached\nadb-R5 (2)._adb-tls-connect._tcp\tdevice\n\n'
run "$work" debug --app good/app --abi device
expect_status "wireless device" 0
if [[ "$(log_of gradle)" != *"-Pframebind.abis=x86_64 assembleDebug"* ]]; then
  fail "wireless device: Gradle ran as '$(log_of gradle)'"
fi
export ADB_DEVICES=$'List of devices attached\nadb-R5 (2)._adb-tls-connect._tcp\tdevice\nadb-Q7 (2)._adb-tls-connect._tcp\tunauthorized\n\n'
run "$work" debug --app good/app --abi device
expect_status "wireless device beside an unauthorized one" 0
export ADB_DEVICES=$'List of devices attached\nA1\tdevice\nadb-R5 (2)._adb-tls-connect._tcp\tdevice\n\n'
run "$work" debug --app good/app --abi device
expect_status "two ready devices" 1
expect_err "two ready devices" "error: --abi device needs exactly one attached device"
expect_no_build "two ready devices"
unset ADB_ABI ADB_DEVICES
if [ -n "$(log_of adb-unexpected)" ]; then fail "--abi device: unexpected adb calls: $(log_of adb-unexpected)"; fi

write_app "$work/nested" "$APP_LINES"$'\napp.android.module = :apps:shell'
make_apk "$work/nested/android/apps/shell/build/outputs/apk/debug/shell-debug.apk"
run "$work" --app nested/app
expect_status "nested module" 0
if [[ "$out" != *"APK: $work/nested/android/apps/shell/build/outputs/apk/debug/shell-debug.apk" ]]; then
  fail "nested module: printed '$out'"
fi

# The default app is the gallery: android/gallery, its root android/, its workspace the repository's root
# folder, as the gallery's own manifest names them.
mkdir -p "$fb/android/gallery"
: >"$fb/android/settings.gradle.kts"
: >"$fb/Cargo.toml"
# The gallery's own manifest, so this case reads what a real build reads.
cp "$here/../android/gallery/framebind-app.properties" "$fb/android/gallery/framebind-app.properties"
make_apk "$fb/android/gallery/build/outputs/apk/debug/gallery-debug.apk"
run "$work"
expect_status "default app" 0
if [[ "$out" != *"APK: $fb/android/gallery/build/outputs/apk/debug/gallery-debug.apk" ]]; then
  fail "default app: printed '$out'"
fi
if [ "$(log_of cargo)" != "$fb | fetch --locked" ]; then fail "default app: cargo ran as '$(log_of cargo)'"; fi
if [[ "$(log_of gradle)" != "-p $fb/android -Pframebind.abis=arm64-v8a assembleDebug"* ]]; then
  fail "default app: Gradle ran as '$(log_of gradle)'"
fi

# --- The measure build's certificate: --lab-https-ca -------------------------------------------
run "$work" release --app good/app --lab-https-ca missing.pem
expect_status "missing certificate" 2
expect_err "missing certificate" "error: missing.pem is not a file (--lab-https-ca)"
expect_no_build "missing certificate"

run "$work" release --app good/app --lab-https-ca
expect_status "--lab-https-ca without a file" 2
expect_err "--lab-https-ca without a file" "usage: "
expect_no_build "--lab-https-ca without a file"

# A path with a space reaches Gradle as one argument, made absolute against the caller's folder.
mkdir -p "$work/lab certs"
: >"$work/lab certs/ca.pem"
run "$work/elsewhere" release --app ../good/app --lab-https-ca "../lab certs/ca.pem"
expect_status "certificate path with a space" 0
if ! grep -qxF -- "-Pframebind.labHttpsCa=$work/lab certs/ca.pem" <<<"$(log_of gradle-args)"; then
  fail "certificate path with a space: Gradle's arguments were '$(log_of gradle-args)'"
fi

# A folder and a file whose names start with "-" are names, not options.
mkdir -p "$work/-lab"
: >"$work/-lab/-ca.pem"
run "$work" release --app good/app --lab-https-ca "-lab/-ca.pem"
expect_status "certificate named with a leading dash" 0
if ! grep -qxF -- "-Pframebind.labHttpsCa=$work/-lab/-ca.pem" <<<"$(log_of gradle-args)"; then
  fail "certificate named with a leading dash: Gradle's arguments were '$(log_of gradle-args)'"
fi

# A build without the flag gives Gradle no certificate, so it carries no anchor.
run "$work" release --app good/app
expect_status "build without the certificate" 0
if [[ "$(log_of gradle)" == *labHttpsCa* ]]; then
  fail "build without the certificate: Gradle ran as '$(log_of gradle)'"
fi

export GRADLE_EXIT=3
run "$work" --app good/app
unset GRADLE_EXIT
expect_status "failed Gradle build" 3
if [ -e "$lock" ]; then fail "failed Gradle build: the lock is left behind"; fi
if [[ "$out" == *"APK: "* ]]; then fail "failed Gradle build: printed an APK"; fi

# --- forge: the arm64 libraries of our two apps through the wrapper ----------------------------
fixtures="$here/fixtures/build-android"
gallery_apk="$fb/android/gallery/build/outputs/apk"
# An APK at $1 that holds the library $2 (the gallery's without one), which the binary checks
# take out of it.
make_forge_apk() {
  local staging
  staging="$(mktemp -d "$work/apk.XXXXXX")"
  mkdir -p "$staging/lib/arm64-v8a" "$(dirname "$1")"
  printf 'ELF' >"$staging/lib/arm64-v8a/${2:-libframebind_gallery_android.so}"
  rm -f "$1"
  (cd "$staging" && zip -q -r "$1" lib)
}
make_forge_apk "$gallery_apk/debug/gallery-debug.apk"
make_forge_apk "$gallery_apk/release/gallery-release.apk"

# Both properties reach Gradle, forge-pin.sh check ran before it, forge-units.sh checked the
# profile $2's units after it, and readelf read the library taken out of the APK. $3 is the app's
# Cargo workspace and $4 its library's crate, the gallery's without them.
expect_forge() {
  local args workspace="${3:-$fb}" crate="${4:-framebind-gallery-android}" units
  args="$(log_of gradle-args)"
  if ! grep -qxF -- "-Pframebind.forgeWrapper=$fb/scripts/forge-rustc.sh" <<<"$args"; then
    fail "$1: Gradle got no framebind.forgeWrapper ($args)"
  fi
  if ! grep -qxF -- "-Pframebind.forgePlugin=$FORGE_HOME/backend/librustc_codegen_forge.dylib" <<<"$args"; then
    fail "$1: Gradle got no framebind.forgePlugin ($args)"
  fi
  if [ "$(log_of forge-pin)" != "check gradle-before=no" ]; then
    fail "$1: forge-pin.sh ran as '$(log_of forge-pin)', not check before Gradle"
  fi
  units="check $workspace/target/forge/framebind-forge-units.log aarch64-linux-android $crate $2 $workspace"
  if [ "$(log_of forge-units)" != "$units" ]; then
    fail "$1: forge-units.sh ran as '$(log_of forge-units)'"
  fi
  if [[ "$(log_of readelf)" != "-l -S -r "*"/lib${crate//-/_}.so" ]]; then
    fail "$1: llvm-readelf ran as '$(log_of readelf)'"
  fi
}

expect_no_forge() {
  if [[ "$(log_of gradle)" == *forge* ]]; then fail "$1: Gradle ran as '$(log_of gradle)'"; fi
  if [ -n "$(log_of forge-pin)$(log_of forge-units)$(log_of readelf)" ]; then
    fail "$1: a forge step ran ($(log_of forge-pin) $(log_of forge-units) $(log_of readelf))"
  fi
}

write_pin forge
export READELF_OUT="$fixtures/readelf-forge.txt"
run "$work"
expect_status "forge debug" 0
expect_forge "forge debug" android-dev
if [[ "$out" != *"APK: $gallery_apk/debug/gallery-debug.apk" ]]; then fail "forge debug: printed '$out'"; fi

run "$work" release
expect_status "forge release" 0
expect_forge "forge release" release

run "$work" debug --abi all
expect_status "forge, both processor types" 0
expect_forge "forge, both processor types" android-dev

export ADB_ABI=arm64-v8a ADB_DEVICES=$'List of devices attached\nR5\tdevice\n'
run "$work" debug --abi device
unset ADB_ABI ADB_DEVICES
expect_status "forge, an arm64 device" 0
expect_forge "forge, an arm64 device" android-dev

# The gallery named by its folder is the gallery.
run "$fb" debug --app android/gallery
expect_status "forge, the gallery by --app" 0
expect_forge "forge, the gallery by --app" android-dev

run "$work" debug --abi x86_64
expect_status "forge pin, x86_64 only" 0
expect_no_forge "forge pin, x86_64 only"

run "$work" debug --codegen llvm
expect_status "--codegen llvm" 0
expect_no_forge "--codegen llvm"

run "$work" debug --app good/app
expect_status "forge pin, another app" 0
expect_no_forge "forge pin, another app"

write_app "$work/mobile" "$APP_LINES"
make_forge_apk "$work/mobile/android/app/build/outputs/apk/debug/app-debug.apk" libexample_app_android.so
run "$fb" debug --app ../mobile/app
expect_status "forge, the first-party app" 0
expect_forge "forge, the first-party app" android-dev "$work/mobile" example-app-android

run "$fb" debug --app ../mobile/app --codegen llvm
expect_status "--codegen llvm, the first-party app" 0
expect_no_forge "--codegen llvm, the first-party app"

write_pin llvm
run "$work" debug --codegen forge
expect_status "--codegen forge over an llvm pin" 0
expect_forge "--codegen forge over an llvm pin" android-dev
run "$work" debug
expect_status "llvm pin" 0
expect_no_forge "llvm pin"
write_pin forge

run "$work" debug --codegen
expect_status "--codegen without a value" 2
expect_err "--codegen without a value" "usage: "
expect_no_build "--codegen without a value"

run "$work" debug --codegen gcc
expect_status "unknown --codegen" 2
expect_no_build "unknown --codegen"

write_pin cranelift
run "$work" debug
expect_status "pin with an unknown codegen" 2
expect_err "pin with an unknown codegen" "error: $fb/scripts/forge/pin.txt: codegen is neither forge nor llvm"
expect_no_build "pin with an unknown codegen"
write_pin forge

export FORGE_PIN_EXIT=2
run "$work" debug
unset FORGE_PIN_EXIT
expect_status "a failing pin check" 2
expect_no_build "a failing pin check"
if [ -e "$lock" ]; then fail "a failing pin check: the lock is left behind"; fi

export GRADLE_EXIT=3
run "$work" debug
unset GRADLE_EXIT
expect_status "forge, failed Gradle build" 3
if [ -n "$(log_of forge-units)" ]; then fail "forge, failed Gradle build: forge-units.sh ran"; fi

export FORGE_UNITS_EXIT=1
run "$work" release
unset FORGE_UNITS_EXIT
expect_status "a crate not on forge" 1
expect_err "a crate not on forge" "error: a crate of the library was not compiled by forge (scripts/forge-units.sh)"
if [[ "$out" == *"APK: "* ]]; then fail "a crate not on forge: printed an APK"; fi
if [ -n "$(log_of readelf)" ]; then fail "a crate not on forge: the binary checks ran"; fi

# The packaged library's binary checks; each fixture differs from the recorded one in one line.
expect_binary_failure() {
  export READELF_OUT="$fixtures/$2"
  run "$work" release
  export READELF_OUT="$fixtures/readelf-forge.txt"
  expect_status "$1" 1
  expect_err "$1" "$3"
  if [[ "$out" == *"APK: "* ]]; then fail "$1: printed an APK"; fi
}
expect_binary_failure "a PT_TLS segment" readelf-tls-segment.txt "has a PT_TLS segment"
expect_binary_failure "a TLS relocation" readelf-tls-relocation.txt "has a TLS relocation"
expect_binary_failure "no .eh_frame" readelf-no-eh-frame.txt "has no .eh_frame section"
expect_binary_failure "no .eh_frame_hdr" readelf-no-eh-frame-hdr.txt "has no .eh_frame_hdr section"
# readelf that fails or prints nothing proves nothing about TLS.
export READELF_EXIT=1
run "$work" release
unset READELF_EXIT
expect_status "readelf fails" 1
expect_err "readelf fails" "llvm-readelf could not read"
export READELF_OUT=/dev/null
run "$work" release
export READELF_OUT="$fixtures/readelf-forge.txt"
expect_status "readelf prints nothing" 1
expect_err "readelf prints nothing" "llvm-readelf could not read"

# An APK without the library.
make_apk "$gallery_apk/release/gallery-release.apk"
run "$work" release
expect_status "an APK without the gallery's library" 1
expect_err "an APK without the gallery's library" "holds no lib/arm64-v8a/libframebind_gallery_android.so"
make_forge_apk "$gallery_apk/release/gallery-release.apk"

mv "$ndk_bin/llvm-readelf" "$work/llvm-readelf.aside"
run "$work" debug
mv "$work/llvm-readelf.aside" "$ndk_bin/llvm-readelf"
expect_status "no NDK readelf" 2
expect_err "no NDK readelf" "llvm-readelf not found under $sdk/ndk/$ndk_version"
expect_no_build "no NDK readelf"

# The NDK is the one the plugin's NDK_VERSION names: another version there is another folder.
cp "$fb/$plugin_java" "$work/plugin.java.aside"
sed 's/NDK_VERSION = "[0-9.]*";/NDK_VERSION = "31.0.1";/' "$work/plugin.java.aside" >"$fb/$plugin_java"
run "$work" debug
expect_status "another NDK_VERSION" 2
expect_err "another NDK_VERSION" "llvm-readelf not found under $sdk/ndk/31.0.1: install NDK 31.0.1"
expect_no_build "another NDK_VERSION"
grep -v 'NDK_VERSION = ' "$work/plugin.java.aside" >"$fb/$plugin_java"
run "$work" debug
expect_status "no NDK_VERSION" 2
expect_err "no NDK_VERSION" "$fb/$plugin_java: no single NDK_VERSION line"
expect_no_build "no NDK_VERSION"
cp "$work/plugin.java.aside" "$fb/$plugin_java"

if [ "$failures" -gt 0 ]; then
  echo "build-android-test: $failures failed" >&2
  exit 1
fi
echo "build-android-test: all cases passed"
