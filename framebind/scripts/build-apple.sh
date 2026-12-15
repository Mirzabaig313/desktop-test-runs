#!/usr/bin/env bash
# Build the gallery as a Mac Catalyst app (the Rust static library, the Swift shell, the app
# bundle under target/apple/catalyst/, and the checks on each), as a native Mac app, as an iPhone
# .ipa, or as a simulator .app in a zip. Run it from any folder; it works in framebind/. Every tool runs with
# DEVELOPER_DIR (the environment's, else Xcode-beta's) and CARGO_INCREMENTAL=0, and none changes
# the machine's selected Xcode.
# Usage: build-apple.sh catalyst [--check] [--release] [--codegen forge|llvm]
#        build-apple.sh mac [--check] [--release] [--codegen forge|llvm]
#        build-apple.sh twin [--release]
#        build-apple.sh twin-mac [--release]
#        build-apple.sh twin-ipa [--release]
#        build-apple.sh twin-sim [--release]
#        build-apple.sh ipa [--release] [--codegen forge|llvm]
#        build-apple.sh sim [--release] [--codegen forge|llvm]
#   --check    runs the bundle's executable with --check under a timeout (BUILD_APPLE_TIMEOUT_S
#              seconds, default 20): the shell exits 0 once the layer accepted the first frame
#              and its present was committed. The run's log is check.log in the route's log
#              folder (target/apple/catalyst/, target/apple/macos/gallery/).
#              MTL_DEBUG_LAYER and other variables reach the app through the environment.
#   --release  builds the Rust library with --release and the Swift shell with -O.
#   --codegen  the codegen of the arm64 Rust libraries for this build. Default: codegen= in
#              scripts/forge/pin.txt (no pin, or a value other than forge or llvm, exits 2; with
#              --codegen the pin's codegen line is not read). The twins build no Rust and take
#              no --codegen.
# With forge, the cargo calls for aarch64-apple-ios-macabi, aarch64-apple-ios,
# aarch64-apple-ios-sim and aarch64-apple-darwin run through the rustc wrapper
# scripts/forge-rustc.sh (spec docs/specs/2026-12-14-forge-codegen.md, section 4.3). Before the
# first of them the script runs scripts/forge-pin.sh check (its output in forge-pin.log in the
# route's log folder; a failure exits 2). Each such call gets RUSTC_WRAPPER,
# FRAMEBIND_FORGE_PLUGIN (FORGE_HOME, else ~/.forge, and the pin's plugin line),
# CARGO_PROFILE_RELEASE_LTO=false and CARGO_TARGET_DIR=framebind/target/forge, whatever the
# caller's, and none of the inherited variables whose names start with FORGE_ or __FORGE_, nor
# RUSTFLAGS, CARGO_ENCODED_RUSTFLAGS, CARGO_BUILD_RUSTFLAGS, CARGO_TARGET_<triple>_RUSTFLAGS or
# RUSTC_WORKSPACE_WRAPPER: they change the code forge writes. No other call sees these variables
# or loses those. After each such call
# that exits 0, scripts/forge-units.sh check reads the units log for that triple and the build's
# profile (its output in forge-units.log, forge-units-ios.log or forge-units-arm64.log; a crate not
# compiled by forge exits 1, a check that cannot run exits 2) and the script prints its line. The
# sim route's x86_64-apple-ios call stays on LLVM, built and read exactly as with llvm. With llvm
# every call, its arguments and its environment are those of a build before forge.
# twin builds the SwiftUI twin (benchmarks/apple-swiftui) the same way, with no Rust library, no
# nm step and no run: swiftc, the bundle target/apple/catalyst/Framebind SwiftUI Twin.app, its
# ad-hoc signature and the platform check. Its logs are in target/apple/catalyst/twin/. Each
# route clears only its own bundle and logs. --release passes -O.
# twin-mac builds the same Swift files as a macOS app (AppKit-backed SwiftUI), the Mac look of the
# twin: swiftc for arm64-apple-macos13.0 against the macOS SDK (no iOSSupport paths), the bundle
# target/apple/macos/Framebind SwiftUI Twin.app (the folder's Info-mac.plist: bundle id
# dev.framebind.swiftuitwin.mac, so it installs beside the Catalyst twin), its ad-hoc signature and
# the platform (1) and minimum version (13.0) check. Its logs are in target/apple/macos/twin/, a
# folder only this route clears. 13.0 is the lowest macOS with NavigationSplitView, Layout and the
# grouped Form style; a macOS 14 target deprecates the one-argument onChange the twin uses, which
# -warnings-as-errors refuses.
# twin-ipa and twin-sim build the same Swift files for an iPhone and for the iOS Simulator, as the
# ipa and sim routes build the gallery, with no Rust, no nm step and no icon (the twin has no asset
# catalog): twin-ipa writes target/apple/twin-ios/Payload/Framebind SwiftUI Twin.app and the .ipa
# target/apple/twin-ios/Framebind SwiftUI Twin.ipa; twin-sim writes target/apple/twin-sim/Framebind
# SwiftUI Twin.app, joined by lipo from its arm64 and x86_64 slices, and the zip
# target/apple/twin-sim/Framebind SwiftUI Twin.zip. The Info.plist is the twin's own with the
# iPhone keys of ios_plist_keys (and for the simulator sim_plist_overrides), then plutil -lint, an
# ad-hoc signature and the platform (2, or 7 for each slice) and minimum version (16.0) check.
# Each clears only its own folder, where its logs are.
# The Rust library is read from cargo's target folder (CARGO_TARGET_DIR, else target/), a forge one
# from target/forge/; the bundle and the logs stay in framebind/target/apple/catalyst/.
# Steps: 1 SDK path, 2 the Rust library for aarch64-apple-ios-macabi, 3 every name the header
# declares is defined in it (nm), 4 swiftc, 5 the bundle and its ad-hoc signature, 6 the
# executable's platform (6) and minimum version (16.0) (otool -l), 7 with --check the run,
# 8 the Rust library for aarch64-apple-ios builds.
# ipa builds the gallery for an iPhone: the iphoneos SDK, the Rust library for aarch64-apple-ios,
# the nm check, swiftc for arm64-apple-ios16.0 (SDKROOT set for that call), the flat bundle
# target/apple/ios/Payload/Framebind Gallery.app (Info.plist is apple/Gallery/Info.plist with the
# iPhone keys of ios_plist_keys set by plutil, then plutil -lint and an ad-hoc signature), the
# platform (2) and minimum version (16.0) check, and the .ipa target/apple/ios/Framebind
# Gallery.ipa (Payload/ at its root). It never runs the app, so it has no --check. PlayCover
# re-signs an imported .ipa; a phone needs a provisioning profile or a re-signing tool. The route
# clears only target/apple/ios/, where its logs are.
# sim builds the gallery for the iOS Simulator, universal: one Rust library and one swiftc call per
# architecture (aarch64-apple-ios-sim with arm64-apple-ios16.0-simulator, x86_64-apple-ios with
# x86_64-apple-ios16.0-simulator, against the iphonesimulator SDK, SDKROOT set for each call), the
# nm check on each archive, lipo -create into one executable (lipo -archs must show both), the
# flat bundle target/apple/sim/Framebind Gallery.app (the ipa route's Info.plist with the two
# simulator values of sim_plist_overrides), the platform (7) and minimum version (16.0) check of
# each slice, and the zip target/apple/sim/Framebind Gallery.zip (ditto --keepParent with no
# resource forks or extended attributes, the .app at its root). It never runs the app (no
# simulator runtime is installed), so it has no --check. The route clears only target/apple/sim/,
# where its logs are.
# mac builds the gallery as a native macOS app (AppKit), Apple silicon only: the macosx SDK, the
# Rust library for aarch64-apple-darwin with MACOSX_DEPLOYMENT_TARGET 14.0, the nm check, swiftc for
# arm64-apple-macos14.0 over the shell's Common/ and macOS/ parts and apple/Gallery/macOS/ (no iOS/
# file), the bundle target/apple/macos/Framebind Gallery.app (apple/Gallery/Info-mac.plist, bundle
# id dev.framebind.gallery.mac, beside the twin-mac bundle), the icon for macOS 14.0, an ad-hoc
# signature, the platform (1) and minimum version (14.0) check, and with --check the run, as the
# catalyst route's. Its logs are in target/apple/macos/gallery/, a folder only this route clears;
# it removes its own bundle and leaves the twin's.
# Every route that makes an app compiles apple/Gallery/Assets.xcassets with actool (the AppIcon
# set) and merges the partial Info.plist it writes into the bundle's before signing; a bundle with
# no Assets.car or no CFBundleIconName fails the route (exit 1).
# Exit codes: 0 every step passed; 1 a check failed (one line names it); 2 a tool failed (one
# line names the tool and the log file in the route's folder under target/apple/); 64 bad
# arguments. The script prints fixed words, file names inside target/apple/ and numbers, never a
# tool's output.
set -euo pipefail

