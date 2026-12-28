# shellcheck shell=bash disable=SC2034
# Set-up shared by build-apple-test.sh, build-apple-plugins-test.sh and build-apple-paths-test.sh,
# which source this file: a temporary tree laid out as the repository is, and stub tools.
#
# One stub plays cargo, xcrun, nm, strings, otool, codesign, plutil, zip, ditto and the app. It logs
# each call and answers from the variables set in reset_stubs. plutil, zip and ditto then run the
# real tool, so packages and plists are read for real. The variables that a forge build sets or
# removes are logged by name, never the whole environment.
#
# The fixtures in scripts/fixtures/build-apple/ are trimmed output of real builds, with names added
# for the failing cases; the otool-live-*.txt files are written by hand. nm-pass.txt lists the
# functions of the real header, so a new one fails the passing cases until the fixture has it: build
# the Catalyst archive and copy the `T _framebind_host_*` lines of `nm -gU`, with the object's
# header line.
#
# Variables the caller exported must not reach the cases.
unset CARGO_TARGET_DIR RUSTC_WRAPPER FRAMEBIND_FORGE_PLUGIN CARGO_PROFILE_RELEASE_LTO
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_RUSTFLAGS RUSTC_WORKSPACE_WRAPPER
for name in $(compgen -e); do
  case "$name" in FORGE_* | __FORGE_* | CARGO_TARGET_*_RUSTFLAGS) unset "$name" ;; esac
done

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fixtures="$here/fixtures/build-apple"
work="$(mktemp -d "${TMPDIR:-/tmp}/build-apple-test.XXXXXX")"
# As the script's `cd ... && pwd` prints it (TMPDIR may end in a slash).
work="$(cd "$work" && pwd)"
# Detaches the disk image of the assets cases too. With nothing attached the detach fails quietly.
case_mount="$work/case-sensitive"
trap 'hdiutil detach -quiet "$case_mount" 2>/dev/null || true; rm -rf "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

fb="$work/framebind"
shell="$fb/apple/FramebindHost/Sources/FramebindHost"
ffi="$fb/apple/FramebindHost/Sources/FramebindHostFFI/include"
mkdir -p "$fb/scripts" "$ffi" "$shell/Common" "$shell/iOS" "$shell/macOS" \
  "$fb/apple/Gallery/Gallery" "$fb/apple/Gallery/macOS" "$fb/benchmarks/apple-swiftui/Sources" \
  "$work/bin" "$work/sdk" "$work/iphone-sdk" "$work/sim-sdk"
cp "$here/build-apple.sh" "$fb/scripts/build-apple.sh"
cp "$here/../apple/FramebindHost/Sources/FramebindHostFFI/include/framebind_host.h" "$ffi/"
# The real manifest, so the passing cases read the file the gallery ships.
real_manifest="$here/../apple/Gallery/PrivacyInfo.xcprivacy"
if [ -f "$real_manifest" ]; then cp "$real_manifest" "$fb/apple/Gallery/"; fi
for file in "$shell/Common/HostLog.swift" "$shell/Common/HostSession.swift" \
  "$shell/iOS/HostView.swift" "$shell/iOS/HostSceneDelegate.swift" \
  "$shell/macOS/HostWindow.swift" "$shell/macOS/HostApp.swift" \
  "$fb/apple/Gallery/Gallery/AppDelegate.swift" "$fb/apple/Gallery/Gallery/SceneDelegate.swift" \
  "$fb/apple/Gallery/macOS/AppDelegate.swift"; do
  : >"$file"
done
# As Catalyst has it, device family [2, 6]. The ipa route starts from it.
mkdir -p "$fb/apple/Gallery/Assets.xcassets"
printf '%s\n' '<?xml version="1.0" encoding="UTF-8"?>' \
  '<plist version="1.0"><dict><key>CFBundleName</key><string>Gallery</string><key>CFBundleDisplayName</key><string>Gallery</string><key>CFBundleIdentifier</key><string>dev.framebind.gallery</string><key>CFBundleShortVersionString</key><string>0.1.0</string><key>CFBundleVersion</key><string>7</string><key>UIDeviceFamily</key><array><integer>2</integer><integer>6</integer></array></dict></plist>' \
  >"$fb/apple/Gallery/Info.plist"
