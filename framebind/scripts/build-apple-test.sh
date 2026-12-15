#!/usr/bin/env bash
# Tests build-apple.sh's argument handling and its decisions on stub tools and recorded output,
# with no Xcode, Cargo or window. The script and the header it reads are copied into a temporary
# tree laid out as framebind/ is. One stub, linked under the names cargo, xcrun, nm, otool,
# codesign, plutil, zip and ditto, logs each call (tool, DEVELOPER_DIR, CARGO_INCREMENTAL,
# IPHONEOS_DEPLOYMENT_TARGET, arguments) in order. The stub xcrun answers `--sdk`, plays actool
# (it writes Assets.car and a partial plist) and lipo, and otherwise plays swiftc: it writes the
# executable, which is the same stub and plays the app. plutil, zip and ditto run the real tools
# after the log unless a case makes them fail, so the .ipa, the zip and the plists are read for
# real. The stubs read their answers from the variables set in reset_stubs. nm-pass.txt lists the
# names of the real header: a function added to the header fails the passing cases until the
# fixture is recorded again. To record it: build the macabi archive, run `nm -gU` on it, and copy
# the `T _framebind_host_*` lines of the framebind_apple object, with its header line. The
# failing copy nm-missing-resize.txt also holds a mangled `T` line and a `U` line that contain
# the missing name, as the real table does.
# Usage: scripts/build-apple-test.sh (exits non-zero when a case fails)
set -euo pipefail

# The cases set CARGO_TARGET_DIR themselves; one the caller exported must not reach the others.
unset CARGO_TARGET_DIR

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fixtures="$here/fixtures/build-apple"
work="$(mktemp -d "${TMPDIR:-/tmp}/build-apple-test.XXXXXX")"
# The folder as the script's `cd ... && pwd` prints it (TMPDIR may end in a slash).
work="$(cd "$work" && pwd)"
trap 'rm -rf "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

fb="$work/framebind"
shell="$fb/apple/FramebindHost/Sources/FramebindHost"
ffi="$fb/apple/FramebindHost/Sources/FramebindHostFFI/include"
mkdir -p "$fb/scripts" "$ffi" "$shell/Common" "$shell/iOS" "$shell/macOS" \
  "$fb/apple/Gallery/Gallery" "$fb/benchmarks/apple-swiftui/Sources" "$work/bin" "$work/sdk" \
  "$work/iphone-sdk" "$work/sim-sdk"
cp "$here/build-apple.sh" "$fb/scripts/build-apple.sh"
cp "$here/../apple/FramebindHost/Sources/FramebindHostFFI/include/framebind_host.h" "$ffi/"
for file in "$shell/Common/HostLog.swift" "$shell/Common/HostSession.swift" \
  "$shell/iOS/HostView.swift" "$shell/iOS/HostSceneDelegate.swift" \
  "$shell/macOS/HostWindow.swift" "$fb/apple/Gallery/Gallery/AppDelegate.swift" \
  "$fb/apple/Gallery/Gallery/SceneDelegate.swift"; do
  : >"$file"
done
# The shared plist as Catalyst has it: device family [2, 6]. The ipa route starts from it.
mkdir -p "$fb/apple/Gallery/Assets.xcassets"
printf '%s\n' '<?xml version="1.0" encoding="UTF-8"?>' \
  '<plist version="1.0"><dict><key>CFBundleName</key><string>Gallery</string><key>UIDeviceFamily</key><array><integer>2</integer><integer>6</integer></array></dict></plist>' \
  >"$fb/apple/Gallery/Info.plist"
twin="$fb/benchmarks/apple-swiftui"
for file in "$twin/Sources/TwinApp.swift" "$twin/Sources/HomePage.swift" \
  "$twin/Sources/ListPage.swift"; do
  : >"$file"
done
printf '%s\n' '<plist version="1.0"><dict><key>twin</key><true/></dict></plist>' >"$twin/Info.plist"
printf '%s\n' '<plist version="1.0"><dict><key>twinmac</key><true/></dict></plist>' >"$twin/Info-mac.plist"

# One stub for every tool. The executable the stub swiftc writes is a copy of it, named
# FramebindGallery, and reaches the last case.
stub="$work/bin/stub"
command cat >"$stub" <<'STUB'
#!/usr/bin/env bash
name="$(basename "$0")"
printf '%s|%s\n' "$name" "${SDKROOT-unset}" >>"$STUB_LOG/sdkroots"
printf '%s|%s|%s|%s|%s\n' "$name" "${DEVELOPER_DIR-unset}" "${CARGO_INCREMENTAL-unset}" \
  "${IPHONEOS_DEPLOYMENT_TARGET-unset}" "$*" >>"$STUB_LOG/calls"