usage() {
  echo "usage: $0 catalyst [--check] [--release] [--codegen forge|llvm] | mac [--check] [--release] [--codegen forge|llvm] | twin [--release] | twin-mac [--release] | twin-ipa [--release] | twin-sim [--release] | ipa [--release] [--codegen forge|llvm] | sim [--release] [--codegen forge|llvm]" >&2
  exit 64
}

check=0
release=0
codegen=""
if [ $# -lt 1 ]; then usage; fi
route="$1"
case "$route" in catalyst | mac | twin | twin-mac | twin-ipa | twin-sim | ipa | sim) ;; *) usage ;; esac
shift
# The twin's routes build no Rust: they read no pin and take no --codegen.
twin_route=0
case "$route" in twin | twin-mac | twin-ipa | twin-sim) twin_route=1 ;; esac
while [ $# -gt 0 ]; do
  case "$1" in
    --check)
      if [ "$check" = 1 ] || { [ "$route" != catalyst ] && [ "$route" != mac ]; }; then usage; fi
      check=1
      ;;
    --release)
      if [ "$release" = 1 ]; then usage; fi
      release=1
      ;;
    --codegen)
      if [ -n "$codegen" ] || [ $# -lt 2 ] || [ "$twin_route" = 1 ]; then usage; fi
      case "$2" in
        forge | llvm) codegen="$2" ;;
        *) usage ;;
      esac
      shift
      ;;
    *) usage ;;
  esac
  shift
done

timeout_s="${BUILD_APPLE_TIMEOUT_S:-20}"
if [[ ! "$timeout_s" =~ ^[0-9]+$ ]]; then usage; fi

framebind_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$framebind_dir"
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode-beta.app/Contents/Developer}"
export CARGO_INCREMENTAL=0

# The value of key $1 in scripts/forge/pin.txt (the first `key=value` line, as forge-pin.sh reads
# it), or nothing.
pin_file="$framebind_dir/scripts/forge/pin.txt"
pin_value() {
  awk -v k="$1" '/^#/ { next } index($0, k "=") == 1 { print substr($0, length(k) + 2); exit }' "$pin_file"
}

setup_failed() {
  echo "error: $1" >&2
  exit 2
}