printf '%s\n' '<?xml version="1.0" encoding="UTF-8"?>' \
  '<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>dev.framebind.gallery.mac</string><key>CFBundleShortVersionString</key><string>0.1.0</string><key>LSMinimumSystemVersion</key><string>14.0</string></dict></plist>' \
  >"$fb/apple/Gallery/Info-mac.plist"
# The gallery's Apple halves, whose manifests name the frameworks the app links.
mkdir -p "$fb/crates/framebind-gallery-apple"
cp "$here/../crates/framebind-gallery-apple/Cargo.toml" "$fb/crates/framebind-gallery-apple/"
while read -r half; do
  mkdir -p "$fb/plugins/$half/apple"
  cp "$here/../plugins/$half/apple/Cargo.toml" "$fb/plugins/$half/apple/"
done < <(sed -n 's/^framebind-plugin-\([a-z0-9-]*\)-apple .*/\1/p' "$here/../crates/framebind-gallery-apple/Cargo.toml")
live="$fb/plugins/live-update/apple"
mkdir -p "$live/swift/Tests" "$live/extension" "$live/include"
cp "$here/../plugins/live-update/apple/swift/build-live-activity.sh" "$live/swift/"
cp "$here/../plugins/live-update/apple/extension/Info.plist" "$live/extension/"
for file in swift/LiveActivityShim swift/LiveAttributes swift/Tests/ShowTests extension/LiveActivityWidget; do
  : >"$live/$file.swift"
done
twin="$fb/benchmarks/apple-swiftui"
for file in "$twin/Sources/TwinApp.swift" "$twin/Sources/HomePage.swift" \
  "$twin/Sources/ListPage.swift"; do
  : >"$file"
done
# As Catalyst has it, device family [2, 6]. The twin-ipa and twin-sim routes start from it.
printf '%s\n' '<?xml version="1.0" encoding="UTF-8"?>' \
  '<plist version="1.0"><dict><key>CFBundleName</key><string>Framebind SwiftUI Twin</string><key>UIDeviceFamily</key><array><integer>2</integer><integer>6</integer></array></dict></plist>' \
  >"$twin/Info.plist"
printf '%s\n' '<plist version="1.0"><dict><key>twinmac</key><true/></dict></plist>' >"$twin/Info-mac.plist"

# The executable the stub swiftc writes is a copy of the stub, named FramebindGallery, and reaches
# the last case.
stub="$work/bin/stub"
command cat >"$stub" <<'STUB'
#!/usr/bin/env bash
name="$(basename "$0")"
# Writes the text LEAK between two NUL bytes at the end of the file $1, when its name ends in
# LEAK_IN.
leak_into() {
  if [ -n "${LEAK-}" ] && [ -n "${LEAK_IN-}" ] && [[ "$1" == *"$LEAK_IN" ]]; then printf '\0%s\0' "$LEAK" >>"$1"; fi
}
printf '%s|%s\n' "$name" "${SDKROOT-unset}" >>"$STUB_LOG/sdkroots"
printf '%s|%s\n' "$name" "${MACOSX_DEPLOYMENT_TARGET-unset}" >>"$STUB_LOG/macos-targets"
printf '%s|%s|%s|%s|%s\n' "$name" "${DEVELOPER_DIR-unset}" "${CARGO_INCREMENTAL-unset}" \
  "${IPHONEOS_DEPLOYMENT_TARGET-unset}" "$*" >>"$STUB_LOG/calls"
printf '%s|%s|%s|%s|%s|%s|%s|%s|%s\n' "$name" "${RUSTC_WRAPPER-unset}" \
  "${FRAMEBIND_FORGE_PLUGIN-unset}" "${CARGO_PROFILE_RELEASE_LTO-unset}" "${CARGO_TARGET_DIR-unset}" \
  "${FORGE_LTO-unset}" "${__FORGE_LLVM_CODEGEN-unset}" "${FORGE_HOME-unset}" "$*" >>"$STUB_LOG/forge-vars"
stub_target="" prev=""
for arg in "$@"; do
  if [ "$prev" = --target ]; then stub_target="$arg"; fi
  prev="$arg"
done
target_flags="CARGO_TARGET_$(printf '%s' "$stub_target" | tr 'a-z-' 'A-Z_')_RUSTFLAGS"
printf '%s|%s|%s|%s|%s|%s|%s\n' "$name" "${RUSTFLAGS-unset}" "${CARGO_ENCODED_RUSTFLAGS-unset}" \
  "${CARGO_BUILD_RUSTFLAGS-unset}" "${!target_flags-unset}" "${RUSTC_WORKSPACE_WRAPPER-unset}" "$*" \
  >>"$STUB_LOG/rustflags"