case "$name" in
  cargo)
    cargo_exit="$CARGO_EXIT"
    if [[ "$*" == *"--target x86_64-apple-ios"* ]]; then cargo_exit="${CARGO_EXIT_X86_64:-$CARGO_EXIT}"; fi
    if [ "$cargo_exit" != 0 ]; then
      echo "TOOL-OUTPUT-MARKER" >&2
      exit "$cargo_exit"
    fi
    target="" profile="debug"
    while [ $# -gt 0 ]; do
      case "$1" in
        --target) target="$2"; shift ;;
        --release) profile="release" ;;
      esac
      shift
    done
    # Cargo's target folder: CARGO_TARGET_DIR, a relative one against the folder cargo runs in.
    folder="${CARGO_TARGET_DIR:-target}"
    case "$folder" in /*) ;; *) folder="$PWD/$folder" ;; esac
    mkdir -p "$folder/$target/$profile"
    : >"$folder/$target/$profile/libframebind_gallery_apple.a"
    ;;
  xcrun)
    if [ "$1" = "--sdk" ]; then
      case "$2" in
        iphoneos) printf '%s\n' "$FAKE_IPHONE_SDK" ;;
        iphonesimulator) printf '%s\n' "$FAKE_SIM_SDK" ;;
        *) printf '%s\n' "$FAKE_SDK" ;;
      esac
      exit 0
    fi
    if [ "$1" = actool ]; then
      printf '%s\n' "$@" >"$STUB_LOG/actool-args"
      if [ "$ACTOOL_EXIT" != 0 ]; then
        echo "TOOL-OUTPUT-MARKER" >&2
        exit "$ACTOOL_EXIT"
      fi
      partial="" compile=""
      while [ $# -gt 0 ]; do
        case "$1" in
          --output-partial-info-plist) partial="$2" ;;
          --compile) compile="$2" ;;
        esac
        shift
      done
      # Like the real actool, it does not make the folder it compiles into.
      if [ ! -d "$compile" ]; then
        echo "TOOL-OUTPUT-MARKER" >&2
        exit 1
      fi
      : >"$compile/Assets.car"
      if [ "$ACTOOL_PARTIAL" = bad ]; then
        echo "not a plist" >"$partial"
      else
        printf '%s\n' '<?xml version="1.0" encoding="UTF-8"?>' \
          '<plist version="1.0"><dict><key>CFBundleIconName</key><string>AppIcon</string></dict></plist>' >"$partial"
      fi
      exit 0
    fi
    if [ "$1" = lipo ]; then
      printf '%s\n' "$@" >>"$STUB_LOG/lipo-args"
      if [ "$LIPO_EXIT" != 0 ]; then
        echo "TOOL-OUTPUT-MARKER" >&2
        exit "$LIPO_EXIT"
      fi
      if [ "$2" = -archs ]; then
        printf '%s\n' "$LIPO_ARCHS"
        exit 0
      fi
      out=""
      while [ $# -gt 0 ]; do
        if [ "$1" = -output ]; then out="$2"; fi
        shift
      done
      cp "$STUB_APP" "$out"
      chmod +x "$out"
      exit 0
    fi
    n=0
    while [ -e "$STUB_LOG/swiftc-args.$n" ]; do n=$((n + 1)); done
    printf '%s\n' "$@" >"$STUB_LOG/swiftc-args.$n"
    printf '%s\n' "${SDKROOT-unset}" >"$STUB_LOG/swiftc-sdkroot.$n"
    cp "$STUB_LOG/swiftc-args.$n" "$STUB_LOG/swiftc-args"
    cp "$STUB_LOG/swiftc-sdkroot.$n" "$STUB_LOG/swiftc-sdkroot"
    if [ "$SWIFTC_EXIT" != 0 ]; then
      echo "TOOL-OUTPUT-MARKER" >&2
      exit "$SWIFTC_EXIT"
    fi
    out=""
    while [ $# -gt 0 ]; do
      if [ "$1" = "-o" ]; then out="$2"; fi
      shift
    done
    cp "$STUB_APP" "$out"
    chmod +x "$out"
    ;;
  nm)
    # The x86_64 simulator archive can get a table of its own.
    fixture="$NM_FIXTURE"
    if [[ "$*" == *x86_64-apple-ios* ]]; then fixture="${NM_FIXTURE_X86_64:-$NM_FIXTURE}"; fi
    command cat "$fixture"
    if [ -n "$NM_STDERR" ]; then echo "$NM_STDERR" >&2; fi
    exit "$NM_EXIT"
    ;;
  otool)
    # `otool -arch <slice> -l` reads OTOOL_FIXTURE_<slice> when set.
    fixture="$OTOOL_FIXTURE"
    if [ "$1" = -arch ]; then
      slice_var="OTOOL_FIXTURE_$2"
      fixture="${!slice_var:-$OTOOL_FIXTURE}"
    fi
    command cat "$fixture"
    ;;
  plutil)
    if [[ " $* " == *" -lint "* ]] && [ "$PLUTIL_EXIT" != 0 ]; then
      echo "TOOL-OUTPUT-MARKER" >&2
      exit "$PLUTIL_EXIT"
    fi
    exec /usr/bin/plutil "$@"
    ;;
  ditto)
    if [ "$DITTO_EXIT" != 0 ]; then
      echo "TOOL-OUTPUT-MARKER" >&2
      exit "$DITTO_EXIT"
    fi
    exec /usr/bin/ditto "$@"
    ;;
  zip)
    if [ "$ZIP_EXIT" != 0 ]; then
      echo "TOOL-OUTPUT-MARKER" >&2
      exit "$ZIP_EXIT"
    fi
    exec /usr/bin/zip "$@"
    ;;
  codesign)
    if [ "${CODESIGN_EXIT-0}" != 0 ]; then
      echo "TOOL-OUTPUT-MARKER" >&2
      exit "$CODESIGN_EXIT"
    fi
    # A real build leaves extended attributes (macOS adds com.apple.provenance); ditto turns them
    # into ._ files in a zip unless it is told not to.
    plist="${*: -1}/Info.plist"
    if [ -f "$plist" ]; then xattr -w test.attribute 1 "$plist"; fi
    ;;
  *)
    command cat "$APP_FIXTURE" >&2
    if [ "$APP_HANG" = 1 ]; then exec sleep 60; fi
    exit "$APP_EXIT"
    ;;
esac
STUB
chmod +x "$stub"
for tool in cargo xcrun nm otool codesign plutil zip ditto; do ln -s stub "$work/bin/$tool"; done
export STUB_LOG="$work/log" STUB_APP="$stub" FAKE_SDK="$work/sdk" FAKE_IPHONE_SDK="$work/iphone-sdk" FAKE_SIM_SDK="$work/sim-sdk"
mkdir -p "$STUB_LOG"

failures=0
fail() {
  echo "FAIL: $1" >&2
  failures=$((failures + 1))
}

reset_stubs() {
  export CARGO_EXIT=0 SWIFTC_EXIT=0 CODESIGN_EXIT=0 PLUTIL_EXIT=0 ZIP_EXIT=0 DITTO_EXIT=0 ACTOOL_EXIT=0 ACTOOL_PARTIAL=good LIPO_EXIT=0 APP_EXIT=0 APP_HANG=0
  # The real nm prints the whole table, reports Rust's bitcode objects on standard error and exits 1.
  export NM_EXIT=1 NM_STDERR="TOOL-OUTPUT-MARKER Not an int attribute"
  export NM_FIXTURE="$fixtures/nm-pass.txt" OTOOL_FIXTURE="$fixtures/otool-pass.txt"
  export APP_FIXTURE="$fixtures/check-pass.txt"
  export BUILD_APPLE_TIMEOUT_S=5
  export LIPO_ARCHS="x86_64 arm64" NM_FIXTURE_X86_64="$fixtures/nm-pass.txt"
  unset DEVELOPER_DIR SDKROOT OTOOL_FIXTURE_arm64 OTOOL_FIXTURE_x86_64
}

# Runs the script from framebind/ with the arguments; sets out, err and status.
run() {
  rm -rf "$STUB_LOG"
  if [ -z "${KEEP_TARGET-}" ]; then rm -rf "$fb/target"; fi
  mkdir -p "$STUB_LOG"
  : >"$STUB_LOG/calls"
  : >"$STUB_LOG/sdkroots"
  status=0
  (cd "$fb" && PATH="$work/bin:$PATH" bash "$fb/scripts/build-apple.sh" "$@") \
    >"$work/out" 2>"$work/err" || status=$?
  out="$(command cat "$work/out")"
  err="$(command cat "$work/err")"
  calls="$(command cat "$STUB_LOG/calls")"
  sdkroots="$(command cat "$STUB_LOG/sdkroots" 2>/dev/null || true)"
}

# Runs the script with target/apple a file, so the route cannot make its folder; sets out, err and
# status, and removes the file. Unlike run, it starts no stub log: no tool is reached.
run_with_apple_a_file() {
  rm -rf "$fb/target"
  mkdir -p "$fb/target"
  : >"$fb/target/apple"
  status=0
  (cd "$fb" && PATH="$work/bin:$PATH" bash "$fb/scripts/build-apple.sh" "$1") \
    >"$work/out" 2>"$work/err" || status=$?
  err="$(command cat "$work/err")"
  out="$(command cat "$work/out")"
  rm -f "$fb/target/apple"
}

expect_status() {
  if [ "$status" != "$2" ]; then fail "$1: exit $status, expected $2 (stderr: $err)"; fi
}

expect_err() {
  if [[ "$err" != *"$2"* ]]; then fail "$1: stderr lacks '$2' (stderr: $err)"; fi
}

# One line on standard error, and none of a tool's own output anywhere.
expect_one_line() {
  if [ "$(printf '%s\n' "$err" | awk 'END { print NR }')" != 1 ]; then
    fail "$1: stderr is not one line (stderr: $err)"
  fi
  if [[ "$out$err" == *TOOL-OUTPUT-MARKER* ]]; then fail "$1: the script printed a tool's output"; fi
}

expect_no_tool() {
  if [ -n "$calls" ]; then fail "$1: a tool ran ($calls)"; fi
}

# The value of key $2 of the plist $1 as JSON, or `raw` text when $4 is raw; "missing" when absent.
plist_value() { plutil -extract "$2" "${3:-json}" -o - "$1" 2>/dev/null || echo missing; }

expect_plist_key() {
  local got
  got="$(plist_value "$2" "$3" "${5:-json}")"
  if [ "$got" != "$4" ]; then fail "$1: $3 is '$got', expected '$4'"; fi
}

tools_of() { printf '%s\n' "$calls" | awk -F'|' 'NF { print $1 }' | tr '\n' ' '; }

# --- Arguments: none reaches a tool ---------------------------------------------------------------
reset_stubs
run
expect_status "no argument" 64
expect_err "no argument" "usage: "
expect_no_tool "no argument"

run bogus
expect_status "unknown target" 64
expect_no_tool "unknown target"

run catalyst --bogus
expect_status "unknown option" 64
expect_no_tool "unknown option"

run catalyst --check --check
expect_status "option twice" 64
expect_no_tool "option twice"

run twin --check
expect_status "twin with --check" 64
expect_no_tool "twin with --check"

run twin --release --release
expect_status "twin option twice" 64
expect_no_tool "twin option twice"

run twin --bogus
expect_status "twin unknown option" 64
expect_no_tool "twin unknown option"

run twin-mac --check
expect_status "twin-mac with --check" 64
expect_no_tool "twin-mac with --check"

run twin-mac --release --release
expect_status "twin-mac option twice" 64
expect_no_tool "twin-mac option twice"

run twin-mac --bogus
expect_status "twin-mac unknown option" 64
expect_no_tool "twin-mac unknown option"

# --- DEVELOPER_DIR and the environment of each call -----------------------------------------------
xcode="/Applications/Xcode-beta.app/Contents/Developer"
run catalyst
expect_status "passing build" 0
if [[ "$out$err" == *TOOL-OUTPUT-MARKER* ]]; then fail "passing build: the script printed a tool's output"; fi
if [ -z "$calls" ]; then fail "passing build: no tool ran"; fi
while IFS='|' read -r name developer incremental _; do
  if [ "$developer" != "$xcode" ]; then fail "unset DEVELOPER_DIR: $name saw '$developer'"; fi
  if [ "$name" = cargo ] && [ "$incremental" != 0 ]; then fail "cargo saw CARGO_INCREMENTAL=$incremental"; fi
done <<<"$calls"

export DEVELOPER_DIR="$work/OtherXcode"
run catalyst
expect_status "own DEVELOPER_DIR" 0
while IFS='|' read -r name developer _; do
  if [ "$developer" != "$work/OtherXcode" ]; then fail "set DEVELOPER_DIR: $name saw '$developer'"; fi
done <<<"$calls"
unset DEVELOPER_DIR

# --- The eight steps, in order, with their arguments ------------------------------------------------
run catalyst
expect_status "order" 0
want="xcrun cargo nm xcrun xcrun codesign otool cargo "
if [ "$(tools_of)" != "$want" ]; then fail "order: '$(tools_of)', expected '$want'"; fi
cargo_calls="$(printf '%s\n' "$calls" | awk -F'|' '$1 == "cargo"')"
if [[ "$cargo_calls" != *"|16.0|build -p framebind-gallery-apple --target aarch64-apple-ios-macabi"* ]]; then
  fail "order: no Catalyst cargo build with IPHONEOS_DEPLOYMENT_TARGET=16.0 ($cargo_calls)"
fi
if [[ "$cargo_calls" != *"--target aarch64-apple-ios"$'\n'* && "$cargo_calls" != *"--target aarch64-apple-ios" ]]; then
  fail "order: no iPhone link check ($cargo_calls)"
fi
if [[ "$cargo_calls" == *--release* ]]; then fail "debug build passed --release"; fi
bundle="$fb/target/apple/catalyst/Framebind Gallery.app"
if [ ! -x "$bundle/Contents/MacOS/FramebindGallery" ]; then fail "bundle: no executable"; fi
expect_plist_key "bundle" "$bundle/Contents/Info.plist" CFBundleName Gallery raw
expect_plist_key "bundle" "$bundle/Contents/Info.plist" UIDeviceFamily '[2,6]'
expect_plist_key "bundle" "$bundle/Contents/Info.plist" CFBundleIconName AppIcon raw
if [ ! -f "$bundle/Contents/Resources/Assets.car" ]; then fail "bundle: no compiled asset catalog in Contents/Resources"; fi
# actool: the Catalyst platform and devices, the shared catalog, the icon, the minimum, the partial
# plist.
cargs="$(command cat "$STUB_LOG/actool-args")"
for want_arg in "actool" "--platform" "macosx" "--ui-framework-family" "uikit" \
  "--target-device" "ipad" "mac" "--minimum-deployment-target" "16.0" "--app-icon" "AppIcon" \
  "--output-partial-info-plist" "$fb/target/apple/catalyst/icon-partial.plist" "--compile" "$bundle/Contents/Resources" \
  "$fb/apple/Gallery/Assets.xcassets"; do
  if ! printf '%s\n' "$cargs" | command grep -qxF -- "$want_arg"; then fail "catalyst actool: no argument '$want_arg'"; fi
done
if [[ "$(tools_of)" == *FramebindGallery* ]]; then fail "without --check the app ran"; fi

# --- swiftc's arguments ---------------------------------------------------------------------------
sdk="$work/sdk"
args="$(command cat "$STUB_LOG/swiftc-args")"
for want_arg in "swiftc" "-target" "arm64-apple-ios16.0-macabi" "-sdk" "$sdk" "-Fsystem" \
  "$sdk/System/iOSSupport/System/Library/Frameworks" "$sdk/System/iOSSupport/usr/lib/swift" \
  "-module-name" "Gallery" "-parse-as-library" "$ffi" \
  "$shell/Common/HostLog.swift" "$shell/Common/HostSession.swift" \
  "$shell/iOS/HostView.swift" "$shell/iOS/HostSceneDelegate.swift" \
  "$fb/apple/Gallery/Gallery/AppDelegate.swift" "$fb/apple/Gallery/Gallery/SceneDelegate.swift" \
  "$fb/target/aarch64-apple-ios-macabi/debug/libframebind_gallery_apple.a" \
  "-framework" "Metal" "QuartzCore" "UIKit" "-o" "$bundle/Contents/MacOS/FramebindGallery"; do
  if ! printf '%s\n' "$args" | command grep -qxF -- "$want_arg"; then fail "swiftc: no argument '$want_arg'"; fi
done
if [[ "$args" == *"/macOS/"* ]]; then fail "swiftc: a path under macOS/"; fi
if printf '%s\n' "$args" | command grep -qx -- "-O"; then fail "debug build passed -O to swiftc"; fi

run catalyst --release
expect_status "release" 0
if ! printf '%s\n' "$calls" | awk -F'|' '$1 == "cargo"' | command grep -q -- "--release"; then
  fail "release: cargo lacks --release"
fi
if ! command grep -qx -- "-O" "$STUB_LOG/swiftc-args"; then fail "release: swiftc lacks -O"; fi
if ! command grep -qxF "$fb/target/aarch64-apple-ios-macabi/release/libframebind_gallery_apple.a" "$STUB_LOG/swiftc-args"; then
  fail "release: swiftc has no release archive"
fi

# --- CARGO_TARGET_DIR: the archive is where cargo put it; the bundle stays under target/apple ----
for folder in "$work/elsewhere" "../relative-target"; do
  export CARGO_TARGET_DIR="$folder"
  run catalyst
  unset CARGO_TARGET_DIR
  expect_status "CARGO_TARGET_DIR $folder" 0
  case "$folder" in /*) base="$folder" ;; *) base="$fb/$folder" ;; esac
  if ! command grep -qxF "$base/aarch64-apple-ios-macabi/debug/libframebind_gallery_apple.a" "$STUB_LOG/swiftc-args"; then
    fail "CARGO_TARGET_DIR $folder: swiftc has no archive from it"
  fi
  if [ ! -x "$fb/target/apple/catalyst/Framebind Gallery.app/Contents/MacOS/FramebindGallery" ]; then
    fail "CARGO_TARGET_DIR $folder: the bundle is not under target/apple/catalyst"
  fi
done
rm -rf "$work/elsewhere" "$work/relative-target"

# --- nm: every name the header declares -------------------------------------------------------------
export NM_FIXTURE="$fixtures/nm-missing-resize.txt"
run catalyst
expect_status "nm without a declared name" 1
expect_err "nm without a declared name" "framebind_host_resize"
expect_one_line "nm without a declared name"
if [[ "$(tools_of)" == *swiftc* ]] || [[ "$calls" == *swiftc* ]]; then fail "nm failure: swiftc ran"; fi
reset_stubs

: >"$work/nm-empty.txt"
export NM_FIXTURE="$work/nm-empty.txt" NM_EXIT=0 NM_STDERR=""
run catalyst
expect_status "nm prints nothing" 2
expect_err "nm prints nothing" "nm"
expect_one_line "nm prints nothing"
reset_stubs

export NM_FIXTURE="$work/nm-empty.txt"
run catalyst
expect_status "nm fails with an error only" 2
expect_err "nm fails with an error only" "nm failed"
expect_one_line "nm fails with an error only"
reset_stubs

# --- otool: platform 6 and minimum 16.0 -------------------------------------------------------------
export OTOOL_FIXTURE="$fixtures/otool-platform-2.txt"
run catalyst
expect_status "platform 2" 1
expect_err "platform 2" "platform"
expect_one_line "platform 2"
export OTOOL_FIXTURE="$fixtures/otool-minos-15.txt"
run catalyst
expect_status "minimum 15.0" 1
expect_err "minimum 15.0" "15.0"
expect_one_line "minimum 15.0"
reset_stubs

# --- --check ------------------------------------------------------------------------------------------
run catalyst --check
expect_status "passing check" 0
if [ "$(tools_of)" != "xcrun cargo nm xcrun xcrun codesign otool FramebindGallery cargo " ]; then
  fail "check order: '$(tools_of)'"
fi
if ! printf '%s\n' "$calls" | command grep -q '^FramebindGallery|.*|--check$'; then fail "check: the app got no --check"; fi
if [[ "$out" != *"fonts=1"* || "$out" != *"metal=apple9"* ]]; then fail "check: the run's lines are not printed ($out)"; fi

export APP_FIXTURE="$fixtures/check-no-metal.txt"
run catalyst --check
expect_status "no metal line" 1
expect_err "no metal line" "metal=apple"
expect_one_line "no metal line"
export APP_FIXTURE="$fixtures/check-metal-no-number.txt"
run catalyst --check
expect_status "metal line with no number" 1
expect_err "metal line with no number" "metal=apple"
expect_one_line "metal line with no number"
export APP_FIXTURE="$fixtures/check-no-fonts.txt"
run catalyst --check
expect_status "no fonts line" 1
expect_err "no fonts line" "fonts="
expect_one_line "no fonts line"
reset_stubs

export APP_EXIT=1
run catalyst --check
expect_status "the run exits 1" 1
expect_one_line "the run exits 1"
if [ "$(tools_of)" != "xcrun cargo nm xcrun xcrun codesign otool FramebindGallery " ]; then
  fail "the run exits 1: '$(tools_of)'"
fi
reset_stubs

export APP_HANG=1 BUILD_APPLE_TIMEOUT_S=1
start=$SECONDS
run catalyst --check
expect_status "the run hangs" 1
expect_one_line "the run hangs"
expect_err "the run hangs" "1 s"
if [ $((SECONDS - start)) -gt 10 ]; then fail "the run hangs: the script waited $((SECONDS - start)) s"; fi
reset_stubs

# --- twin: the SwiftUI twin's bundle, with no Rust and no nm step ----------------------------------
reset_stubs
run twin
expect_status "twin" 0
if [[ "$out$err" == *TOOL-OUTPUT-MARKER* ]]; then fail "twin: the script printed a tool's output"; fi
want="xcrun xcrun codesign otool "
if [ "$(tools_of)" != "$want" ]; then fail "twin order: '$(tools_of)', expected '$want'"; fi
while IFS='|' read -r name developer _; do
  if [ "$developer" != "$xcode" ]; then fail "twin, unset DEVELOPER_DIR: $name saw '$developer'"; fi
done <<<"$calls"
tbundle="$fb/target/apple/catalyst/Framebind SwiftUI Twin.app"
if [ ! -x "$tbundle/Contents/MacOS/FramebindSwiftUITwin" ]; then fail "twin bundle: no executable"; fi
if ! cmp -s "$tbundle/Contents/Info.plist" "$twin/Info.plist"; then fail "twin bundle: Info.plist differs"; fi
if [[ "$out" != *"bundle: target/apple/catalyst/Framebind SwiftUI Twin.app"* ]]; then
  fail "twin: the bundle path is not printed ($out)"
fi
if ! printf '%s\n' "$calls" | command grep -qF "codesign|$xcode|0|unset|--force --sign - $tbundle"; then
  fail "twin: codesign is not ad hoc on the bundle ($calls)"
fi
targs="$(command cat "$STUB_LOG/swiftc-args")"
for want_arg in "swiftc" "-target" "arm64-apple-ios16.0-macabi" "-sdk" "$sdk" "-Fsystem" \
  "$sdk/System/iOSSupport/System/Library/Frameworks" "$sdk/System/iOSSupport/usr/lib/swift" \
  "-module-name" "FramebindSwiftUITwin" "-parse-as-library" "-warnings-as-errors" \
  "$twin/Sources/TwinApp.swift" "$twin/Sources/HomePage.swift" "$twin/Sources/ListPage.swift" \
  "-o" "$tbundle/Contents/MacOS/FramebindSwiftUITwin"; do
  if ! printf '%s\n' "$targs" | command grep -qxF -- "$want_arg"; then fail "twin swiftc: no argument '$want_arg'"; fi
done
if printf '%s\n' "$targs" | command grep -qx -- "-O"; then fail "twin debug build passed -O"; fi
if [[ "$targs" == *libframebind* || "$targs" == *"-framework"* || "$targs" == *FramebindHostFFI* ]]; then
  fail "twin swiftc: an archive, a framework or the C module ($targs)"
fi

run twin --release
expect_status "twin release" 0
if ! command grep -qx -- "-O" "$STUB_LOG/swiftc-args"; then fail "twin release: swiftc lacks -O"; fi

export DEVELOPER_DIR="$work/OtherXcode"
run twin
expect_status "twin, own DEVELOPER_DIR" 0
while IFS='|' read -r name developer _; do
  if [ "$developer" != "$work/OtherXcode" ]; then fail "twin, set DEVELOPER_DIR: $name saw '$developer'"; fi
done <<<"$calls"
unset DEVELOPER_DIR

# A Rust build that would fail is not run by the twin.
export CARGO_EXIT=101 NM_FIXTURE="$work/nm-empty.txt"
run twin
expect_status "twin with a failing cargo" 0
reset_stubs

# The two routes keep each other's bundles: neither clears the other's folder.
run catalyst
mkdir -p "$tbundle/Contents"
: >"$tbundle/Contents/stale"
KEEP_TARGET=1 run twin
expect_status "twin after catalyst" 0
if [ -e "$tbundle/Contents/stale" ]; then fail "twin: a stale file of its own bundle stayed"; fi
if [ ! -x "$bundle/Contents/MacOS/FramebindGallery" ] || [ ! -f "$fb/target/apple/catalyst/cargo.log" ]; then
  fail "twin after catalyst: the gallery's bundle or logs are gone"
fi
KEEP_TARGET=1 run catalyst
expect_status "catalyst after twin" 0
if [ ! -x "$tbundle/Contents/MacOS/FramebindSwiftUITwin" ]; then fail "catalyst after twin: the twin's bundle is gone"; fi

export OTOOL_FIXTURE="$fixtures/otool-platform-2.txt"
run twin
expect_status "twin platform 2" 1
expect_err "twin platform 2" "platform"
expect_one_line "twin platform 2"
export OTOOL_FIXTURE="$fixtures/otool-minos-15.txt"
run twin
expect_status "twin minimum 15.0" 1
expect_err "twin minimum 15.0" "15.0"
expect_one_line "twin minimum 15.0"
reset_stubs

export SWIFTC_EXIT=1
run twin
expect_status "twin swiftc fails" 2
expect_err "twin swiftc fails" "swiftc"
expect_one_line "twin swiftc fails"
if [ "$(tools_of)" != "xcrun xcrun " ]; then fail "twin swiftc fails: later steps ran ('$(tools_of)')"; fi
reset_stubs

export CODESIGN_EXIT=1
run twin
expect_status "twin codesign fails" 2
expect_err "twin codesign fails" "codesign"
expect_one_line "twin codesign fails"
reset_stubs

mv "$twin/Info.plist" "$work/Info.plist.kept"
run twin
mv "$work/Info.plist.kept" "$twin/Info.plist"
expect_status "twin without Info.plist" 2
expect_err "twin without Info.plist" "cp failed"
expect_one_line "twin without Info.plist"

mkdir "$work/sources.kept"
mv "$twin/Sources"/*.swift "$work/sources.kept/"
run twin
mv "$work/sources.kept"/*.swift "$twin/Sources/"
expect_status "twin without sources" 1
expect_err "twin without sources" "no Swift files"
expect_one_line "twin without sources"

# The plist of an iPhone-family bundle: the shared one with the iPhone keys set. $1 labels the
# case, $2 is the plist, $3 the CFBundleSupportedPlatforms value (JSON) and $4 the DTPlatformName.
expect_iphone_plist() {
  local label="$1" plist="$2"
  expect_plist_key "$label" "$plist" UIDeviceFamily '[1,2]'
  expect_plist_key "$label" "$plist" MinimumOSVersion 16.0 raw
  expect_plist_key "$label" "$plist" LSRequiresIPhoneOS true raw
  expect_plist_key "$label" "$plist" CFBundleSupportedPlatforms "$3"
  expect_plist_key "$label" "$plist" DTPlatformName "$4" raw
  expect_plist_key "$label" "$plist" UIRequiredDeviceCapabilities '["arm64"]'
  expect_plist_key "$label" "$plist" UILaunchScreen '{}'
  expect_plist_key "$label" "$plist" UISupportedInterfaceOrientations \
    '["UIInterfaceOrientationPortrait","UIInterfaceOrientationLandscapeLeft","UIInterfaceOrientationLandscapeRight"]'
  expect_plist_key "$label" "$plist" 'UISupportedInterfaceOrientations~ipad' \
    '["UIInterfaceOrientationPortrait","UIInterfaceOrientationPortraitUpsideDown","UIInterfaceOrientationLandscapeLeft","UIInterfaceOrientationLandscapeRight"]'
  expect_plist_key "$label" "$plist" CFBundleName Gallery raw
  expect_plist_key "$label" "$plist" CFBundleIconName AppIcon raw
}

# plutil: the keys are set, then the file is checked, then the bundle is signed. $1 labels the
# case and $2 is the bundle.
expect_lint_after_keys() {
  local plutil_lines lint_line sign_line last_replace
  plutil_lines="$(printf '%s\n' "$calls" | awk -F'|' '{ print NR "|" $1 "|" $5 }' | command grep '|plutil|' || true)"
  lint_line="$(printf '%s\n' "$plutil_lines" | command grep -F -- "-lint $2/Info.plist" | cut -d'|' -f1 || true)"
  sign_line="$(printf '%s\n' "$calls" | awk -F'|' '$1 == "codesign" { print NR }')"
  last_replace="$(printf '%s\n' "$plutil_lines" | command grep -F -- "-replace" | tail -n 1 | cut -d'|' -f1 || true)"
  if [ -z "$lint_line" ] || [ -z "$last_replace" ] || [ "$last_replace" -ge "$lint_line" ] || [ "$lint_line" -ge "$sign_line" ]; then
    fail "$1: plutil -lint is not between the keys and codesign ($plutil_lines)"
  fi
}

# --- ipa: the iPhone build packed into an .ipa, signed ad hoc, never run -------------------------
reset_stubs
ios_out="$fb/target/apple/ios"
ios_app="$ios_out/Payload/Framebind Gallery.app"
isdk="$work/iphone-sdk"
ipa_file="$ios_out/Framebind Gallery.ipa"
shared_plist_kept="$work/shared-plist.kept"
cp "$fb/apple/Gallery/Info.plist" "$shared_plist_kept"
# otool-platform-2.txt equals the LC_BUILD_VERSION command of a real iPhone build (platform 2,
# minimum 16.0, from `otool -l`, trimmed); otool-ios-minos-15.txt is that file with the minimum
# edited to 15.0. The Catalyst cases read it as a wrong platform.
ios_otool="$fixtures/otool-platform-2.txt"
export OTOOL_FIXTURE="$ios_otool"

run ipa --check
expect_status "ipa --check" 64
expect_no_tool "ipa --check"
run ipa --bad
expect_status "ipa unknown option" 64
expect_no_tool "ipa unknown option"
run ipa --release --release
expect_status "ipa option twice" 64
expect_no_tool "ipa option twice"

rm -rf "$fb/target"
mkdir -p "$ios_out"
: >"$ios_out/stale"
KEEP_TARGET=1 run ipa
expect_status "ipa" 0
if [[ "$out$err" == *TOOL-OUTPUT-MARKER* ]]; then fail "ipa: the script printed a tool's output"; fi
want="xcrun cargo nm xcrun xcrun codesign otool zip "
if [ "$(tools_of | sed 's/plutil //g')" != "$want" ]; then fail "ipa order: '$(tools_of)', expected '$want' with plutil"; fi
want_out="ok sdk"$'\n'"ok cargo"$'\n'"ok nm"$'\n'"ok swiftc"$'\n'"ok icon"$'\n'"ok plist"$'\n'"ok codesign"$'\n'"ok otool"$'\n'"ok zip"$'\n'"ipa: target/apple/ios/Framebind Gallery.ipa"
if [ "$out" != "$want_out" ]; then fail "ipa: output is '$out'"; fi
while IFS='|' read -r name developer _; do
  if [ "$developer" != "$xcode" ]; then fail "ipa, unset DEVELOPER_DIR: $name saw '$developer'"; fi
done <<<"$calls"
if [ -e "$ios_out/stale" ]; then fail "ipa: a stale file of its own folder stayed"; fi
if [ ! -f "$ios_out/cargo.log" ]; then fail "ipa: no tool log in target/apple/ios"; fi
if ! cmp -s "$fb/apple/Gallery/Info.plist" "$shared_plist_kept"; then fail "ipa: the shared Info.plist changed"; fi
if [ -e "$fb/target/apple/catalyst" ]; then fail "ipa: it made target/apple/catalyst"; fi

# The calls: the iPhone SDK, the iPhone library, no Catalyst target and no run.
if ! printf '%s\n' "$calls" | command grep -qxF "xcrun|$xcode|0|unset|--sdk iphoneos --show-sdk-path"; then
  fail "ipa: no iphoneos SDK query ($calls)"
fi
if [[ "$calls" == *macosx* || "$calls" == *macabi* ]]; then fail "ipa: a macOS or Catalyst argument ($calls)"; fi
cargo_calls="$(printf '%s\n' "$calls" | awk -F'|' '$1 == "cargo"')"
if [ "$cargo_calls" != "cargo|$xcode|0|16.0|build -p framebind-gallery-apple --target aarch64-apple-ios" ]; then
  fail "ipa: cargo call is '$cargo_calls'"
fi
iargs="$(command cat "$STUB_LOG/swiftc-args")"
for want_arg in "swiftc" "-target" "arm64-apple-ios16.0" "-sdk" "$isdk" "-module-name" "Gallery" \
  "-parse-as-library" "-warnings-as-errors" "-I" "$ffi" \
  "$shell/Common/HostLog.swift" "$shell/Common/HostSession.swift" \
  "$shell/iOS/HostView.swift" "$shell/iOS/HostSceneDelegate.swift" \
  "$fb/apple/Gallery/Gallery/AppDelegate.swift" "$fb/apple/Gallery/Gallery/SceneDelegate.swift" \
  "$fb/target/aarch64-apple-ios/debug/libframebind_gallery_apple.a" \
  "-framework" "Metal" "QuartzCore" "UIKit" "Foundation" "-lobjc" "-o" "$ios_app/FramebindGallery"; do
  if ! printf '%s\n' "$iargs" | command grep -qxF -- "$want_arg"; then fail "ipa swiftc: no argument '$want_arg'"; fi
done
if [[ "$iargs" == *"/macOS/"* || "$iargs" == *iOSSupport* || "$iargs" == *-Fsystem* ]]; then
  fail "ipa swiftc: a macOS or iOSSupport argument ($iargs)"
fi
if printf '%s\n' "$iargs" | command grep -qx -- "-O"; then fail "ipa debug build passed -O to swiftc"; fi
if [ "$(command cat "$STUB_LOG/swiftc-sdkroot")" != "$isdk" ]; then
  fail "ipa: swiftc saw SDKROOT '$(command cat "$STUB_LOG/swiftc-sdkroot")'"
fi
if [ "$(printf '%s\n' "$sdkroots" | awk -F'|' '$1 != "xcrun" && $2 != "unset"')" != "" ]; then
  fail "ipa: SDKROOT reached another tool ($sdkroots)"
fi

# actool: the iphoneos platform, the shared catalog, the icon, the minimum, the partial plist.
aargs="$(command cat "$STUB_LOG/actool-args")"
for want_arg in "actool" "--platform" "iphoneos" "--minimum-deployment-target" "16.0" "--app-icon" "AppIcon" \
  "--target-device" "iphone" "ipad" "--output-partial-info-plist" "$ios_out/icon-partial.plist" \
  "--compile" "$ios_app" "$fb/apple/Gallery/Assets.xcassets"; do
  if ! printf '%s\n' "$aargs" | command grep -qxF -- "$want_arg"; then fail "ipa actool: no argument '$want_arg'"; fi
done

# The .ipa: Payload/ at its root, the executable and Info.plist inside the app.
if [ ! -f "$ipa_file" ]; then fail "ipa: no .ipa at target/apple/ios/Framebind Gallery.ipa"; fi
listing="$(unzip -Z1 "$ipa_file" 2>/dev/null || true)"
for want_entry in "Payload/Framebind Gallery.app/FramebindGallery" "Payload/Framebind Gallery.app/Info.plist" \
  "Payload/Framebind Gallery.app/Assets.car"; do
  if ! printf '%s\n' "$listing" | command grep -qxF -- "$want_entry"; then fail "ipa: the .ipa lacks '$want_entry'"; fi
done
if printf '%s\n' "$listing" | command grep -qv '^Payload/'; then fail "ipa: an entry outside Payload/ ($listing)"; fi
rm -rf "$work/ipa-x"
mkdir "$work/ipa-x"
unzip -q "$ipa_file" -d "$work/ipa-x" 2>/dev/null || fail "ipa: the .ipa does not unzip"
if [ ! -x "$work/ipa-x/Payload/Framebind Gallery.app/FramebindGallery" ]; then fail "ipa: the executable is not executable"; fi

# The plist: the shared one with the iPhone keys set.
expect_iphone_plist "ipa plist" "$work/ipa-x/Payload/Framebind Gallery.app/Info.plist" '["iPhoneOS"]' iphoneos
expect_lint_after_keys "ipa" "$ios_app"
if ! printf '%s\n' "$calls" | command grep -qF "codesign|$xcode|0|unset|--force --sign - $ios_app"; then
  fail "ipa: codesign is not ad hoc on the bundle ($calls)"
fi

run ipa --release
expect_status "ipa release" 0
if ! printf '%s\n' "$calls" | awk -F'|' '$1 == "cargo"' | command grep -q -- "--release"; then
  fail "ipa release: cargo lacks --release"
fi
if ! command grep -qx -- "-O" "$STUB_LOG/swiftc-args"; then fail "ipa release: swiftc lacks -O"; fi
if ! command grep -qxF "$fb/target/aarch64-apple-ios/release/libframebind_gallery_apple.a" "$STUB_LOG/swiftc-args"; then
  fail "ipa release: swiftc has no release archive"
fi
if [ ! -f "$ipa_file" ]; then fail "ipa release: no .ipa"; fi

export DEVELOPER_DIR="$work/OtherXcode"
run ipa
expect_status "ipa, own DEVELOPER_DIR" 0
while IFS='|' read -r name developer _; do
  if [ "$developer" != "$work/OtherXcode" ]; then fail "ipa, set DEVELOPER_DIR: $name saw '$developer'"; fi
done <<<"$calls"
unset DEVELOPER_DIR

export CARGO_TARGET_DIR="$work/elsewhere"
run ipa
unset CARGO_TARGET_DIR
expect_status "ipa with CARGO_TARGET_DIR" 0
if ! command grep -qxF "$work/elsewhere/aarch64-apple-ios/debug/libframebind_gallery_apple.a" "$STUB_LOG/swiftc-args"; then
  fail "ipa with CARGO_TARGET_DIR: swiftc has no archive from it"
fi
if [ ! -f "$ipa_file" ]; then fail "ipa with CARGO_TARGET_DIR: the .ipa is not under target/apple/ios"; fi
rm -rf "$work/elsewhere"

# The routes keep each other's folders: ipa leaves target/apple/catalyst as it was.
export OTOOL_FIXTURE="$fixtures/otool-pass.txt"
run catalyst
: >"$fb/target/apple/catalyst/marker"
: >"$fb/target/apple/keep"
: >"$fb/target/keep"
: >"$fb/keep"
export OTOOL_FIXTURE="$ios_otool"
KEEP_TARGET=1 run ipa
expect_status "ipa after catalyst" 0
if [ ! -f "$fb/target/apple/keep" ] || [ ! -f "$fb/target/keep" ] || [ ! -f "$fb/keep" ]; then
  fail "ipa after catalyst: it removed a file outside target/apple/ios"
fi
if [ ! -x "$bundle/Contents/MacOS/FramebindGallery" ] || [ ! -f "$fb/target/apple/catalyst/cargo.log" ] \
  || [ ! -f "$fb/target/apple/catalyst/marker" ]; then
  fail "ipa after catalyst: the gallery's bundle, logs or a file of its folder are gone"
fi
export OTOOL_FIXTURE="$fixtures/otool-pass.txt"
KEEP_TARGET=1 run catalyst
expect_status "catalyst after ipa" 0
if [ ! -f "$ipa_file" ] || [ ! -d "$ios_app" ]; then fail "catalyst after ipa: the .ipa or its bundle is gone"; fi
KEEP_TARGET=1 run twin
expect_status "twin after ipa" 0
if [ ! -f "$ipa_file" ]; then fail "twin after ipa: the .ipa is gone"; fi
export OTOOL_FIXTURE="$ios_otool"

# nm: every name the header declares, in the iPhone archive.
export NM_FIXTURE="$fixtures/nm-missing-resize.txt"
run ipa
expect_status "ipa nm without a declared name" 1
expect_err "ipa nm without a declared name" "framebind_host_resize"
expect_one_line "ipa nm without a declared name"
if [[ "$calls" == *swiftc* ]]; then fail "ipa nm failure: swiftc ran"; fi
if [ -e "$ipa_file" ]; then fail "ipa nm failure: an .ipa was made"; fi
reset_stubs
export OTOOL_FIXTURE="$ios_otool"

: >"$work/nm-empty.txt"
export NM_FIXTURE="$work/nm-empty.txt" NM_EXIT=0 NM_STDERR=""
run ipa
expect_status "ipa nm prints nothing" 2
expect_err "ipa nm prints nothing" "nm failed (see target/apple/ios/nm-err.log)"
expect_one_line "ipa nm prints nothing"
reset_stubs
export OTOOL_FIXTURE="$ios_otool"

# otool: platform 2 and minimum 16.0; a Catalyst executable is not an iPhone one.
export OTOOL_FIXTURE="$fixtures/otool-pass.txt"
run ipa
expect_status "ipa platform 6" 1
expect_err "ipa platform 6" "platform is '6', expected 2"
expect_one_line "ipa platform 6"
export OTOOL_FIXTURE="$fixtures/otool-ios-minos-15.txt"
run ipa
expect_status "ipa minimum 15.0" 1
expect_err "ipa minimum 15.0" "15.0"
expect_one_line "ipa minimum 15.0"
if [ -e "$ipa_file" ]; then fail "ipa otool failure: an .ipa was made"; fi
if [[ "$(tools_of)" == *zip* ]]; then fail "ipa otool failure: zip ran"; fi
reset_stubs
export OTOOL_FIXTURE="$ios_otool"

# A tool that fails: exit 2, one line naming the tool and its log in target/apple/ios.
export CARGO_EXIT=101
run ipa
expect_status "ipa cargo fails" 2
expect_err "ipa cargo fails" "cargo failed (see target/apple/ios/cargo.log)"
expect_one_line "ipa cargo fails"
if [ "$(tools_of)" != "xcrun cargo " ]; then fail "ipa cargo fails: later steps ran ('$(tools_of)')"; fi
reset_stubs
export OTOOL_FIXTURE="$ios_otool"

export SWIFTC_EXIT=1
run ipa
expect_status "ipa swiftc fails" 2
expect_err "ipa swiftc fails" "swiftc failed (see target/apple/ios/swiftc.log)"
expect_one_line "ipa swiftc fails"
reset_stubs
export OTOOL_FIXTURE="$ios_otool"

export PLUTIL_EXIT=1
run ipa
expect_status "ipa plutil -lint fails" 2
expect_err "ipa plutil -lint fails" "plutil failed (see target/apple/ios/plutil.log)"
expect_one_line "ipa plutil -lint fails"
if [[ "$(tools_of)" == *codesign* ]]; then fail "ipa plutil -lint fails: codesign ran"; fi
reset_stubs
export OTOOL_FIXTURE="$ios_otool"

export ACTOOL_EXIT=1
run ipa
expect_status "ipa actool fails" 2
expect_err "ipa actool fails" "actool failed (see target/apple/ios/actool.log)"
expect_one_line "ipa actool fails"
if [[ "$(tools_of)" == *codesign* ]]; then fail "ipa actool fails: codesign ran"; fi
reset_stubs
export OTOOL_FIXTURE="$ios_otool"

export ACTOOL_PARTIAL=bad
run ipa
expect_status "ipa partial plist is not a plist" 2
expect_err "ipa partial plist is not a plist" "plistbuddy failed (see target/apple/ios/plistbuddy.log)"
expect_one_line "ipa partial plist is not a plist"
if [[ "$(tools_of)" == *codesign* ]]; then fail "ipa bad partial plist: codesign ran"; fi
reset_stubs
export OTOOL_FIXTURE="$ios_otool"

export CODESIGN_EXIT=1
run ipa
expect_status "ipa codesign fails" 2
expect_err "ipa codesign fails" "codesign failed (see target/apple/ios/codesign.log)"
expect_one_line "ipa codesign fails"
reset_stubs
export OTOOL_FIXTURE="$ios_otool"

export ZIP_EXIT=1
run ipa
expect_status "ipa zip fails" 2
expect_err "ipa zip fails" "zip failed (see target/apple/ios/zip.log)"
expect_one_line "ipa zip fails"
reset_stubs
export OTOOL_FIXTURE="$ios_otool"

# The shared Info.plist is missing, or is not a plist.
mv "$fb/apple/Gallery/Info.plist" "$work/Info.plist.kept"
run ipa
mv "$work/Info.plist.kept" "$fb/apple/Gallery/Info.plist"
expect_status "ipa without Info.plist" 2
expect_err "ipa without Info.plist" "cp failed"
expect_one_line "ipa without Info.plist"
printf '%s\n' 'not a plist' >"$fb/apple/Gallery/Info.plist"
run ipa
cp "$shared_plist_kept" "$fb/apple/Gallery/Info.plist"
expect_status "ipa with a broken Info.plist" 2
expect_err "ipa with a broken Info.plist" "plutil failed"
expect_one_line "ipa with a broken Info.plist"
if [ -e "$ipa_file" ]; then fail "ipa with a broken Info.plist: an .ipa was made"; fi

run_with_apple_a_file ipa
expect_status "ipa with target/apple a file" 2
expect_err "ipa with target/apple a file" "mkdir"
expect_one_line "ipa with target/apple a file"
reset_stubs

# --- sim: the universal simulator build, a zipped .app, never run --------------------------------
reset_stubs
sim_out="$fb/target/apple/sim"
sim_app="$sim_out/Framebind Gallery.app"
sim_zip="$sim_out/Framebind Gallery.zip"
ssdk="$work/sim-sdk"
arm_archive="$fb/target/aarch64-apple-ios-sim/debug/libframebind_gallery_apple.a"
x86_archive="$fb/target/x86_64-apple-ios/debug/libframebind_gallery_apple.a"
# otool-sim-pass.txt is the LC_BUILD_VERSION command of a real simulator build (platform 7, minimum
# 16.0, from `otool -arch <slice> -l`, trimmed); otool-sim-minos-15.txt is that file with the
# minimum edited to 15.0. otool-platform-2.txt (an iPhone build) and otool-pass.txt (Catalyst) are
# wrong platforms for it.
sim_otool="$fixtures/otool-sim-pass.txt"
export OTOOL_FIXTURE="$sim_otool"

run sim --check
expect_status "sim --check" 64
expect_no_tool "sim --check"
run sim --bad
expect_status "sim unknown option" 64
expect_no_tool "sim unknown option"
run sim --release --release
expect_status "sim option twice" 64
expect_no_tool "sim option twice"

rm -rf "$fb/target"
mkdir -p "$sim_out" "$fb/target/apple/ios" "$fb/target/apple/catalyst"
: >"$sim_out/stale"
: >"$fb/target/apple/ios/keep"
: >"$fb/target/apple/catalyst/keep"
: >"$fb/target/apple/keep"
: >"$fb/target/keep"
: >"$fb/keep"
KEEP_TARGET=1 run sim
expect_status "sim" 0
if [[ "$out$err" == *TOOL-OUTPUT-MARKER* ]]; then fail "sim: the script printed a tool's output"; fi
want="xcrun cargo cargo nm nm xcrun xcrun xcrun xcrun xcrun codesign otool otool ditto "
if [ "$(tools_of | sed 's/plutil //g')" != "$want" ]; then fail "sim order: '$(tools_of)', expected '$want' with plutil"; fi
want_out="ok sdk"$'\n'"ok cargo"$'\n'"ok nm"$'\n'"ok swiftc"$'\n'"ok lipo"$'\n'"ok icon"$'\n'"ok plist"$'\n'"ok codesign"$'\n'"ok otool"$'\n'"ok zip"$'\n'"sim: target/apple/sim/Framebind Gallery.zip"
if [ "$out" != "$want_out" ]; then fail "sim: output is '$out'"; fi
while IFS='|' read -r name developer _; do
  if [ "$developer" != "$xcode" ]; then fail "sim, unset DEVELOPER_DIR: $name saw '$developer'"; fi
done <<<"$calls"
for kept in "$fb/target/apple/ios/keep" "$fb/target/apple/catalyst/keep" "$fb/target/apple/keep" "$fb/target/keep" "$fb/keep"; do
  if [ ! -f "$kept" ]; then fail "sim: it removed $kept"; fi
done
if [ -e "$sim_out/stale" ]; then fail "sim: a stale file of its own folder stayed"; fi
if [ ! -f "$sim_out/cargo-arm64.log" ] || [ ! -f "$sim_out/cargo-x86_64.log" ]; then fail "sim: no tool logs in target/apple/sim"; fi
# Each archive's nm check keeps a pair of logs of its own.
if [ ! -f "$sim_out/nm-arm64.log" ] || [ ! -f "$sim_out/nm-x86_64.log" ]; then fail "sim: no nm log per architecture"; fi
if ! cmp -s "$fb/apple/Gallery/Info.plist" "$shared_plist_kept"; then fail "sim: the shared Info.plist changed"; fi

# The calls: the simulator SDK, one library per architecture, nothing for the other platforms.
if ! printf '%s\n' "$calls" | command grep -qxF "xcrun|$xcode|0|unset|--sdk iphonesimulator --show-sdk-path"; then
  fail "sim: no iphonesimulator SDK query ($calls)"
fi
if [[ "$calls" == *macosx* || "$calls" == *macabi* || "$calls" == *iphoneos* ]]; then
  fail "sim: a macOS, Catalyst or iphoneos argument ($calls)"
fi
cargo_calls="$(printf '%s\n' "$calls" | awk -F'|' '$1 == "cargo"')"
want_cargo="cargo|$xcode|0|16.0|build -p framebind-gallery-apple --target aarch64-apple-ios-sim"$'\n'"cargo|$xcode|0|16.0|build -p framebind-gallery-apple --target x86_64-apple-ios"
if [ "$cargo_calls" != "$want_cargo" ]; then fail "sim: cargo calls are '$cargo_calls'"; fi

# swiftc, once per architecture, each with its own target, archive and output; SDKROOT for swiftc.
expect_sim_swiftc() {
  local n="$1" target="$2" archive="$3" slice="$4" other_archive="$5" args
  args="$(command cat "$STUB_LOG/swiftc-args.$n" 2>/dev/null || true)"
  for want_arg in "swiftc" "-target" "$target" "-sdk" "$ssdk" "-module-name" "Gallery" \
    "-parse-as-library" "-warnings-as-errors" "-I" "$ffi" \
    "$shell/Common/HostLog.swift" "$shell/Common/HostSession.swift" \
    "$shell/iOS/HostView.swift" "$shell/iOS/HostSceneDelegate.swift" \
    "$fb/apple/Gallery/Gallery/AppDelegate.swift" "$fb/apple/Gallery/Gallery/SceneDelegate.swift" \
    "$archive" "-framework" "Metal" "QuartzCore" "UIKit" "Foundation" "-lobjc" \
    "-o" "$sim_out/FramebindGallery-$slice"; do
    if ! printf '%s\n' "$args" | command grep -qxF -- "$want_arg"; then fail "sim swiftc $slice: no argument '$want_arg'"; fi
  done
  if [[ "$args" == *"$other_archive"* ]]; then fail "sim swiftc $slice: it links the other architecture's archive"; fi
  if [[ "$args" == *"/macOS/"* || "$args" == *iOSSupport* || "$args" == *-Fsystem* ]]; then
    fail "sim swiftc $slice: a macOS or iOSSupport argument ($args)"
  fi
  if printf '%s\n' "$args" | command grep -qx -- "-O"; then fail "sim debug build passed -O to swiftc $slice"; fi
  if [ "$(command cat "$STUB_LOG/swiftc-sdkroot.$n" 2>/dev/null || true)" != "$ssdk" ]; then
    fail "sim: swiftc $slice saw SDKROOT '$(command cat "$STUB_LOG/swiftc-sdkroot.$n" 2>/dev/null || true)'"
  fi
}
expect_sim_swiftc 0 arm64-apple-ios16.0-simulator "$arm_archive" arm64 "$x86_archive"
expect_sim_swiftc 1 x86_64-apple-ios16.0-simulator "$x86_archive" x86_64 "$arm_archive"
if [ -e "$STUB_LOG/swiftc-args.2" ]; then fail "sim: swiftc ran more than twice"; fi
if [ "$(printf '%s\n' "$sdkroots" | awk -F'|' '$1 != "xcrun" && $2 != "unset"')" != "" ]; then
  fail "sim: SDKROOT reached another tool ($sdkroots)"
fi

# lipo joins the two slices into the bundle's executable, then reads the architectures back.
lipo_args="$(command cat "$STUB_LOG/lipo-args" 2>/dev/null || true)"
for want_arg in "lipo" "-create" "$sim_out/FramebindGallery-arm64" "$sim_out/FramebindGallery-x86_64" \
  "-output" "$sim_app/FramebindGallery" "-archs"; do
  if ! printf '%s\n' "$lipo_args" | command grep -qxF -- "$want_arg"; then fail "sim lipo: no argument '$want_arg'"; fi
done
if [ ! -x "$sim_app/FramebindGallery" ]; then fail "sim: no executable in the bundle"; fi

# otool reads each slice of the executable.
for slice in arm64 x86_64; do
  if ! printf '%s\n' "$calls" | command grep -qF "otool|$xcode|0|unset|-arch $slice -l $sim_app/FramebindGallery"; then
    fail "sim: otool did not read the $slice slice ($calls)"
  fi
done

# actool: the simulator platform, the shared catalog, the icon, the minimum, the partial plist.
sargs="$(command cat "$STUB_LOG/actool-args")"
for want_arg in "actool" "--platform" "iphonesimulator" "--minimum-deployment-target" "16.0" "--app-icon" "AppIcon" \
  "--target-device" "iphone" "ipad" "--output-partial-info-plist" "$sim_out/icon-partial.plist" \
  "--compile" "$sim_app" "$fb/apple/Gallery/Assets.xcassets"; do
  if ! printf '%s\n' "$sargs" | command grep -qxF -- "$want_arg"; then fail "sim actool: no argument '$want_arg'"; fi
done
if [ ! -f "$sim_app/Assets.car" ]; then fail "sim: no compiled asset catalog in the bundle"; fi

# The bundle's plist: the iPhone keys with the simulator's two values.
expect_iphone_plist "sim plist" "$sim_app/Info.plist" '["iPhoneSimulator"]' iphonesimulator
expect_lint_after_keys "sim" "$sim_app"
if ! printf '%s\n' "$calls" | command grep -qF "codesign|$xcode|0|unset|--force --sign - $sim_app"; then
  fail "sim: codesign is not ad hoc on the bundle ($calls)"
fi

# The zip: the .app at its root, made by ditto.
if ! printf '%s\n' "$calls" | command grep -qxF "ditto|$xcode|0|unset|-c -k --keepParent --norsrc --noextattr $sim_app $sim_zip"; then
  fail "sim: ditto call is not '-c -k --keepParent --norsrc --noextattr <app> <zip>' ($calls)"
fi
if [ ! -f "$sim_zip" ]; then fail "sim: no zip at target/apple/sim/Framebind Gallery.zip"; fi
listing="$(unzip -Z1 "$sim_zip" 2>/dev/null || true)"
for want_entry in "Framebind Gallery.app/FramebindGallery" "Framebind Gallery.app/Info.plist" \
  "Framebind Gallery.app/Assets.car"; do
  if ! printf '%s\n' "$listing" | command grep -qxF -- "$want_entry"; then fail "sim: the zip lacks '$want_entry'"; fi
done
if printf '%s\n' "$listing" | command grep -qv '^Framebind Gallery.app/'; then fail "sim: an entry outside the .app ($listing)"; fi
if printf '%s\n' "$listing" | command grep -q '\._'; then fail "sim: the zip holds AppleDouble (._) entries ($listing)"; fi
rm -rf "$work/sim-x"
mkdir "$work/sim-x"
unzip -q "$sim_zip" -d "$work/sim-x" 2>/dev/null || fail "sim: the zip does not unzip"
if [ ! -x "$work/sim-x/Framebind Gallery.app/FramebindGallery" ]; then fail "sim: the zipped executable is not executable"; fi

# --release and DEVELOPER_DIR and CARGO_TARGET_DIR.
run sim --release
expect_status "sim release" 0
if [ "$(printf '%s\n' "$calls" | awk -F'|' '$1 == "cargo"' | command grep -c -- "--release")" != 2 ]; then
  fail "sim release: not both cargo calls have --release"
fi
for n in 0 1; do
  if ! command grep -qx -- "-O" "$STUB_LOG/swiftc-args.$n"; then fail "sim release: swiftc $n lacks -O"; fi
done
for archive in "$fb/target/aarch64-apple-ios-sim/release/libframebind_gallery_apple.a" \
  "$fb/target/x86_64-apple-ios/release/libframebind_gallery_apple.a"; do
  if ! command grep -qxF "$archive" "$STUB_LOG"/swiftc-args.*; then fail "sim release: no swiftc has $archive"; fi
done

export DEVELOPER_DIR="$work/OtherXcode"
run sim
expect_status "sim, own DEVELOPER_DIR" 0
while IFS='|' read -r name developer _; do
  if [ "$developer" != "$work/OtherXcode" ]; then fail "sim, set DEVELOPER_DIR: $name saw '$developer'"; fi
done <<<"$calls"
unset DEVELOPER_DIR

export CARGO_TARGET_DIR="$work/elsewhere"
run sim
unset CARGO_TARGET_DIR
expect_status "sim with CARGO_TARGET_DIR" 0
for archive in "$work/elsewhere/aarch64-apple-ios-sim/debug/libframebind_gallery_apple.a" \
  "$work/elsewhere/x86_64-apple-ios/debug/libframebind_gallery_apple.a"; do
  if ! command grep -qxF "$archive" "$STUB_LOG"/swiftc-args.*; then fail "sim with CARGO_TARGET_DIR: no archive $archive"; fi
done
if [ ! -f "$sim_zip" ]; then fail "sim with CARGO_TARGET_DIR: the zip is not under target/apple/sim"; fi
rm -rf "$work/elsewhere"

# The routes keep each other's folders.
export OTOOL_FIXTURE="$fixtures/otool-pass.txt"
run catalyst
export OTOOL_FIXTURE="$ios_otool"
KEEP_TARGET=1 run ipa
expect_status "ipa after catalyst, before sim" 0
export OTOOL_FIXTURE="$sim_otool"
KEEP_TARGET=1 run sim
expect_status "sim after catalyst and ipa" 0
if [ ! -x "$bundle/Contents/MacOS/FramebindGallery" ] || [ ! -f "$ipa_file" ]; then
  fail "sim after catalyst and ipa: their bundle or .ipa is gone"
fi
export OTOOL_FIXTURE="$fixtures/otool-pass.txt"
KEEP_TARGET=1 run catalyst
expect_status "catalyst after sim" 0
if [ ! -f "$sim_zip" ]; then fail "catalyst after sim: the zip is gone"; fi
export OTOOL_FIXTURE="$ios_otool"
KEEP_TARGET=1 run ipa
expect_status "ipa after sim" 0
if [ ! -f "$sim_zip" ]; then fail "ipa after sim: the zip is gone"; fi
export OTOOL_FIXTURE="$sim_otool"

# lipo: both architectures must be in the executable.
for archs in "arm64" "x86_64" "i386"; do
  export LIPO_ARCHS="$archs"
  run sim
  expect_status "sim lipo with $archs only" 1
  expect_err "sim lipo with $archs only" "lipo"
  expect_one_line "sim lipo with $archs only"
  if [ -e "$sim_zip" ]; then fail "sim lipo with $archs only: a zip was made"; fi
done
reset_stubs
export OTOOL_FIXTURE="$sim_otool"
export LIPO_ARCHS="x86_64 arm64"
export LIPO_EXIT=1
run sim
expect_status "sim lipo fails" 2
expect_err "sim lipo fails" "lipo failed (see target/apple/sim/lipo.log)"
expect_one_line "sim lipo fails"
reset_stubs
export OTOOL_FIXTURE="$sim_otool"

# nm: every name the header declares, in each of the two archives.
export NM_FIXTURE="$fixtures/nm-missing-resize.txt"
run sim
expect_status "sim nm without a declared name (arm64)" 1
expect_err "sim nm without a declared name (arm64)" "framebind_host_resize"
expect_one_line "sim nm without a declared name (arm64)"
reset_stubs
export OTOOL_FIXTURE="$sim_otool"
export NM_FIXTURE_X86_64="$fixtures/nm-missing-resize.txt"
run sim
expect_status "sim nm without a declared name (x86_64)" 1
expect_err "sim nm without a declared name (x86_64)" "framebind_host_resize"
expect_one_line "sim nm without a declared name (x86_64)"
if [[ "$calls" == *swiftc* ]]; then fail "sim nm failure: swiftc ran"; fi
reset_stubs
export OTOOL_FIXTURE="$sim_otool"
: >"$work/nm-empty.txt"
export NM_FIXTURE_X86_64="$work/nm-empty.txt" NM_EXIT=0 NM_STDERR=""
run sim
expect_status "sim nm prints nothing (x86_64)" 2
expect_err "sim nm prints nothing (x86_64)" "nm failed (see target/apple/sim/nm-err-x86_64.log)"
expect_one_line "sim nm prints nothing (x86_64)"
reset_stubs
export OTOOL_FIXTURE="$sim_otool"

# otool: platform 7 and minimum 16.0 in each slice.
for wrong in otool-platform-2.txt otool-pass.txt; do
  export OTOOL_FIXTURE="$fixtures/$wrong"
  run sim
  expect_status "sim with $wrong" 1
  expect_err "sim with $wrong" "expected 7"
  expect_one_line "sim with $wrong"
done
export OTOOL_FIXTURE="$sim_otool" OTOOL_FIXTURE_x86_64="$fixtures/otool-platform-2.txt"
run sim
expect_status "sim, x86_64 slice with platform 2" 1
expect_err "sim, x86_64 slice with platform 2" "x86_64"
expect_one_line "sim, x86_64 slice with platform 2"
unset OTOOL_FIXTURE_x86_64
export OTOOL_FIXTURE_arm64="$fixtures/otool-platform-2.txt"
run sim
expect_status "sim, arm64 slice with platform 2" 1
expect_err "sim, arm64 slice with platform 2" "arm64"
expect_one_line "sim, arm64 slice with platform 2"
unset OTOOL_FIXTURE_arm64
export OTOOL_FIXTURE="$fixtures/otool-sim-minos-15.txt"
run sim
expect_status "sim minimum 15.0" 1
expect_err "sim minimum 15.0" "15.0"
expect_one_line "sim minimum 15.0"
if [ -e "$sim_zip" ]; then fail "sim otool failure: a zip was made"; fi
if [[ "$(tools_of)" == *ditto* ]]; then fail "sim otool failure: ditto ran"; fi
reset_stubs
export OTOOL_FIXTURE="$sim_otool"

# A tool that fails: exit 2, one line naming the tool and its log in target/apple/sim.
export CARGO_EXIT=101
run sim
expect_status "sim cargo fails" 2
expect_err "sim cargo fails" "cargo failed (see target/apple/sim/cargo-arm64.log)"
expect_one_line "sim cargo fails"
if [ "$(tools_of)" != "xcrun cargo " ]; then fail "sim cargo fails: later steps ran ('$(tools_of)')"; fi
reset_stubs
export OTOOL_FIXTURE="$sim_otool"

export CARGO_EXIT_X86_64=101
run sim
expect_status "sim cargo fails for x86_64" 2
expect_err "sim cargo fails for x86_64" "cargo failed (see target/apple/sim/cargo-x86_64.log)"
expect_one_line "sim cargo fails for x86_64"
if [[ "$calls" == *swiftc* ]]; then fail "sim x86_64 cargo failure: swiftc ran"; fi
unset CARGO_EXIT_X86_64
reset_stubs
export OTOOL_FIXTURE="$sim_otool"

export SWIFTC_EXIT=1
run sim
expect_status "sim swiftc fails" 2
expect_err "sim swiftc fails" "swiftc failed (see target/apple/sim/swiftc-arm64.log)"
expect_one_line "sim swiftc fails"
reset_stubs
export OTOOL_FIXTURE="$sim_otool"

export ACTOOL_EXIT=1
run sim
expect_status "sim actool fails" 2
expect_err "sim actool fails" "actool failed (see target/apple/sim/actool.log)"
expect_one_line "sim actool fails"
if [[ "$(tools_of)" == *codesign* ]]; then fail "sim actool fails: codesign ran"; fi
reset_stubs
export OTOOL_FIXTURE="$sim_otool"

export ACTOOL_PARTIAL=bad
run sim
expect_status "sim partial plist is not a plist" 2
expect_err "sim partial plist is not a plist" "plistbuddy failed (see target/apple/sim/plistbuddy.log)"
expect_one_line "sim partial plist is not a plist"
reset_stubs
export OTOOL_FIXTURE="$sim_otool"

export PLUTIL_EXIT=1
run sim
expect_status "sim plutil -lint fails" 2
expect_err "sim plutil -lint fails" "plutil failed (see target/apple/sim/plutil.log)"
expect_one_line "sim plutil -lint fails"
if [[ "$(tools_of)" == *codesign* ]]; then fail "sim plutil -lint fails: codesign ran"; fi
reset_stubs
export OTOOL_FIXTURE="$sim_otool"

export CODESIGN_EXIT=1
run sim
expect_status "sim codesign fails" 2
expect_err "sim codesign fails" "codesign failed (see target/apple/sim/codesign.log)"
expect_one_line "sim codesign fails"
reset_stubs
export OTOOL_FIXTURE="$sim_otool"

export DITTO_EXIT=1
run sim
expect_status "sim ditto fails" 2
expect_err "sim ditto fails" "ditto failed (see target/apple/sim/ditto.log)"
expect_one_line "sim ditto fails"
reset_stubs
export OTOOL_FIXTURE="$sim_otool"

mv "$fb/apple/Gallery/Info.plist" "$work/Info.plist.kept"
run sim
mv "$work/Info.plist.kept" "$fb/apple/Gallery/Info.plist"
expect_status "sim without Info.plist" 2
expect_err "sim without Info.plist" "cp failed"
expect_one_line "sim without Info.plist"
printf '%s\n' 'not a plist' >"$fb/apple/Gallery/Info.plist"
run sim
cp "$shared_plist_kept" "$fb/apple/Gallery/Info.plist"
expect_status "sim with a broken Info.plist" 2
expect_err "sim with a broken Info.plist" "plutil failed"
expect_one_line "sim with a broken Info.plist"
if [ -e "$sim_zip" ]; then fail "sim with a broken Info.plist: a zip was made"; fi

run_with_apple_a_file sim
expect_status "sim with target/apple a file" 2
expect_err "sim with target/apple a file" "mkdir"
expect_one_line "sim with target/apple a file"
reset_stubs

# --- A tool that fails: exit 2, one line naming the tool, none of its output ----------------------
export CARGO_EXIT=101
run catalyst
expect_status "cargo fails" 2
expect_err "cargo fails" "cargo"
expect_one_line "cargo fails"
if [ "$(tools_of)" != "xcrun cargo " ]; then fail "cargo fails: later steps ran ('$(tools_of)')"; fi
reset_stubs

export ACTOOL_EXIT=1
run catalyst
expect_status "catalyst actool fails" 2
expect_err "catalyst actool fails" "actool failed (see target/apple/catalyst/actool.log)"
expect_one_line "catalyst actool fails"
if [[ "$(tools_of)" == *codesign* ]]; then fail "catalyst actool fails: codesign ran"; fi
reset_stubs

export ACTOOL_PARTIAL=bad
run catalyst
expect_status "catalyst partial plist is not a plist" 2
expect_err "catalyst partial plist is not a plist" "plistbuddy failed (see target/apple/catalyst/plistbuddy.log)"
expect_one_line "catalyst partial plist is not a plist"
reset_stubs

export SWIFTC_EXIT=1
run catalyst
expect_status "swiftc fails" 2
expect_err "swiftc fails" "swiftc"
expect_one_line "swiftc fails"
reset_stubs

# --- The script's own file operations: one line and exit 2 ---------------------------------------
reset_stubs
run_with_apple_a_file catalyst
expect_status "target/apple is a file" 2
expect_err "target/apple is a file" "mkdir"
expect_one_line "target/apple is a file"
run_with_apple_a_file twin
expect_status "twin with target/apple a file" 2
expect_err "twin with target/apple a file" "mkdir"
expect_one_line "twin with target/apple a file"

mv "$fb/apple/Gallery/Info.plist" "$work/Info.plist.kept"
run catalyst
mv "$work/Info.plist.kept" "$fb/apple/Gallery/Info.plist"
expect_status "no Info.plist" 2
expect_err "no Info.plist" "cp failed"
expect_one_line "no Info.plist"

# --- twin-mac: the SwiftUI twin as a macOS app, with no Rust, no iOSSupport and its own folder -----
reset_stubs
export OTOOL_FIXTURE="$fixtures/otool-macos-pass.txt"
run twin-mac
expect_status "twin-mac" 0
if [[ "$out$err" == *TOOL-OUTPUT-MARKER* ]]; then fail "twin-mac: the script printed a tool's output"; fi
want="xcrun xcrun codesign otool "
if [ "$(tools_of)" != "$want" ]; then fail "twin-mac order: '$(tools_of)', expected '$want'"; fi
while IFS='|' read -r name developer _; do
  if [ "$developer" != "$xcode" ]; then fail "twin-mac, unset DEVELOPER_DIR: $name saw '$developer'"; fi
done <<<"$calls"
mbundle="$fb/target/apple/macos/Framebind SwiftUI Twin.app"
if [ ! -x "$mbundle/Contents/MacOS/FramebindSwiftUITwin" ]; then fail "twin-mac bundle: no executable"; fi
if ! cmp -s "$mbundle/Contents/Info.plist" "$twin/Info-mac.plist"; then fail "twin-mac bundle: Info.plist is not Info-mac.plist"; fi
if [[ "$out" != *"bundle: target/apple/macos/Framebind SwiftUI Twin.app"* ]]; then
  fail "twin-mac: the bundle path is not printed ($out)"
fi
if ! printf '%s\n' "$calls" | command grep -qF "codesign|$xcode|0|unset|--force --sign - $mbundle"; then
  fail "twin-mac: codesign is not ad hoc on the bundle ($calls)"
fi
margs="$(command cat "$STUB_LOG/swiftc-args")"
for want_arg in "swiftc" "-target" "arm64-apple-macos13.0" "-sdk" "$sdk" \
  "-module-name" "FramebindSwiftUITwin" "-parse-as-library" "-warnings-as-errors" \
  "$twin/Sources/TwinApp.swift" "$twin/Sources/HomePage.swift" "$twin/Sources/ListPage.swift" \
  "-o" "$mbundle/Contents/MacOS/FramebindSwiftUITwin"; do
  if ! printf '%s\n' "$margs" | command grep -qxF -- "$want_arg"; then fail "twin-mac swiftc: no argument '$want_arg'"; fi
done
if printf '%s\n' "$margs" | command grep -qx -- "-O"; then fail "twin-mac debug build passed -O"; fi
if [[ "$margs" == *iOSSupport* || "$margs" == *macabi* || "$margs" == *libframebind* || "$margs" == *"-framework"* ]]; then
  fail "twin-mac swiftc: a Catalyst path, an archive or a framework ($margs)"
fi
if [ ! -f "$fb/target/apple/macos/twin/otool.log" ]; then fail "twin-mac: no log in target/apple/macos/twin/"; fi

run twin-mac --release
expect_status "twin-mac release" 0
if ! command grep -qx -- "-O" "$STUB_LOG/swiftc-args"; then fail "twin-mac release: swiftc lacks -O"; fi

export DEVELOPER_DIR="$work/OtherXcode"
run twin-mac
expect_status "twin-mac, own DEVELOPER_DIR" 0
while IFS='|' read -r name developer _; do
  if [ "$developer" != "$work/OtherXcode" ]; then fail "twin-mac, set DEVELOPER_DIR: $name saw '$developer'"; fi
done <<<"$calls"
unset DEVELOPER_DIR

# The routes keep each other's bundles: twin-mac clears only target/apple/macos/.
export OTOOL_FIXTURE="$fixtures/otool-pass.txt"
run twin
KEEP_TARGET=1 run catalyst
mkdir -p "$mbundle/Contents"
: >"$mbundle/Contents/stale"
export OTOOL_FIXTURE="$fixtures/otool-macos-pass.txt"
KEEP_TARGET=1 run twin-mac
expect_status "twin-mac after twin and catalyst" 0
if [ -e "$mbundle/Contents/stale" ]; then fail "twin-mac: a stale file of its own bundle stayed"; fi
if [ ! -x "$tbundle/Contents/MacOS/FramebindSwiftUITwin" ] || [ ! -x "$bundle/Contents/MacOS/FramebindGallery" ]; then
  fail "twin-mac after twin and catalyst: the Catalyst bundles are gone"
fi
export OTOOL_FIXTURE="$fixtures/otool-pass.txt"
KEEP_TARGET=1 run twin
expect_status "twin after twin-mac" 0
if [ ! -x "$mbundle/Contents/MacOS/FramebindSwiftUITwin" ]; then fail "twin after twin-mac: the macOS bundle is gone"; fi
reset_stubs

# The platform is macOS (1) and the minimum is 13.0: a Catalyst or older binary fails.
export OTOOL_FIXTURE="$fixtures/otool-pass.txt"
run twin-mac
expect_status "twin-mac platform 6" 1
expect_err "twin-mac platform 6" "platform"
expect_one_line "twin-mac platform 6"
export OTOOL_FIXTURE="$fixtures/otool-macos-minos-12.txt"
run twin-mac
expect_status "twin-mac minimum 12.0" 1
expect_err "twin-mac minimum 12.0" "12.0"
expect_one_line "twin-mac minimum 12.0"
reset_stubs
export OTOOL_FIXTURE="$fixtures/otool-macos-pass.txt"

export SWIFTC_EXIT=1
run twin-mac
expect_status "twin-mac swiftc fails" 2
expect_err "twin-mac swiftc fails" "swiftc"
expect_one_line "twin-mac swiftc fails"
if [ "$(tools_of)" != "xcrun xcrun " ]; then fail "twin-mac swiftc fails: later steps ran ('$(tools_of)')"; fi
reset_stubs
export OTOOL_FIXTURE="$fixtures/otool-macos-pass.txt"

export CODESIGN_EXIT=1
run twin-mac
expect_status "twin-mac codesign fails" 2
expect_err "twin-mac codesign fails" "codesign"
expect_one_line "twin-mac codesign fails"
reset_stubs
export OTOOL_FIXTURE="$fixtures/otool-macos-pass.txt"

mv "$twin/Info-mac.plist" "$work/Info-mac.plist.kept"
run twin-mac
mv "$work/Info-mac.plist.kept" "$twin/Info-mac.plist"
expect_status "twin-mac without Info-mac.plist" 2
expect_err "twin-mac without Info-mac.plist" "cp failed"
expect_one_line "twin-mac without Info-mac.plist"
reset_stubs

run_with_apple_a_file twin-mac
expect_status "twin-mac with target/apple a file" 2
expect_err "twin-mac with target/apple a file" "mkdir"
expect_one_line "twin-mac with target/apple a file"

if [ "$failures" -ne 0 ]; then
  echo "$failures case(s) failed" >&2
  exit 1
fi
echo "build-apple-test.sh: all cases pass"