# The codegen of the arm64 libraries, decided before any tool runs; the twins build no Rust.
forge=0
forge_dir="$framebind_dir/target/forge"
forge_plugin=""
if [ "$twin_route" = 0 ]; then
  # A forge build reads the plugin's path from the pin, so it needs one even with --codegen forge.
  if [ "$codegen" != llvm ] && [ ! -f "$pin_file" ]; then setup_failed "scripts/forge/pin.txt not found"; fi
  if [ -z "$codegen" ]; then
    codegen="$(pin_value codegen)"
    case "$codegen" in
      forge | llvm) ;;
      *) setup_failed "scripts/forge/pin.txt: codegen is neither forge nor llvm" ;;
    esac
  fi
  if [ "$codegen" = forge ]; then
    plugin_rel="$(pin_value plugin)"
    if [ -z "$plugin_rel" ]; then setup_failed "scripts/forge/pin.txt has no plugin line"; fi
    # The home forge-pin.sh check reads, so the plugin it checks is the one the wrapper loads.
    forge_plugin="${FORGE_HOME:-$HOME/.forge}/$plugin_rel"
    forge=1
  fi
fi

shell_dir="apple/FramebindHost/Sources/FramebindHost"
ffi_dir="$framebind_dir/apple/FramebindHost/Sources/FramebindHostFFI/include"
header="$ffi_dir/framebind_host.h"
# The bundle and the logs stay in framebind/target/apple/ whatever CARGO_TARGET_DIR is.
rel_out="target/apple/catalyst"
out_dir="${framebind_dir:?}/$rel_out"
bundle="$out_dir/Framebind Gallery.app"
executable="$bundle/Contents/MacOS/FramebindGallery"
profile="debug"
# The minimum version check_build_version expects: Swift's and the Rust library's 16.0 on iOS.
expected_minos=16.0
optimise=()
if [ "$release" = 1 ]; then
  profile="release"
  optimise=(-O)
fi

# The keys an Xcode build writes into an iPhone app's Info.plist, as key|JSON value. The ipa
# route sets each on a copy of the shared apple/Gallery/Info.plist (Catalyst's, device family
# [2, 6]); every other key stays as it is.
ios_plist_keys=(
  'UIDeviceFamily|[1, 2]'
  'MinimumOSVersion|"16.0"'
  'CFBundleSupportedPlatforms|["iPhoneOS"]'
  'DTPlatformName|"iphoneos"'
  'LSRequiresIPhoneOS|true'
  'UIRequiredDeviceCapabilities|["arm64"]'
  'UILaunchScreen|{}'
  'UISupportedInterfaceOrientations|["UIInterfaceOrientationPortrait", "UIInterfaceOrientationLandscapeLeft", "UIInterfaceOrientationLandscapeRight"]'
  'UISupportedInterfaceOrientations~ipad|["UIInterfaceOrientationPortrait", "UIInterfaceOrientationPortraitUpsideDown", "UIInterfaceOrientationLandscapeLeft", "UIInterfaceOrientationLandscapeRight"]'
)
# The values the simulator build sets in place of the list's for the same keys.
sim_plist_overrides=(
  'CFBundleSupportedPlatforms|["iPhoneSimulator"]'
  'DTPlatformName|"iphonesimulator"'
)

# The tool's output goes to a log file; the script names the tool and the file. A label such as
# cargo-ios names the tool before the dash and the log after it.
tool_failed() {
  echo "error: ${1%%-*} failed (see $rel_out/$1.log)" >&2
  exit 2
}

check_failed() {
  echo "check failed: $1" >&2
  exit 1
}

run_tool() {
  local label="$1"
  shift
  "$@" >"$out_dir/$label.log" 2>&1 || tool_failed "$label"
}

# Succeeds when the cargo call for target $1 runs on forge: an arm64 library of a forge build. The
# Intel simulator slice stays on LLVM.
on_forge() {
  [ "$forge" = 1 ] || return 1
  case "$1" in
    aarch64-apple-ios | aarch64-apple-ios-sim | aarch64-apple-ios-macabi | aarch64-apple-darwin) return 0 ;;
    *) return 1 ;;
  esac
}

# Proves the installed forge plugin is the pinned one, once a build, before the first forge cargo
# call; its output goes to forge-pin.log.
forge_pin_checked=0
check_forge_pin() {
  if [ "$forge_pin_checked" = 1 ]; then return; fi
  if ! "$framebind_dir/scripts/forge-pin.sh" check >"$out_dir/forge-pin.log" 2>&1; then
    echo "error: forge-pin.sh check failed (see $rel_out/forge-pin.log)" >&2
    exit 2
  fi
  forge_pin_checked=1
  echo "ok forge-pin"
}

# After a forge cargo call that exited 0: every crate linked into the library for target $1 has a
# forge line of this build's profile in the units log (forge-units.sh, spec section 4.1). The
# output goes to forge-units$2.log; on a pass the script prints the check's one line, which names
# the count and the llvm_units in the library.
check_forge_units() {
  local log="forge-units$2" status=0
  "$framebind_dir/scripts/forge-units.sh" check "$forge_dir/framebind-forge-units.log" "$1" \
    framebind-gallery-apple "$profile" >"$out_dir/$log.log" 2>&1 || status=$?
  case "$status" in
    0) tail -n 1 "$out_dir/$log.log" ;;
    1) check_failed "a crate of the library was not compiled by forge (see $rel_out/$log.log)" ;;
    *)
      echo "error: forge-units.sh failed (see $rel_out/$log.log)" >&2
      exit 2
      ;;
  esac
}