case "$name" in
  cargo)
    printf '%s\n' "${FRAMEBIND_LAB_HTTPS_CA-unset}" >>"$STUB_LOG/cargo-lab-ca"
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
    # Cargo's target folder. A relative one is below the folder cargo runs in.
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
      partial="" compile="" actool_call="$*"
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
      # empty: a catalog with no image for the platform (exit 0, no Assets.car, an empty partial
      # plist). nokeys: the catalog but no icon keys.
      if [ "$ACTOOL_PARTIAL" != empty ]; then : >"$compile/Assets.car"; fi
      if [ "$ACTOOL_PARTIAL" != empty ]; then leak_into "$compile/Assets.car"; fi
      if [ "$ACTOOL_PARTIAL" = bad ]; then
        echo "not a plist" >"$partial"
      elif [ "$ACTOOL_PARTIAL" = empty ] || [ "$ACTOOL_PARTIAL" = nokeys ]; then
        printf '%s\n' '<?xml version="1.0" encoding="UTF-8"?>' '<plist version="1.0"><dict/></plist>' >"$partial"
      elif [[ "$actool_call" == *"--platform iphone"* ]]; then
        # For an iPhone and the simulator the real actool writes the name only inside CFBundleIcons.
        printf '%s\n' '<?xml version="1.0" encoding="UTF-8"?>' \
          '<plist version="1.0"><dict><key>CFBundleIcons</key><dict><key>CFBundlePrimaryIcon</key><dict><key>CFBundleIconName</key><string>AppIcon</string></dict></dict></dict></plist>' >"$partial"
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
      # The slices one after the other, so what one of them holds is in the joined file.
      out="${*: -1}"
      shift 2
      : >"$out"
      while [ "$1" != -output ]; do
        command cat "$1" >>"$out"
        shift
      done
      chmod +x "$out"
      exit 0
    fi
    if [ "$1" = otool ]; then
      # The Live Updates plugin's checks: the extension's entry point and stubs, the app's loads.
      slice_var="OTOOL_LOAD_$3"
      fixture="${!slice_var:-$OTOOL_LOAD}"
      if [[ "$*" == *.appex/* ]]; then fixture="$OTOOL_ENTRY"; fi
      if [ "$4" = -Iv ]; then fixture="$OTOOL_STUBS"; fi
      command cat "$fixture"
      exit 0
    fi
    if [[ " $* " == *" -application-extension "* ]]; then
      n=0
      while [ -e "$STUB_LOG/extension-args.$n" ]; do n=$((n + 1)); done
      printf '%s\n' "$@" >"$STUB_LOG/extension-args.$n"
      if [ "$EXTENSION_SWIFTC_EXIT" != 0 ]; then
        echo "TOOL-OUTPUT-MARKER" >&2
        exit "$EXTENSION_SWIFTC_EXIT"
      fi
      while [ "$1" != -o ]; do shift; done
      cp "$STUB_APP" "$2"
      leak_into "$2"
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
    leak_into "$out"
    ;;
  nm)
    if [[ " $* " == *" -u "*.appex/* ]]; then
      command cat "$NM_EXTENSION"
      exit 0
    fi
    # The undefined symbols of an archive or an executable. The x86_64 slice can have its own.
    if [[ " $* " == *" -u "*.a" " ]]; then
      fixture="$NM_ARCHIVE_UNDEFINED"
      if [[ "$*" == *x86_64-apple-ios* ]]; then fixture="${NM_ARCHIVE_UNDEFINED_X86_64:-$NM_ARCHIVE_UNDEFINED}"; fi
      command cat "$fixture"
      echo "TOOL-OUTPUT-MARKER Not an int attribute" >&2
      exit 1
    fi
    if [[ " $* " == *" -u "* ]]; then
      fixture="$NM_UNDEFINED"
      if [[ "$*" == *"-arch x86_64"* ]]; then fixture="${NM_UNDEFINED_X86_64:-$NM_UNDEFINED}"; fi
      if [ "$NM_UNDEFINED_EXIT" != 0 ]; then
        echo "TOOL-OUTPUT-MARKER" >&2
        exit "$NM_UNDEFINED_EXIT"
      fi
      command cat "$fixture"
      exit 0
    fi
    # The x86_64 simulator archive can have a table of its own.
    fixture="$NM_FIXTURE"
    if [[ "$*" == *x86_64-apple-ios* ]]; then fixture="${NM_FIXTURE_X86_64:-$NM_FIXTURE}"; fi
    command cat "$fixture"
    if [ -n "$NM_STDERR" ]; then echo "$NM_STDERR" >&2; fi
    exit "$NM_EXIT"
    ;;
  strings)
    if [ "$STRINGS_EXIT" != 0 ]; then
      echo "TOOL-OUTPUT-MARKER" >&2
      exit "$STRINGS_EXIT"
    fi
    if [[ "$*" == *.appex/* ]]; then command cat "$STRINGS_EXTENSION"; else command cat "$STRINGS_FIXTURE"; fi
    ;;
  openssl)
    if [ "$OPENSSL_EXIT" != 0 ]; then
      echo "TOOL-OUTPUT-MARKER" >&2
      exit "$OPENSSL_EXIT"
    fi
    while [ "$1" != -out ]; do shift; done
    echo der >"$2"
    ;;
  otool)
    # `otool -v -V -s __TEXT <section>` disassembles one section: the fixture's part of that name.
    if [[ " $* " == *" -V -s __TEXT "* ]]; then
      section="$(printf '%s\n' "$@" | command grep '^__text')"
      awk -v want="Contents of (__TEXT,$section) section" '/^Contents of/ { inside = $0 == want } inside' "$CALLS_FIXTURE"
      if [ "$CALLS_EXIT" != 0 ]; then echo "TOOL-OUTPUT-MARKER" >&2; fi
      exit "$CALLS_EXIT"
    fi
    # The widget extension's platform is its route's and its minimum 16.1, unless a case gives it an
    # answer of its own, for one slice or for both.
    if [[ "$*" == *.appex/* ]]; then
      slice_var="OTOOL_EXTENSION_$2"
      fixture="${!slice_var:-${OTOOL_EXTENSION-}}"
      if [ -n "$fixture" ]; then
        command cat "$fixture"
      elif [[ "$*" == */target/apple/sim/* ]]; then
        sed 's/minos 16.0/minos 16.1/' "$STUB_FIXTURES/otool-sim-pass.txt"
      else
        sed 's/minos 16.0/minos 16.1/' "$STUB_FIXTURES/otool-platform-2.txt"
      fi
      exit 0
    fi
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
    # One argument a line, so an identity with spaces reads as one. The real tool names the identity
    # in what it prints, so the stub prints its arguments too.
    printf '%s\n' "$@" >"$STUB_LOG/codesign-args"
    echo "codesign $*"
    codesign_exit="${CODESIGN_EXIT-0}"
    if [[ "${*: -1}" == *.appex ]]; then codesign_exit="${CODESIGN_EXTENSION_EXIT-0}"; fi
    if [ "$codesign_exit" != 0 ]; then
      echo "TOOL-OUTPUT-MARKER" >&2
      echo "${3-}: no identity found" >&2
      exit "$codesign_exit"
    fi
    # macOS adds extended attributes to a real build. ditto turns them into ._ files in a zip unless
    # it is told not to.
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
for tool in cargo xcrun nm strings otool codesign plutil zip ditto openssl; do ln -s stub "$work/bin/$tool"; done
export STUB_FIXTURES="$fixtures" STUB_LOG="$work/log" STUB_APP="$stub" FAKE_SDK="$work/sdk" FAKE_IPHONE_SDK="$work/iphone-sdk" FAKE_SIM_SDK="$work/sim-sdk"
mkdir -p "$STUB_LOG"

# The forge stubs log among the tools' calls, so the order shows. They exit with FORGE_PIN_EXIT and
# FORGE_UNITS_EXIT, and a failing one prints the marker no script output may carry.
mkdir -p "$fb/scripts/forge"
write_pin() { printf 'plugin=backend/librustc_codegen_forge.dylib\ncodegen=%s\n' "$1" >"$fb/scripts/forge/pin.txt"; }
write_pin llvm
: >"$fb/scripts/forge-rustc.sh"
command cat >"$fb/scripts/forge-pin.sh" <<'STUB'
#!/usr/bin/env bash
printf '%s|%s|%s|%s|%s\n' forge-pin "${DEVELOPER_DIR-unset}" - - "$*" >>"$STUB_LOG/calls"
if [ "${FORGE_PIN_EXIT:-0}" != 0 ]; then echo "TOOL-OUTPUT-MARKER" >&2; fi
exit "${FORGE_PIN_EXIT:-0}"
STUB
command cat >"$fb/scripts/forge-units.sh" <<'STUB'
#!/usr/bin/env bash
printf '%s|%s|%s|%s|%s\n' forge-units "${DEVELOPER_DIR-unset}" - - "$*" >>"$STUB_LOG/calls"
if [ "${FORGE_UNITS_EXIT:-0}" != 0 ]; then
  echo "TOOL-OUTPUT-MARKER" >&2
  exit "$FORGE_UNITS_EXIT"
fi
echo "forge-units: 53 units of $4 for $3 $5 on forge; llvm_units: none"
STUB
chmod +x "$fb/scripts/forge-pin.sh" "$fb/scripts/forge-units.sh"
export FORGE_HOME="$work/forge-home"

failures=0
fail() {
  echo "FAIL: $1" >&2
  failures=$((failures + 1))
}

reset_stubs() {
  export CARGO_EXIT=0 SWIFTC_EXIT=0 CODESIGN_EXIT=0 PLUTIL_EXIT=0 ZIP_EXIT=0 DITTO_EXIT=0 ACTOOL_EXIT=0 ACTOOL_PARTIAL=good LIPO_EXIT=0 APP_EXIT=0 APP_HANG=0
  # The real nm prints the whole table, reports Rust's bitcode objects on standard error and exits
  # 1.
  export NM_EXIT=1 NM_STDERR="TOOL-OUTPUT-MARKER Not an int attribute"
  export NM_FIXTURE="$fixtures/nm-pass.txt" OTOOL_FIXTURE="$fixtures/otool-pass.txt"
  export NM_UNDEFINED="$fixtures/nm-undefined-pass.txt" NM_UNDEFINED_EXIT=0 STRINGS_EXIT=0 CALLS_EXIT=0
  export NM_ARCHIVE_UNDEFINED="$fixtures/nm-archive-undefined-pass.txt"
  export STRINGS_FIXTURE="$fixtures/strings-pass.txt" CALLS_FIXTURE="$fixtures/otool-calls-pass.txt"
  export OTOOL_LOAD="$fixtures/otool-live-load-pass.txt" OTOOL_ENTRY="$fixtures/otool-live-entry.txt"
  export OTOOL_STUBS="$fixtures/otool-live-stubs-pass.txt" EXTENSION_SWIFTC_EXIT=0 CODESIGN_EXTENSION_EXIT=0 OPENSSL_EXIT=0
  # The extension calls no required-reason API.
  export NM_EXTENSION="$fixtures/nm-live-extension-pass.txt" STRINGS_EXTENSION="$fixtures/nm-live-extension-pass.txt"
  unset LEAK LEAK_IN OTOOL_LOAD_arm64 OTOOL_LOAD_x86_64 OTOOL_EXTENSION OTOOL_EXTENSION_arm64 OTOOL_EXTENSION_x86_64
  export APP_FIXTURE="$fixtures/check-pass.txt"
  export BUILD_APPLE_TIMEOUT_S=5
  export LIPO_ARCHS="x86_64 arm64" NM_FIXTURE_X86_64="$fixtures/nm-pass.txt"
  unset DEVELOPER_DIR SDKROOT MACOSX_DEPLOYMENT_TARGET OTOOL_FIXTURE_arm64 OTOOL_FIXTURE_x86_64 NM_UNDEFINED_X86_64 NM_ARCHIVE_UNDEFINED_X86_64
}

# Runs the script with the arguments and sets out, err and status.
run() {
  rm -rf "$STUB_LOG"
  if [ -z "${KEEP_TARGET-}" ]; then rm -rf "$fb/target"; fi
  mkdir -p "$STUB_LOG"
  : >"$STUB_LOG/calls"
  : >"$STUB_LOG/sdkroots"
  : >"$STUB_LOG/macos-targets"
  status=0
  (cd "$fb" && PATH="$work/bin:$PATH" bash "$fb/scripts/build-apple.sh" "$@") \
    >"$work/out" 2>"$work/err" || status=$?
  out="$(command cat "$work/out")"
  err="$(command cat "$work/err")"
  # Drops the argument that names the builder's folders, which only build-apple-paths-test.sh reads,
  # in all_calls.
  all_calls="$(command cat "$STUB_LOG/calls")"
  calls="$(printf '%s\n' "$all_calls" | sed -E 's/ --config (build|target\.[a-z0-9_-]+)\.rustflags=\[[^]]*--remap-path-prefix[^]]*\]//')"
  forge_vars="$(command cat "$STUB_LOG/forge-vars" 2>/dev/null || true)"
  rustflags="$(command cat "$STUB_LOG/rustflags" 2>/dev/null || true)"
  sdkroots="$(command cat "$STUB_LOG/sdkroots" 2>/dev/null || true)"
  macos_targets="$(command cat "$STUB_LOG/macos-targets" 2>/dev/null || true)"
}

# Runs the script with target/apple a file, so the route cannot make its folder. No tool is reached.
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

# The value of key $2 of plist $1 as JSON, or as text when $3 is raw. "missing" when absent.
plist_value() { plutil -extract "$2" "${3:-json}" -o - "$1" 2>/dev/null || echo missing; }

expect_plist_key() {
  local got
  got="$(plist_value "$2" "$3" "${5:-json}")"
  if [ "$got" != "$4" ]; then fail "$1: $3 is '$got', expected '$4'"; fi
}

tools_of() { printf '%s\n' "$calls" | awk -F'|' 'NF { print $1 }' | tr '\n' ' '; }

# Relative to the repository's root, as swiftc gets them.
shell_files="${shell#"$fb"/}"
xcode="/Applications/Xcode-beta.app/Contents/Developer"

ios_out="$fb/target/apple/ios"
ios_app="$ios_out/Payload/Framebind Gallery.app"
isdk="$work/iphone-sdk"
ipa_file="$ios_out/Framebind Gallery.ipa"
# The LC_BUILD_VERSION command of a real iPhone build. otool-ios-minos-15.txt has the minimum
# edited.
ios_otool="$fixtures/otool-platform-2.txt"
sim_out="$fb/target/apple/sim"
sim_app="$sim_out/Framebind Gallery.app"
sim_zip="$sim_out/Framebind Gallery.zip"
ssdk="$work/sim-sdk"
# The same command of a real simulator build. otool-sim-minos-15.txt has the minimum edited.
sim_otool="$fixtures/otool-sim-pass.txt"

use_route() {
  reset_stubs
  case "$1" in
    ipa) export OTOOL_FIXTURE="$ios_otool" ;;
    sim) export OTOOL_FIXTURE="$sim_otool" ;;
    mac) export OTOOL_FIXTURE="$fixtures/otool-macos14-pass.txt" ;;
    *) export OTOOL_FIXTURE="$fixtures/otool-pass.txt" ;;
  esac
}
# Prints the path of a copy of fixture $1 with the line $2 added.
with_line() {
  { command cat "$1"; printf '%s\n' "$2"; } >"$work/with-line.txt"
  echo "$work/with-line.txt"
}
# The run failed before the signature, with one line, and packed nothing.
expect_refused() {
  expect_status "$1" "$2"
  expect_one_line "$1"
  if [[ "$(tools_of)" == *codesign* ]]; then fail "$1: codesign ran"; fi
  if [ -e "$ipa_file" ] || [ -e "$sim_zip" ]; then fail "$1: an .ipa or a zip was made"; fi
}

otool_for() {
  case "$1" in
    mac) echo "$fixtures/otool-macos14-pass.txt" ;;
    ipa) echo "$fixtures/otool-platform-2.txt" ;;
    sim) echo "$fixtures/otool-sim-pass.txt" ;;
    *) echo "$fixtures/otool-pass.txt" ;;
  esac
}
assets_in() {
  case "$1" in
    mac) echo "$fb/target/apple/macos/Framebind Gallery.app/Contents/Resources/assets" ;;
    catalyst) echo "$fb/target/apple/catalyst/Framebind Gallery.app/Contents/Resources/assets" ;;
    ipa) echo "$fb/target/apple/ios/Payload/Framebind Gallery.app/assets" ;;
    sim) echo "$fb/target/apple/sim/Framebind Gallery.app/assets" ;;
  esac
}
links_framework() { awk -v want="$2" 'prev == "-framework" && $0 == want { found = 1 } { prev = $0 } END { exit !found }' "$1"; }
has_line() { command grep -qxF -- "$2" "$1" 2>/dev/null; }