# A forge cargo call: the arguments are the target, the tool's log label and cargo's flags. It
# runs with the wrapper's variables, LTO off (forge refuses -C lto for a staticlib) and the forge
# target folder, through env so no other call sees them, and without the inherited FORGE_* and
# __FORGE_* variables, rustflags (RUSTFLAGS, CARGO_ENCODED_RUSTFLAGS, CARGO_BUILD_RUSTFLAGS, every
# CARGO_TARGET_<triple>_RUSTFLAGS) and RUSTC_WORKSPACE_WRAPPER, whose values change the code forge
# writes with no error, as the Gradle task removes them. The LLVM calls keep them.
forge_cargo_build() {
  local target="$1" label="$2" deployment=IPHONEOS_DEPLOYMENT_TARGET=16.0 name
  shift 2
  if [ "$target" = aarch64-apple-darwin ]; then deployment=MACOSX_DEPLOYMENT_TARGET=14.0; fi
  check_forge_pin
  local drop=()
  for name in $(compgen -e); do
    case "$name" in
      FORGE_* | __FORGE_* | RUSTFLAGS | CARGO_ENCODED_RUSTFLAGS | CARGO_BUILD_RUSTFLAGS | \
        CARGO_TARGET_*_RUSTFLAGS | RUSTC_WORKSPACE_WRAPPER) drop+=(-u "$name") ;;
    esac
  done
  run_tool "$label" env ${drop[@]+"${drop[@]}"} "RUSTC_WRAPPER=$framebind_dir/scripts/forge-rustc.sh" \
    "FRAMEBIND_FORGE_PLUGIN=$forge_plugin" CARGO_PROFILE_RELEASE_LTO=false \
    "CARGO_TARGET_DIR=$forge_dir" "$deployment" \
    cargo build -p framebind-gallery-apple --target "$target" "$@"
  check_forge_units "$target" "${label#cargo}"
}

# The Rust library is a static archive of Mach-O objects; its minimum version comes from this:
# macOS 14.0 for the darwin target, iOS 16.0 for every other.
cargo_build() {
  local target="$1"
  local flags=()
  if [ "$release" = 1 ]; then flags+=(--release); fi
  if on_forge "$target"; then
    forge_cargo_build "$target" "$2" ${flags[@]+"${flags[@]}"}
    return
  fi
  if [ "$target" = aarch64-apple-darwin ]; then
    MACOSX_DEPLOYMENT_TARGET=14.0 run_tool "$2" cargo build -p framebind-gallery-apple \
      --target "$target" ${flags[@]+"${flags[@]}"}
  else
    IPHONEOS_DEPLOYMENT_TARGET=16.0 run_tool "$2" cargo build -p framebind-gallery-apple \
      --target "$target" ${flags[@]+"${flags[@]}"}
  fi
}

# Mac Catalyst is platform 6, an iPhone is platform 2, the iOS Simulator is platform 7 and macOS is
# platform 1; the minimum is expected_minos. The arguments are the executable, the platform and,
# for a universal executable, the slice (architecture) to read.
check_build_version() {
  local arch_flags=()
  if [ -n "${3:-}" ]; then arch_flags=(-arch "$3"); fi
  run_tool otool otool ${arch_flags[@]+"${arch_flags[@]}"} -l "$1"
  local build_version platform minos
  build_version="$(awk '
    /cmd LC_BUILD_VERSION/ { inside = 1; next }
    inside && $1 == "platform" { platform = $2 }
    inside && $1 == "minos" { minos = $2; inside = 0 }
    END { print platform, minos }
  ' "$out_dir/otool.log")"
  platform="${build_version% *}"
  minos="${build_version#* }"
  if [ "$platform" != "$2" ]; then check_failed "otool: platform is '$platform', expected $2${3:+ ($3 slice)}"; fi
  if [ "$minos" != "$expected_minos" ]; then check_failed "otool: minimum is '$minos', expected $expected_minos${3:+ ($3 slice)}"; fi
}

# Sets archive to where cargo wrote the gallery's library for the target: target/forge for a forge
# call, else CARGO_TARGET_DIR, a relative one against this folder, where cargo runs.
find_archive() {
  local target_dir="${CARGO_TARGET_DIR:-target}"
  if on_forge "$1"; then target_dir="$forge_dir"; fi
  case "$target_dir" in
    /*) ;;
    *) target_dir="$framebind_dir/$target_dir" ;;
  esac
  archive="$target_dir/$1/$profile/libframebind_gallery_apple.a"
  if [ ! -f "$archive" ]; then check_failed "cargo made no $profile archive"; fi
}

# Each function the header declares is defined in the archive (the first argument). The logs are
# nm$2.log and nm-err$2.log, so a route that checks two archives keeps both.
check_nm() {
  local names name
  names="$(awk '
    /^[a-z][a-z0-9_ ]* \**framebind_host_[a-z_]+\(/ {
      match($0, /framebind_host_[a-z_]+\(/)
      print substr($0, RSTART, RLENGTH - 1)
    }
  ' "$header")"
  if [ -z "$names" ]; then check_failed "the header declares no framebind_host_ function"; fi
  # Xcode's nm cannot read the LLVM bitcode objects Rust's std brings into the archive, reports
  # them on standard error and exits 1, with the rest of the table complete. So its status is not
  # the check: a table with no defined text symbol (` T `) is a tool failure, and a missing name
  # fails below. The table also holds mangled names that contain these words, so a name must be
  # the whole third field.
  nm -gU "$1" >"$out_dir/nm${2:-}.log" 2>"$out_dir/nm-err${2:-}.log" || true
  if ! awk '$2 == "T" { found = 1 } END { exit !found }' "$out_dir/nm${2:-}.log"; then tool_failed "nm-err${2:-}"; fi
  for name in $names; do
    if ! awk -v symbol="_$name" '$3 == symbol { found = 1 } END { exit !found }' "$out_dir/nm${2:-}.log"; then
      check_failed "nm: $name is not defined in the archive"
    fi
  done
}

# Empties and makes the folder of a route ($1, relative to framebind/; the other arguments are more
# paths to remove) and sets rel_out and out_dir to it. The catalyst route does not use it: its
# folder also holds the twin's, so it removes only its own bundle and logs.
clear_route_folder() {
  rel_out="${1:?}"
  shift
  # rm -rf below removes exactly these paths; an empty framebind_dir stops the script, not the rm.
  out_dir="${framebind_dir:?}/$rel_out"
  if ! { rm -rf "$out_dir" "$@" && mkdir -p "$out_dir"; } 2>/dev/null; then
    echo "error: mkdir failed ($rel_out)" >&2
    exit 2
  fi
}

# The frameworks the gallery links: UIKit's for the iPhone family and Catalyst; the mac route sets
# AppKit's, with CoreText, which the font discovery calls.
link_frameworks=(Metal QuartzCore UIKit Foundation)

# Compiles the gallery's Swift files and the Rust archive into the executable $5 with swiftc. The
# arguments are the tool's log label, the target, the SDK, the archive and the output; the rest go
# to swiftc before the module's own flags. A caller that needs SDKROOT sets it in front of the call.
compile_gallery() {
  local label="$1" target="$2" sdk_path="$3" gallery_archive="$4" output="$5" framework
  shift 5
  local framework_flags=()
  for framework in "${link_frameworks[@]}"; do framework_flags+=(-framework "$framework"); done
  run_tool "$label" xcrun swiftc -target "$target" -sdk "$sdk_path" "$@" -I "$ffi_dir" \
    -module-name Gallery -parse-as-library -warnings-as-errors ${optimise[@]+"${optimise[@]}"} \
    "${swift_files[@]}" "$gallery_archive" "${framework_flags[@]}" -lobjc \
    -o "$output"
}

# Sets swift_files: the Swift shell's Common/ part and its platform part ($1: iOS, the default, or
# macOS), then the gallery's own files ($2: apple/Gallery/Gallery, the default, or
# apple/Gallery/macOS), in one module, Gallery (the name Info.plist's scene delegate class carries).
collect_gallery_swift_files() {
  local part="${1:-iOS}" gallery_dir="${2:-apple/Gallery/Gallery}" file
  swift_files=()
  for file in "$framebind_dir/$shell_dir"/Common/*.swift "$framebind_dir/$shell_dir/$part"/*.swift \
    "$framebind_dir/$gallery_dir"/*.swift; do
    if [ -f "$file" ]; then swift_files+=("$file"); fi
  done
  if [ ${#swift_files[@]} -eq 0 ]; then check_failed "no Swift files"; fi
}

# The iPhone app: the flat bundle Payload/Framebind Gallery.app and the .ipa that holds it. The
# route clears its own folder and logs, not the Catalyst route's. It sets the script's output
# variables; the script exits right after it.
build_ipa() {
  clear_route_folder target/apple/ios
  local app="$out_dir/Payload/Framebind Gallery.app"
  executable="$app/FramebindGallery"
  sdk="$(xcrun --sdk iphoneos --show-sdk-path 2>"$out_dir/xcrun.log")" || tool_failed xcrun
  echo "ok sdk"
  cargo_build aarch64-apple-ios cargo
  find_archive aarch64-apple-ios
  echo "ok cargo"
  check_nm "$archive"
  echo "ok nm"
  collect_gallery_swift_files
  run_tool mkdir mkdir -p "$app"
  # Without SDKROOT the link step uses the macOS sysroot and clang warns about it.
  SDKROOT="$sdk" compile_gallery swiftc arm64-apple-ios16.0 "$sdk" "$archive" "$executable"
  echo "ok swiftc"
  write_iphone_plist "$app" iphoneos apple/Gallery/Info.plist icon
  run_tool codesign codesign --force --sign - "$app"
  echo "ok codesign"
  check_build_version "$executable" 2
  echo "ok otool"
  cd "$out_dir"
  run_tool zip zip -qr -X "Framebind Gallery.ipa" Payload
  echo "ok zip"
  echo "ipa: $rel_out/Framebind Gallery.ipa"
}

# The minimum version actool compiles the icon for: the iPhone family's and Catalyst's 16.0; the
# mac route sets macOS's 14.0.
icon_minimum=16.0

# The app icon. actool compiles the shared asset catalog into $1 (the folder the platform keeps
# its resources in; the other arguments are actool's platform ones), and the partial Info.plist it
# writes, which holds the icon's keys, is merged into the bundle's plist $2 before signing. actool
# exits 0 when the catalog holds no image for the platform, writing no Assets.car and no keys, so
# the route checks both after the merge.
add_icon() {
  local resources="$1" plist="$2"
  shift 2
  run_tool actool xcrun actool --output-format human-readable-text --notices --warnings --errors \
    "$@" --minimum-deployment-target "$icon_minimum" --app-icon AppIcon \
    --output-partial-info-plist "$out_dir/icon-partial.plist" --compile "$resources" \
    "$framebind_dir/apple/Gallery/Assets.xcassets"
  run_tool plistbuddy /usr/libexec/PlistBuddy -c "Merge \"$out_dir/icon-partial.plist\"" "$plist"
  if [ ! -f "$resources/Assets.car" ]; then check_failed "actool wrote no Assets.car (see $rel_out/actool.log)"; fi
  if ! /usr/libexec/PlistBuddy -c 'Print :CFBundleIconName' "$plist" >/dev/null 2>&1; then
    check_failed "the bundle's Info.plist has no CFBundleIconName (see $rel_out/actool.log)"
  fi
  echo "ok icon"
}

# The Info.plist of an iPhone-family bundle ($1): the plist $3 (relative to framebind/) with the
# keys of ios_plist_keys set (with the values of sim_plist_overrides for the simulator), the icon
# when $4 is icon, and a plutil -lint. $2 is the platform, iphoneos or iphonesimulator.
write_iphone_plist() {
  local app="$1" platform="$2" source="$3" entry override json
  run_tool cp cp "$framebind_dir/$source" "$app/Info.plist"
  for entry in "${ios_plist_keys[@]}"; do
    json="${entry#*|}"
    if [ "$platform" = iphonesimulator ]; then
      for override in "${sim_plist_overrides[@]}"; do
        if [ "${override%%|*}" = "${entry%%|*}" ]; then json="${override#*|}"; fi
      done
    fi
    run_tool plutil plutil -replace "${entry%%|*}" -json "$json" "$app/Info.plist"
  done
  if [ "${4:-}" = icon ]; then
    add_icon "$app" "$app/Info.plist" --platform "$platform" --target-device iphone --target-device ipad
  fi
  run_tool plutil plutil -lint "$app/Info.plist"
  echo "ok plist"
}

# Joins the simulator slices $1-arm64 and $1-x86_64 into the executable with lipo, removes them, and
# checks that lipo -archs shows both.
join_slices() {
  local archs slice
  run_tool lipo xcrun lipo -create "$1-arm64" "$1-x86_64" -output "$executable"
  rm -f "$1-arm64" "$1-x86_64"
  run_tool lipo-archs xcrun lipo -archs "$executable"
  archs="$(<"$out_dir/lipo-archs.log")"
  for slice in arm64 x86_64; do
    case " $archs " in
      *" $slice "*) ;;
      *) check_failed "lipo: the executable lacks $slice" ;;
    esac
  done
  echo "ok lipo"
}

# The simulator app: both slices of the Rust library and the Swift shell, joined by lipo into the
# flat bundle target/apple/sim/Framebind Gallery.app, and the zip that holds it. The route clears
# its own folder and logs only. It sets the script's output variables; the script exits right
# after it.
build_sim() {
  clear_route_folder target/apple/sim
  local app="$out_dir/Framebind Gallery.app"
  executable="$app/FramebindGallery"
  sdk="$(xcrun --sdk iphonesimulator --show-sdk-path 2>"$out_dir/xcrun.log")" || tool_failed xcrun
  echo "ok sdk"
  local arm_archive x86_archive
  cargo_build aarch64-apple-ios-sim cargo-arm64
  find_archive aarch64-apple-ios-sim
  arm_archive="$archive"
  cargo_build x86_64-apple-ios cargo-x86_64
  find_archive x86_64-apple-ios
  x86_archive="$archive"
  echo "ok cargo"
  check_nm "$arm_archive" -arm64
  check_nm "$x86_archive" -x86_64
  echo "ok nm"
  collect_gallery_swift_files
  run_tool mkdir mkdir -p "$app"
  local slice
  for slice in arm64 x86_64; do
    local slice_archive="$arm_archive"
    if [ "$slice" = x86_64 ]; then slice_archive="$x86_archive"; fi
    # SDKROOT for this call only, as in the ipa route.
    SDKROOT="$sdk" compile_gallery "swiftc-$slice" "$slice-apple-ios16.0-simulator" "$sdk" \
      "$slice_archive" "$out_dir/FramebindGallery-$slice"
  done
  echo "ok swiftc"
  join_slices "$out_dir/FramebindGallery"
  write_iphone_plist "$app" iphonesimulator apple/Gallery/Info.plist icon
  run_tool codesign codesign --force --sign - "$app"
  echo "ok codesign"
  check_build_version "$executable" 7 arm64
  check_build_version "$executable" 7 x86_64
  echo "ok otool"
  # --norsrc and --noextattr keep ditto from adding ._ files for the extended attributes macOS puts
  # on every file; they would sit inside the signed .app.
  run_tool ditto ditto -c -k --keepParent --norsrc --noextattr "$app" "$out_dir/Framebind Gallery.zip"
  echo "ok zip"
  echo "sim: $rel_out/Framebind Gallery.zip"
}

twin_dir="benchmarks/apple-swiftui"

# Sets swift_files: the twin's Swift files, all in one module.
collect_twin_swift_files() {
  local file
  swift_files=()
  for file in "$framebind_dir/$twin_dir"/Sources/*.swift; do
    if [ -f "$file" ]; then swift_files+=("$file"); fi
  done
  if [ ${#swift_files[@]} -eq 0 ]; then check_failed "no Swift files"; fi
}

# Compiles the twin's Swift files into the executable $4 with swiftc, as the module
# FramebindSwiftUITwin. The arguments are the tool's log label, the target, the SDK and the output;
# the rest go to swiftc before the module's own flags. A caller that needs SDKROOT sets it in front
# of the call.
compile_twin() {
  local label="$1" target="$2" sdk_path="$3" output="$4"
  shift 4
  run_tool "$label" xcrun swiftc -target "$target" -sdk "$sdk_path" "$@" \
    -module-name FramebindSwiftUITwin -parse-as-library -warnings-as-errors \
    ${optimise[@]+"${optimise[@]}"} "${swift_files[@]}" -o "$output"
}

# The SwiftUI twin: its Swift files in one module, FramebindSwiftUITwin, and nothing from Rust.
# The logs go to a folder of their own inside the gallery's, so neither route clears the other's.
# It sets the script's output variables for the twin; the script exits right after it.
build_twin() {
  bundle="$framebind_dir/target/apple/catalyst/Framebind SwiftUI Twin.app"
  executable="$bundle/Contents/MacOS/FramebindSwiftUITwin"
  clear_route_folder "$rel_out/twin" "$bundle"
  sdk="$(xcrun --sdk macosx --show-sdk-path 2>"$out_dir/xcrun.log")" || tool_failed xcrun
  echo "ok sdk"
  collect_twin_swift_files
  local ios_support="$sdk/System/iOSSupport"
  run_tool mkdir mkdir -p "$bundle/Contents/MacOS"
  compile_twin swiftc arm64-apple-ios16.0-macabi "$sdk" "$executable" \
    -Fsystem "$ios_support/System/Library/Frameworks" \
    -I "$ios_support/usr/lib/swift" -L "$ios_support/usr/lib/swift"
  echo "ok swiftc"
  run_tool cp cp "$framebind_dir/$twin_dir/Info.plist" "$bundle/Contents/Info.plist"
  run_tool codesign codesign --force --sign - "$bundle"
  echo "ok codesign"
  check_build_version "$executable" 6
  echo "ok otool"
  echo "bundle: target/apple/catalyst/Framebind SwiftUI Twin.app"
}

# The twin as a macOS app. It has its own folder, target/apple/macos/, which holds the bundle and the
# logs in twin/, so neither Catalyst route clears it. It sets the script's output variables for the
# twin; the script exits right after it.
build_twin_mac() {
  bundle="$framebind_dir/target/apple/macos/Framebind SwiftUI Twin.app"
  executable="$bundle/Contents/MacOS/FramebindSwiftUITwin"
  clear_route_folder target/apple/macos/twin "$bundle"
  sdk="$(xcrun --sdk macosx --show-sdk-path 2>"$out_dir/xcrun.log")" || tool_failed xcrun
  echo "ok sdk"
  collect_twin_swift_files
  run_tool mkdir mkdir -p "$bundle/Contents/MacOS"
  compile_twin swiftc arm64-apple-macos13.0 "$sdk" "$executable"
  echo "ok swiftc"
  run_tool cp cp "$framebind_dir/$twin_dir/Info-mac.plist" "$bundle/Contents/Info.plist"
  run_tool codesign codesign --force --sign - "$bundle"
  echo "ok codesign"
  expected_minos=13.0
  check_build_version "$executable" 1
  echo "ok otool"
  echo "bundle: target/apple/macos/Framebind SwiftUI Twin.app"
}

# The twin for an iPhone: the flat bundle Payload/Framebind SwiftUI Twin.app and the .ipa that holds
# it, in target/apple/twin-ios/, a folder only this route clears. No icon: the twin has no asset
# catalog. It sets the script's output variables; the script exits right after it.
build_twin_ipa() {
  clear_route_folder target/apple/twin-ios
  local app="$out_dir/Payload/Framebind SwiftUI Twin.app"
  executable="$app/FramebindSwiftUITwin"
  sdk="$(xcrun --sdk iphoneos --show-sdk-path 2>"$out_dir/xcrun.log")" || tool_failed xcrun
  echo "ok sdk"
  collect_twin_swift_files
  run_tool mkdir mkdir -p "$app"
  # SDKROOT for this call only, as in the ipa route.
  SDKROOT="$sdk" compile_twin swiftc arm64-apple-ios16.0 "$sdk" "$executable"
  echo "ok swiftc"
  write_iphone_plist "$app" iphoneos "$twin_dir/Info.plist"
  run_tool codesign codesign --force --sign - "$app"
  echo "ok codesign"
  check_build_version "$executable" 2
  echo "ok otool"
  cd "$out_dir"
  run_tool zip zip -qr -X "Framebind SwiftUI Twin.ipa" Payload
  echo "ok zip"
  echo "ipa: $rel_out/Framebind SwiftUI Twin.ipa"
}

# The twin for the iOS Simulator, universal: one swiftc call per architecture, joined by lipo into
# the flat bundle target/apple/twin-sim/Framebind SwiftUI Twin.app, and the zip that holds it, in a
# folder only this route clears. No icon. It sets the script's output variables; the script exits
# right after it.
build_twin_sim() {
  clear_route_folder target/apple/twin-sim
  local app="$out_dir/Framebind SwiftUI Twin.app" slice
  executable="$app/FramebindSwiftUITwin"
  sdk="$(xcrun --sdk iphonesimulator --show-sdk-path 2>"$out_dir/xcrun.log")" || tool_failed xcrun
  echo "ok sdk"
  collect_twin_swift_files
  run_tool mkdir mkdir -p "$app"
  for slice in arm64 x86_64; do
    SDKROOT="$sdk" compile_twin "swiftc-$slice" "$slice-apple-ios16.0-simulator" "$sdk" \
      "$out_dir/FramebindSwiftUITwin-$slice"
  done
  echo "ok swiftc"
  join_slices "$out_dir/FramebindSwiftUITwin"
  write_iphone_plist "$app" iphonesimulator "$twin_dir/Info.plist"
  run_tool codesign codesign --force --sign - "$app"
  echo "ok codesign"
  check_build_version "$executable" 7 arm64
  check_build_version "$executable" 7 x86_64
  echo "ok otool"
  # As in the sim route: no ._ files for the extended attributes inside the signed .app.
  run_tool ditto ditto -c -k --keepParent --norsrc --noextattr "$app" "$out_dir/Framebind SwiftUI Twin.zip"
  echo "ok zip"
  echo "sim: $rel_out/Framebind SwiftUI Twin.zip"
}

# The check run of an app route: the executable with --check under the timeout, its exit status,
# and the log lines fonts= and metal=apple<n>, which it prints. The log is check.log in the route's
# folder. macOS has no timeout command, so the script waits and kills.
run_check() {
  local log="$out_dir/check.log" pid ticks tick run_status fonts_line metal_line
  "$executable" --check >"$log" 2>&1 </dev/null &
  pid=$!
  ticks=$((timeout_s * 10))
  tick=0
  while [ "$tick" -lt "$ticks" ] && kill -0 "$pid" 2>/dev/null; do
    sleep 0.1
    tick=$((tick + 1))
  done
  if kill -0 "$pid" 2>/dev/null; then
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
    check_failed "the run did not end in $timeout_s s"
  fi
  run_status=0
  wait "$pid" || run_status=$?
  if [ "$run_status" != 0 ]; then check_failed "the run exited $run_status (see $rel_out/check.log)"; fi
  fonts_line="$(command grep -Eo 'fonts=[0-9]+' "$log" | head -n 1 || true)"
  metal_line="$(command grep -Eo 'metal=apple[0-9]+' "$log" | head -n 1 || true)"
  if [ -z "$fonts_line" ]; then check_failed "the run logged no fonts= line (see $rel_out/check.log)"; fi
  if [ -z "$metal_line" ]; then check_failed "the run logged no metal=apple line (see $rel_out/check.log)"; fi
  echo "$fonts_line"
  echo "$metal_line"
  echo "ok check"
}

# The gallery as a native Mac app: its own log folder, target/apple/macos/gallery/, and its bundle
# beside the twin's in target/apple/macos/; it clears those two only. It sets the script's output
# variables; the script exits right after it.
build_mac() {
  bundle="$framebind_dir/target/apple/macos/Framebind Gallery.app"
  executable="$bundle/Contents/MacOS/FramebindGallery"
  clear_route_folder target/apple/macos/gallery "$bundle"
  sdk="$(xcrun --sdk macosx --show-sdk-path 2>"$out_dir/xcrun.log")" || tool_failed xcrun
  echo "ok sdk"
  cargo_build aarch64-apple-darwin cargo
  find_archive aarch64-apple-darwin
  echo "ok cargo"
  check_nm "$archive"
  echo "ok nm"
  collect_gallery_swift_files macOS apple/Gallery/macOS
  run_tool mkdir mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
  link_frameworks=(Metal QuartzCore AppKit Foundation CoreText)
  compile_gallery swiftc arm64-apple-macos14.0 "$sdk" "$archive" "$executable"
  echo "ok swiftc"
  run_tool cp cp "$framebind_dir/apple/Gallery/Info-mac.plist" "$bundle/Contents/Info.plist"
  icon_minimum=14.0
  add_icon "$bundle/Contents/Resources" "$bundle/Contents/Info.plist" --platform macosx --target-device mac
  run_tool codesign codesign --force --sign - "$bundle"
  echo "ok codesign"
  expected_minos=14.0
  check_build_version "$executable" 1
  echo "ok otool"
  if [ "$check" = 1 ]; then run_check; fi
  echo "bundle: target/apple/macos/Framebind Gallery.app"
}

if [ "$route" = mac ]; then
  build_mac
  exit 0
fi
if [ "$route" = twin ]; then
  build_twin
  exit 0
fi
if [ "$route" = twin-mac ]; then
  build_twin_mac
  exit 0
fi
if [ "$route" = twin-ipa ]; then
  build_twin_ipa
  exit 0
fi
if [ "$route" = twin-sim ]; then
  build_twin_sim
  exit 0
fi
if [ "$route" = ipa ]; then
  build_ipa
  exit 0
fi
if [ "$route" = sim ]; then
  build_sim
  exit 0
fi

# The gallery's route clears its own bundle and logs, not the twin's (its folder holds the twin's).
if ! { mkdir -p "$out_dir" && rm -rf "$bundle" "$out_dir"/*.log; } 2>/dev/null; then
  echo "error: mkdir failed ($rel_out)" >&2
  exit 2
fi

# Step 1: the SDK.
sdk="$(xcrun --sdk macosx --show-sdk-path 2>"$out_dir/xcrun.log")" || tool_failed xcrun
echo "ok sdk"

# Step 2: the Rust library.
cargo_build aarch64-apple-ios-macabi cargo
find_archive aarch64-apple-ios-macabi
echo "ok cargo"

# Step 3: each function the header declares is defined in the archive.
check_nm "$archive"
echo "ok nm"

# Step 4: the Swift shell, the C module and the gallery's own files in one module.
collect_gallery_swift_files
ios_support="$sdk/System/iOSSupport"
run_tool mkdir mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
compile_gallery swiftc arm64-apple-ios16.0-macabi "$sdk" "$archive" "$executable" \
  -Fsystem "$ios_support/System/Library/Frameworks" \
  -I "$ios_support/usr/lib/swift" -L "$ios_support/usr/lib/swift"
echo "ok swiftc"

# Step 5: the bundle. The executable is in place; Info.plist, the icon and the ad-hoc signature
# follow.
run_tool cp cp "$framebind_dir/apple/Gallery/Info.plist" "$bundle/Contents/Info.plist"
add_icon "$bundle/Contents/Resources" "$bundle/Contents/Info.plist" \
  --platform macosx --ui-framework-family uikit --target-device ipad --target-device mac
run_tool codesign codesign --force --sign - "$bundle"
echo "ok codesign"

# Step 6: the executable is a Mac Catalyst build for 16.0 or later.
check_build_version "$executable" 6
echo "ok otool"

# Step 7: the run.
if [ "$check" = 1 ]; then run_check; fi

# Step 8: the iPhone build of the same library.
cargo_build aarch64-apple-ios cargo-ios
echo "ok cargo-ios"

echo "bundle: $rel_out/Framebind Gallery.app"
