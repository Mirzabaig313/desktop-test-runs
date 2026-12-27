#!/usr/bin/env bash
# Build the gallery as a Mac Catalyst app (the Rust static library, the Swift shell, the app
# bundle under target/apple/catalyst/, and the checks on each), as a native Mac app, as an iPhone
# .ipa, or as a simulator .app in a zip. Run it from any folder; it works in the repository's root. Every tool runs with
# DEVELOPER_DIR (the environment's, else Xcode-beta's) and CARGO_INCREMENTAL=0, and none changes
# the machine's selected Xcode.
# Usage: build-apple.sh catalyst [--check] [--release] [--codegen forge|llvm] [--assets <dir>] [--lab-https-ca <pem>]
#        build-apple.sh mac [--check] [--release] [--codegen forge|llvm] [--sign <identity>] [--assets <dir>] [--lab-https-ca <pem>]
#        build-apple.sh twin [--release]
#        build-apple.sh twin-mac [--release]
#        build-apple.sh twin-ipa [--release]
#        build-apple.sh twin-sim [--release]
#        build-apple.sh ipa [--release] [--codegen forge|llvm] [--assets <dir>] [--lab-https-ca <pem>]
#        build-apple.sh sim [--release] [--codegen forge|llvm] [--assets <dir>] [--lab-https-ca <pem>]
#   --check    runs the bundle's executable with --check under a timeout (BUILD_APPLE_TIMEOUT_S
#              seconds, default 20): the shell exits 0 once the layer accepted the first frame
#              and its present was committed. The run's log is check.log in the route's log
#              folder (target/apple/catalyst/, target/apple/macos/gallery/).
#              MTL_DEBUG_LAYER and other variables reach the app through the environment.
#   --release  builds the Rust library with --release and the Swift shell with -O.
#   --sign     (mac only) signs the bundle with this identity and the hardened runtime
#              (codesign --options runtime) in place of the ad-hoc signature. `--sign -` is
#              ad hoc under the hardened runtime ("-" is codesign's name for ad hoc). An empty
#              identity, or one that starts with "--", is refused. The script prints no
#              identity name: with a named identity codesign's output, which names it, is
#              not kept. It adds no secure timestamp (--timestamp), which notarisation needs.
#   --codegen  the codegen of the arm64 Rust libraries for this build. Default: codegen= in
#              scripts/forge/pin.txt (no pin, or a value other than forge or llvm, exits 2; with
#              --codegen the pin's codegen line is not read). The twins build no Rust and take
#              no --codegen.
#   --assets   (the gallery's routes) the app's assets folder, copied into the bundle as assets/
#              (Contents/Resources/assets/ in a Mac or Catalyst app, assets/ at the root of an
#              iPhone or simulator app) before the signature, where the Apple host's asset reader
#              reads it. Default: the folder the Android gallery packs,
#              android/gallery/src/main/assets/; with no folder there, no assets/ is made. A given
#              folder that does not exist exits 64. The copy keeps the folder's tree, files and
#              folders only. A symbolic link, another kind of file, a name the asset paths refuse
#              (a control character, newline included, `:`, `\`, `.` or `..`, past 1,024 bytes)
#              or two paths that differ only in ASCII case (APFS takes them for one file, an APK
#              keeps two) fail the route (exit 1, one line that names the route); so does a copy
#              whose count of files or folders differs from the source's, which catches every
#              other pair of names APFS merges (other case pairs, NFC and NFD forms). A name with
#              a leading dot is copied, as the asset path rules accept it (`.DS_Store` too).
#   --lab-https-ca  (the gallery's routes) a measure build, never one to give away: the HTTPS
#              plugin's half allows the gallery's measure server, localhost:8443, and trusts this
#              throwaway certificate (PEM) for that server alone. The library is built with the
#              gallery crate's feature lab-https and the compiler flag --cfg framebind_lab, and does not
#              compile without a certificate. The
#              app's version ends in "-lab-https". Without the option the half allows no host.
#              A path that is not a file exits 64, and so does a named identity (--sign) beside it:
#              such an app would run on other machines. The first and the last line of the output say
#              that it is a measure build.
# With forge, the cargo calls for aarch64-apple-ios-macabi, aarch64-apple-ios,
# aarch64-apple-ios-sim and aarch64-apple-darwin run through the rustc wrapper
# scripts/forge-rustc.sh (spec docs/specs/2026-12-14-forge-codegen.md, section 4.3). Before the
# first of them the script runs scripts/forge-pin.sh check (its output in forge-pin.log in the
# route's log folder; a failure exits 2). Each such call gets RUSTC_WRAPPER,
# FRAMEBIND_FORGE_PLUGIN (FORGE_HOME, else ~/.forge, and the pin's plugin line),
# CARGO_PROFILE_RELEASE_LTO=false and CARGO_TARGET_DIR=target/forge, whatever the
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
# from target/forge/; the bundle and the logs stay in target/apple/catalyst/.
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
# signature (with --sign, the identity's and the hardened runtime), the platform (1) and minimum
# version (14.0) check, and with --check the run, as the catalyst route's. Its logs are in
# target/apple/macos/gallery/, a folder only this route clears; it removes its own bundle and
# leaves the twin's.
# The gallery's routes link the frameworks that the plugins' Apple halves name in their Cargo.toml
# (add_half_frameworks). ipa and sim also carry a Live Activity, with the functions of
# plugins/live-update/apple/swift/build-live-activity.sh: the shim's Swift files in the app's module,
# ActivityKit loaded weakly and neither WidgetKit nor SwiftUI loaded by the app (each slice checked;
# exit 1), NSSupportsLiveActivities in its Info.plist, and the widget extension
# PlugIns/FramebindLiveUpdate.appex, which starts at _NSExtensionMain and is signed before the app.
# Every route that makes an app compiles apple/Gallery/Assets.xcassets with actool (the AppIcon
# set) and merges the partial Info.plist it writes into the bundle's before signing; a bundle with
# no Assets.car or no CFBundleIconName fails the route (exit 1).
# ipa and sim put apple/Gallery/PrivacyInfo.xcprivacy at the bundle's root, check it with plutil
# -lint, and check the executable (each slice for sim) against it before signing: an API of
# required_reason_apis that nm -u or strings -a shows, in a category the manifest does not declare
# with a reason, fails the route (exit 1, one line that names each), and so does a category or a
# reason that is not Apple's. The one exception is _fstat from the callers keeps_known_fstat lists,
# which a "kept undeclared" line names on every build. The widget extension has no manifest of its
# own, so any API of the list in it fails the route. The other routes do neither: macOS is not in
# Apple's list, the Catalyst build is not shipped, and the twin is never submitted. ipa, sim and mac,
# the routes of the apps that ship, link with -dead_strip.
# ipa, sim and catalyst also refuse a Rust library that links a UIKit name newer than iOS 16
# (check_launch_symbols), which would stop the app at launch there.
# No app holds a folder path of whoever built it. Each cargo call gets --remap-path-prefix for the home
# folder, the repository, the target folder, rustup's and cargo's (find_builder_folders), beside the
# caller's own rustflags (place_path_flags); swiftc gets the same for the repository and file names
# without folders, and the linker no folder of the Rust archive. Then every file of the finished bundle,
# the twins' too, is read for these folders before its signature (check_no_builder_paths; exit 1, one
# line that names the file and not the path).
# Exit codes: 0 every step passed; 1 a check failed (one line names it); 2 a tool failed (one
# line names the tool and the log file in the route's folder under target/apple/); 64 bad
# arguments. The script prints fixed words, file names inside target/apple/ and numbers, never a
# tool's output.
set -euo pipefail

usage() {
  echo "usage: $0 catalyst [--check] [--release] [--codegen forge|llvm] [--assets <dir>] [--lab-https-ca <pem>] | mac [--check] [--release] [--codegen forge|llvm] [--sign <identity>] [--assets <dir>] [--lab-https-ca <pem>] | twin [--release] | twin-mac [--release] | twin-ipa [--release] | twin-sim [--release] | ipa [--release] [--codegen forge|llvm] [--assets <dir>] [--lab-https-ca <pem>] | sim [--release] [--codegen forge|llvm] [--assets <dir>] [--lab-https-ca <pem>]" >&2
  exit 64
}

check=0
release=0
codegen=""
sign_given=0
sign_identity=""
assets_dir=""
lab_ca=""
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
    --sign)
      if [ "$sign_given" = 1 ] || [ $# -lt 2 ] || [ "$route" != mac ] || [ -z "$2" ]; then usage; fi
      # An option in the identity's place (`--sign --check`) is a mistake: codesign would take it
      # as a name and the option would be lost. "-" and names with one leading dash stay valid.
      case "$2" in --*) usage ;; esac
      sign_given=1
      sign_identity="$2"
      shift
      ;;
    --assets)
      if [ -n "$assets_dir" ] || [ $# -lt 2 ] || [ "$twin_route" = 1 ] || [ ! -d "$2" ]; then usage; fi
      # Resolved before the script moves to the repository's root, so a relative folder is the caller's.
      assets_dir="$(cd -- "$2" && pwd)" || usage
      shift
      ;;
    --lab-https-ca)
      if [ -n "$lab_ca" ] || [ $# -lt 2 ] || [ "$twin_route" = 1 ] || [ ! -f "$2" ]; then usage; fi
      # Resolved here as --assets is; a name that starts with "-" stays a name.
      lab_ca="$(CDPATH='' cd -- "$(dirname -- "$2")" && pwd)/$(basename -- "$2")" || usage
      shift
      ;;
    *) usage ;;
  esac
  shift
done

timeout_s="${BUILD_APPLE_TIMEOUT_S:-20}"
if [[ ! "$timeout_s" =~ ^[0-9]+$ ]]; then usage; fi
if [ -n "$lab_ca" ] && [ "$sign_given" = 1 ] && [ "$sign_identity" != - ]; then usage; fi

# The first and the last line of a measure build's output; nothing for any other build.
say_measure_build() {
  if [ -n "$lab_ca" ]; then echo "measure build: not for release"; fi
}
say_measure_build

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
# The bundle and the logs stay in target/apple/ whatever CARGO_TARGET_DIR is.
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

# The APIs of Apple's required-reason list (developer.apple.com, NSPrivacyAccessedAPIType, read
# 2026-12-16), as a linked executable shows each: where (symbol: a line of `nm -u`; string: a line of
# `strings -a`, for an Objective-C selector or a class found by name, which nm does not list), the
# name, and its category or categories without the NSPrivacyAccessedAPICategory prefix. The whole
# executable's strings are read, not a grep of apple/: they hold what ships, and a selector that Rust
# sends through objc2 is in them too.
required_reason_apis=(
  'symbol _stat FileTimestamp'
  'symbol _fstat FileTimestamp'
  'symbol _fstatat FileTimestamp'
  'symbol _lstat FileTimestamp'
  'symbol _getattrlist FileTimestamp DiskSpace'
  'symbol _fgetattrlist FileTimestamp DiskSpace'
  'symbol _getattrlistat FileTimestamp DiskSpace'
  'symbol _getattrlistbulk FileTimestamp'
  'symbol _NSFileCreationDate FileTimestamp'
  'symbol _NSFileModificationDate FileTimestamp'
  'symbol _NSURLContentModificationDateKey FileTimestamp'
  'symbol _NSURLCreationDateKey FileTimestamp'
  'string fileModificationDate FileTimestamp'
  'symbol _mach_absolute_time SystemBootTime'
  'string systemUptime SystemBootTime'
  'symbol _statfs DiskSpace'
  'symbol _statvfs DiskSpace'
  'symbol _fstatfs DiskSpace'
  'symbol _fstatvfs DiskSpace'
  'symbol _NSURLVolumeAvailableCapacityKey DiskSpace'
  'symbol _NSURLVolumeAvailableCapacityForImportantUsageKey DiskSpace'
  'symbol _NSURLVolumeAvailableCapacityForOpportunisticUsageKey DiskSpace'
  'symbol _NSURLVolumeTotalCapacityKey DiskSpace'
  'symbol _NSFileSystemFreeSize DiskSpace'
  'symbol _NSFileSystemSize DiskSpace'
  'string activeInputModes ActiveKeyboards'
  "symbol _OBJC_CLASS_\$_NSUserDefaults UserDefaults"
  'string NSUserDefaults UserDefaults'
)

# The reasons Apple's page gives for each category.
required_reason_codes=(
  'FileTimestamp DDA9.1 C617.1 3B52.1 0A2A.1'
  'SystemBootTime 35F9.1 8FFB.1 3D61.1'
  'DiskSpace 85F4.1 E174.1 7D9E.1 B728.1'
  'ActiveKeyboards 3EC4.1 54BD.1'
  'UserDefaults CA92.1 1C8F.1 C56D.1 AC6B.1'
)

# UIKit's names newer than the minimum, iOS 16, that the Apple host looks up by name (they exist
# from iOS 17).
launch_symbols=(
  _UIAccessibilityTraitToggleButton
  _UIAccessibilitySpeechAttributeAnnouncementPriority
  _UIAccessibilityPriorityHigh
)

# The folders of whoever builds, and the neutral name of each in the app: folder n of builder_folders
# has the name n of builder_names. rustc takes the last one that fits, so the home folder comes first. A
# folder reached through a symbolic link is there in both forms, as some tools write its real path.
builder_folders=()
builder_names=()
add_builder_folder() {
  local name="$1" folder="${2%/}" real
  case "$folder" in
    *[[:cntrl:]]*) setup_failed "a folder of this build has a control character in its name" ;;
    /*) ;;
    *) return 0 ;;
  esac
  real="$(cd -P -- "$folder" 2>/dev/null && pwd -P)" || real="$folder"
  builder_folders+=("$folder")
  builder_names+=("$name")
  if [ "$real" != "$folder" ] && [ "$real" != / ]; then
    builder_folders+=("$real")
    builder_names+=("$name")
  fi
}
# The repository is the git checkout that holds this workspace, else the workspace itself.
repo_dir="$(git -C "$framebind_dir" rev-parse --show-toplevel 2>/dev/null)" || repo_dir="$framebind_dir"
find_builder_folders() {
  local target_dir="${CARGO_TARGET_DIR:-target}"
  case "$target_dir" in /*) ;; *) target_dir="$framebind_dir/$target_dir" ;; esac
  add_builder_folder /home "${HOME:-}"
  add_builder_folder /src "$repo_dir"
  add_builder_folder /target "$target_dir"
  add_builder_folder /rustup "${RUSTUP_HOME:-${HOME:-}/.rustup}"
  add_builder_folder /cargo "${CARGO_HOME:-${HOME:-}/.cargo}"
}
find_builder_folders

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

# Prints "build" and "target" for each kind of rustflags that cargo's config files set: those of this
# folder and of every folder above it, and the one in cargo's home.
config_rustflags_kinds() {
  local folder files=() file
  folder="$(pwd -P)"
  while :; do
    files+=("${folder%/}/.cargo/config" "${folder%/}/.cargo/config.toml")
    if [ "$folder" = / ]; then break; fi
    folder="$(dirname "$folder")"
  done
  folder="${CARGO_HOME:-${HOME:-}/.cargo}"
  files+=("$folder/config" "$folder/config.toml")
  for file in "${files[@]}"; do
    if [ ! -f "$file" ]; then continue; fi
    awk '
      { sub(/#.*/, "") }
      /^[ \t]*\[/ { section = $0; next }
      /rustflags/ {
        place = section $0
        gsub(/[] \t"\047[]/, "", place)
        if (place ~ /^target/) print "target"
        if (place ~ /^build/) print "build"
      }
    ' "$file"
  done | sort -u
}

# Sets path_args, arguments of cargo, and path_env, variables of its call, so that the call for target
# $1 gives rustc the neutral names of builder_folders. Cargo takes its rustflags from one source and
# ignores the rest: CARGO_ENCODED_RUSTFLAGS, else RUSTFLAGS, else the target's, else the build's, the last
# two each joined from the variable, the config files and --config. The flags go into the source that
# holds the caller's, so none of those is lost. A forge call sees no variable of the caller's.
place_path_flags() {
  local us=$'\037' flags=() flag index kinds="" source=build joined list=""
  path_args=()
  path_env=()
  for index in "${!builder_folders[@]}"; do
    flags+=("--remap-path-prefix=${builder_folders[index]}=${builder_names[index]}")
  done
  if ! on_forge "$1" && [ -n "${CARGO_ENCODED_RUSTFLAGS+set}${RUSTFLAGS+set}" ]; then
    joined="${CARGO_ENCODED_RUSTFLAGS-$(printf '%s' "${RUSTFLAGS-}" | tr -s ' ' '\037' | sed "s/^$us//; s/$us\$//")}"
    for flag in "${flags[@]}" ${lab_ca:+--cfg framebind_lab}; do joined+="${joined:+$us}$flag"; done
    path_env=("CARGO_ENCODED_RUSTFLAGS=$joined")
    return
  fi
  kinds="$(config_rustflags_kinds)"
  flag="CARGO_TARGET_$(printf '%s' "$1" | tr 'a-z-' 'A-Z_')_RUSTFLAGS"
  if ! on_forge "$1" && [ -n "${!flag+set}" ]; then
    source="target.$1"
  elif [[ "$kinds" == *target* ]]; then
    source="target.$1"
    # The target's may be for another target, and then the build's hold: which, only cargo knows.
    if [[ "$kinds" == *build* ]] || { ! on_forge "$1" && [ -n "${CARGO_BUILD_RUSTFLAGS+set}" ]; }; then
      setup_failed "cargo's config files set rustflags for a target and for every build, of which cargo takes one: keep one"
    fi
  fi
  # The option's own --config names the build's flags.
  if [ "$source" != build ]; then flags+=(${lab_ca:+--cfg framebind_lab}); fi
  for flag in "${flags[@]}"; do
    list+="${list:+, }\"$(printf '%s' "$flag" | sed 's/[\\"]/\\&/g')\""
  done
  path_args=(--config "$source.rustflags=[$list]")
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

# The certificate of a measure build as the gallery crate compiles it in: DER, at the path in
# FRAMEBIND_LAB_HTTPS_CA. openssl refuses a file that holds no certificate.
read_lab_certificate() {
  export FRAMEBIND_LAB_HTTPS_CA="$out_dir/lab-https-ca.der"
  run_tool openssl openssl x509 -in "$lab_ca" -outform DER -out "$FRAMEBIND_LAB_HTTPS_CA"
}

# Names a measure build in the version of the app's Info.plist $1, as the Android gallery's does.
mark_measure_build() {
  local version
  if [ -z "$lab_ca" ]; then return 0; fi
  version="$(plutil -extract CFBundleShortVersionString raw -o - "$1" 2>/dev/null)" ||
    check_failed "plutil: the app's Info.plist has no CFBundleShortVersionString"
  run_tool plutil plutil -replace CFBundleShortVersionString -string "$version-lab-https" "$1"
}

# The Rust library is a static archive of Mach-O objects; its minimum version comes from this:
# macOS 14.0 for the darwin target, iOS 16.0 for every other.
cargo_build() {
  local target="$1"
  local flags=()
  if [ "$release" = 1 ]; then flags+=(--release); fi
  if [ -n "$lab_ca" ]; then
    # The half trusts a certificate only under this compiler flag. Cargo reads it from --config, as a
    # forge call gets no RUSTFLAGS; where cargo ignores it here, place_path_flags has it too.
    flags+=(--features lab-https --config 'build.rustflags=["--cfg", "framebind_lab"]')
    read_lab_certificate
  fi
  place_path_flags "$target"
  flags+=(${path_args[@]+"${path_args[@]}"})
  if on_forge "$target"; then
    forge_cargo_build "$target" "$2" ${flags[@]+"${flags[@]}"}
    return
  fi
  if [ "$target" = aarch64-apple-darwin ]; then
    MACOSX_DEPLOYMENT_TARGET=14.0 run_tool "$2" env ${path_env[@]+"${path_env[@]}"} \
      cargo build -p framebind-gallery-apple \
      --target "$target" ${flags[@]+"${flags[@]}"}
  else
    IPHONEOS_DEPLOYMENT_TARGET=16.0 run_tool "$2" env ${path_env[@]+"${path_env[@]}"} \
      cargo build -p framebind-gallery-apple \
      --target "$target" ${flags[@]+"${flags[@]}"}
  fi
}

# Mac Catalyst is platform 6, an iPhone is platform 2, the iOS Simulator is platform 7 and macOS is
# platform 1; the minimum is expected_minos. The arguments are the executable, the platform and,
# for a universal executable, the slice (architecture) to read; $4 begins a message about an
# executable that is not the app's.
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
  if [ "$platform" != "$2" ]; then check_failed "otool: ${4:-}platform is '$platform', expected $2${3:+ ($3 slice)}"; fi
  if [ "$minos" != "$expected_minos" ]; then check_failed "otool: ${4:-}minimum is '$minos', expected $expected_minos${3:+ ($3 slice)}"; fi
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

# The archive $1 links none of launch_symbols: a static reference to a symbol iOS 16 lacks stops the
# app at launch there, so the host finds them with dlsym. The archive is read, not the app, since
# Swift may name them behind #available, which links them weakly. The logs are nm-launch$2.log and
# nm-launch-err$2.log. As in check_nm, nm's status is not the check: a table with no symbol is a
# tool failure.
check_launch_symbols() {
  local name
  nm -u "$1" >"$out_dir/nm-launch${2:-}.log" 2>"$out_dir/nm-launch-err${2:-}.log" || true
  if ! awk '$NF ~ /^_/ { found = 1 } END { exit !found }' "$out_dir/nm-launch${2:-}.log"; then
    tool_failed "nm-launch-err${2:-}"
  fi
  for name in "${launch_symbols[@]}"; do
    if awk -v symbol="$name" '$NF == symbol { found = 1 } END { exit !found }' "$out_dir/nm-launch${2:-}.log"; then
      check_failed "nm: the archive needs $name, which exists from iOS 17"
    fi
  done
}

# Empties and makes the folder of a route ($1, relative to the repository's root; the other arguments are more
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

# The app's assets folder: --assets, else the folder the Android gallery packs.
if [ -z "$assets_dir" ] && [ -d "$framebind_dir/android/gallery/src/main/assets" ]; then
  assets_dir="$framebind_dir/android/gallery/src/main/assets"
fi

# The number of entries of type $2 (f or d) below folder $1, counted by NUL so no name splits.
count_entries() {
  find "$1" -mindepth 1 -type "$2" -print0 | tr -dc '\000' | wc -c | tr -d ' '
}

# Copies the assets folder into the bundle folder $1 as assets/, after checking every path in it
# against the asset path rules (the --assets note above). Nothing is copied when there is no
# folder. Runs before the signature, so the files are sealed with the bundle.
copy_assets() {
  local dest="$1/assets" listed
  if [ -z "$assets_dir" ]; then return 0; fi
  # Before the list below, which is split on newlines: a newline in a name would pass as two.
  if [ -n "$(LC_ALL=C find "$assets_dir" -mindepth 1 -name $'*[\001-\037\177]*' -print -quit)" ]; then
    check_failed "$route: an assets path the asset path rules refuse"
  fi
  if [ -n "$(find "$assets_dir" -mindepth 1 -type l -print -quit)" ]; then
    check_failed "$route: a symbolic link in the assets folder"
  fi
  if [ -n "$(find "$assets_dir" -mindepth 1 ! -type f ! -type d -print -quit)" ]; then
    check_failed "$route: a file in the assets folder that is not a regular file"
  fi
  listed="$(cd "$assets_dir" && find . -mindepth 1 | sed 's|^\./||')"
  if printf '%s\n' "$listed" | LC_ALL=C command grep -qE '[[:cntrl:]]|:|[\\]|(^|/)[.][.]?(/|$)'; then
    check_failed "$route: an assets path the asset path rules refuse"
  fi
  if printf '%s\n' "$listed" | awk 'length($0) > 1024 { found = 1 } END { exit !found }'; then
    check_failed "$route: an assets path past 1,024 bytes"
  fi
  if [ -n "$(printf '%s\n' "$listed" | LC_ALL=C tr '[:upper:]' '[:lower:]' | LC_ALL=C sort | uniq -d)" ]; then
    check_failed "$route: two assets paths that differ only in case"
  fi
  run_tool mkdir mkdir -p "$dest"
  # -X leaves extended attributes behind; codesign refuses a bundle with some of them.
  run_tool cp cp -R -X "$assets_dir/." "$dest"
  # Two names APFS takes for one land as one file: the counts then differ.
  if [ "$(count_entries "$assets_dir" f)" != "$(count_entries "$dest" f)" ] ||
    [ "$(count_entries "$assets_dir" d)" != "$(count_entries "$dest" d)" ]; then
    check_failed "$route: two assets paths that are one file in the bundle"
  fi
  echo "ok assets"
}

# The frameworks the gallery links: UIKit's for the iPhone family and Catalyst; the mac route sets
# AppKit's, with CoreText, which the font discovery calls. Every route links ImageIO and
# CoreGraphics, which the Rust library's image decoder declares and calls.
link_frameworks=(Metal QuartzCore UIKit Foundation ImageIO CoreGraphics)

# Adds to link_frameworks what the plugins' Apple halves name in their Cargo.toml, under
# [package.metadata.framebind.apple]: a static library's own link line does not reach swiftc's link.
# The halves are the framebind-plugin-<name>-apple dependencies of the gallery's crate. Each half and
# each list is read in one form, on one line; any other form of them fails the route, since a missing
# framework can show only when the app runs. A measure build's certificate also needs Security.
add_half_frameworks() {
  local gallery=crates/framebind-gallery-apple/Cargo.toml halves half manifest named framework
  local other_list='metadata[."[:space:]]*framebind|frameworks["[:space:]'"']*="
  local list='^frameworks = \["[A-Za-z0-9]+"(, "[A-Za-z0-9]+")*\]$'
  local other_half='^([[:space:]]+|[[:space:]]*["'"']"'|[[:space:]]*\[.*|[^#]*package *= *["'"']"')framebind-plugin-[a-z0-9-]+-apple'
  if command grep -qE "$other_half" "$gallery" 2>/dev/null; then
    check_failed "$gallery names a plugin's Apple half in a form that this script does not read"
  fi
  halves="$(sed -n 's/^framebind-plugin-\([a-z0-9-]*\)-apple[ .=].*/\1/p' "$gallery" 2>/dev/null || true)"
  if [ -z "$halves" ]; then check_failed "$gallery names no Apple half of a plugin"; fi
  for half in $halves; do
    manifest="plugins/$half/apple/Cargo.toml"
    if [ ! -f "$manifest" ]; then check_failed "$manifest does not exist"; fi
    named="$(awk '/^\[/ { inside = $0 == "[package.metadata.framebind.apple]"; next }
      inside && /^[ \t]*frameworks/ { print }' "$manifest")"
    if [ -z "$named" ]; then
      if sed 's/#.*//' "$manifest" | command grep -qE "$other_list"; then
        check_failed "$manifest names frameworks in a form that this script does not read"
      fi
      continue
    fi
    if [[ ! "$named" =~ $list ]]; then check_failed "$manifest: frameworks is not one line of names"; fi
    for framework in $(printf '%s\n' "${named#*=}" | tr -d '[]",'); do add_framework "$framework"; done
  done
  if [ -n "$lab_ca" ]; then add_framework Security; fi
}

# Adds the framework $1 to link_frameworks, once.
add_framework() {
  case " ${link_frameworks[*]} " in
    *" $1 "*) ;;
    *) link_frameworks+=("$1") ;;
  esac
}

# The ipa, sim and mac routes link with this. A forge library has no LTO, so it carries the parts of
# std and objc2 nothing calls, and their required-reason APIs (stat, lstat, fstatat,
# activeInputModes) with them; the linker drops every function the app cannot reach.
dead_strip=(-Xlinker -dead_strip)

# The Live Updates plugin's build functions: the shim, the load check, the plist key and the widget
# extension of an iPhone app.
# shellcheck source=../plugins/live-update/apple/swift/build-live-activity.sh
source "$framebind_dir/plugins/live-update/apple/swift/build-live-activity.sh"

# What keeps the repository's path out of Swift code: #file is the module and the file's name, in the
# text of a fatalError too, and debug information has the neutral name. A debug build also writes a
# source's path as swiftc was given it into the checks of an actor, which neither flag changes, so the
# sources go to it as paths from the repository's root, where it runs.
swift_path_flags=(-enable-upcoming-feature ConciseMagicFile)
for index in "${!builder_folders[@]}"; do
  if [ "${builder_names[index]}" = /src ]; then
    swift_path_flags+=(-file-prefix-map "${builder_folders[index]}=/src")
  fi
done

# Compiles the gallery's Swift files and the Rust archive into the executable $5 with swiftc.
# FRAMEBIND_LAB is the shell's half of the lab; the crate's half is its feature "lab", which
# framebind-gallery-apple turns on. The
# arguments are the tool's log label, the target, the SDK, the archive and the output; the rest go
# to swiftc before the module's own flags. A caller that needs SDKROOT sets it in front of the call.
compile_gallery() {
  local label="$1" target="$2" sdk_path="$3" gallery_archive="$4" output="$5" framework
  shift 5
  # For a debugger the linker notes the archive's path, less this folder: cargo's target folder.
  local framework_flags=(-Xlinker -oso_prefix -Xlinker "${gallery_archive%/*/*/*}/")
  for framework in "${link_frameworks[@]}"; do framework_flags+=(-framework "$framework"); done
  run_tool "$label" xcrun swiftc -target "$target" -sdk "$sdk_path" "$@" -I "$ffi_dir" "${swift_path_flags[@]}" \
    -module-name Gallery -parse-as-library -warnings-as-errors -D FRAMEBIND_LAB ${optimise[@]+"${optimise[@]}"} \
    "${swift_files[@]#"$framebind_dir"/}" "$gallery_archive" "${framework_flags[@]}" -lobjc \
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

# No file of the bundle $1 holds one of builder_folders, as it is or as a file URL writes a space. The
# files are read as bytes, so every slice, symbol table and string is. A folder with one name only
# (/root) is looked for with the slash after it, since other words can begin that way. The line names the
# file, never the path.
check_no_builder_paths() {
  local folder file patterns=() status seen=0
  for folder in "${builder_folders[@]}"; do
    if [[ "$folder" != /*/* ]]; then folder+=/; fi
    patterns+=(-e "$folder" -e "${folder// /%20}")
  done
  while IFS= read -r -d '' file; do
    seen=$((seen + 1))
    status=0
    LC_ALL=C command grep -aqF "${patterns[@]}" -- "$file" 2>/dev/null || status=$?
    case "$status" in
      0) check_failed "$route: ${file#"$1"/} holds a folder path of whoever built it" ;;
      1) ;;
      *) setup_failed "grep failed on a file of the bundle" ;;
    esac
  done < <(find "$1" -type f -print0)
  if [ "$seen" = 0 ]; then setup_failed "find found no file in the bundle"; fi
  echo "ok paths"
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
  check_launch_symbols "$archive"
  echo "ok nm"
  collect_gallery_swift_files
  add_live_activity_shim
  add_half_frameworks
  run_tool mkdir mkdir -p "$app"
  # Without SDKROOT the link step uses the macOS sysroot and clang warns about it.
  SDKROOT="$sdk" compile_gallery swiftc arm64-apple-ios16.0 "$sdk" "$archive" "$executable" \
    "${dead_strip[@]}" "${live_activity_flags[@]}"
  echo "ok swiftc"
  check_live_activity_load "$executable" arm64
  echo "ok live-activity"
  write_iphone_plist "$app" iphoneos apple/Gallery/Info.plist gallery
  add_privacy_manifest "$app"
  copy_assets "$app"
  add_widget_extension "$app" iphoneos arm64
  check_no_builder_paths "$app"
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

# Where actool's partial plist names the icon: at the top level for macOS and Catalyst;
# write_iphone_plist sets the key inside CFBundleIcons, the only place Xcode 27's actool writes it
# for an iPhone and the simulator.
icon_name_key=CFBundleIconName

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
  if ! /usr/libexec/PlistBuddy -c "Print :$icon_name_key" "$plist" >/dev/null 2>&1; then
    check_failed "the bundle's Info.plist has no CFBundleIconName (see $rel_out/actool.log)"
  fi
  echo "ok icon"
}

# The Info.plist of an iPhone-family bundle ($1): the plist $3 (relative to the repository's root) with the
# keys of ios_plist_keys set (with the values of sim_plist_overrides for the simulator), then, when $4
# is gallery, the icon, the Live Activities key and a measure build's version, and a plutil -lint. $2 is the platform, iphoneos or iphonesimulator.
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
  if [ "${4:-}" = gallery ]; then
    icon_name_key=CFBundleIcons:CFBundlePrimaryIcon:CFBundleIconName
    add_icon "$app" "$app/Info.plist" --platform "$platform" --target-device iphone --target-device ipad
    set_live_activity_key "$app/Info.plist"
    mark_measure_build "$app/Info.plist"
  fi
  run_tool plutil plutil -lint "$app/Info.plist"
  echo "ok plist"
}

# Sets declared_categories to the categories the privacy manifest $1 declares with at least one
# reason, without the NSPrivacyAccessedAPICategory prefix, each between spaces. A category, or a
# reason of it, that required_reason_codes does not list fails the route: App Store Connect refuses
# a manifest with a value that is not Apple's.
read_declared_categories() {
  local prefix=NSPrivacyAccessedAPICategory index=0 reason_index entry category codes reason
  declared_categories=" "
  while entry="NSPrivacyAccessedAPITypes.$index" && plutil -extract "$entry" xml1 -o - "$1" >/dev/null 2>&1; do
    category="$(plutil -extract "$entry.NSPrivacyAccessedAPIType" raw -o - "$1" 2>/dev/null)" || category=""
    codes="$(printf '%s\n' "${required_reason_codes[@]}" | awk -v name="${category#"$prefix"}" '$1 == name')"
    if [ -z "$codes" ] || [ "$category" = "${category#"$prefix"}" ]; then
      check_failed "PrivacyInfo.xcprivacy: ${category:-an entry with no category} is not a category of Apple's list"
    fi
    reason_index=0
    while reason="$(plutil -extract "$entry.NSPrivacyAccessedAPITypeReasons.$reason_index" raw -o - "$1" 2>/dev/null)"; do
      case " ${codes#* } " in
        *" $reason "*) ;;
        *) check_failed "PrivacyInfo.xcprivacy: $reason is not a reason of $category" ;;
      esac
      reason_index=$((reason_index + 1))
    done
    if [ "$reason_index" -gt 0 ]; then declared_categories+="${category#"$prefix"} "; fi
    index=$((index + 1))
  done
}

# Succeeds when the executable $1 (of a universal one the slice $2; $3 ends its logs' names) calls fstat only from the
# functions that stay linked whatever our code does: std's backtrace printer, and the two lookups of
# the system's version, std's (behind Swift's #available) and objc2's (behind available!). No reason
# of Apple's list fits the version lookups: they read SystemVersion.plist through std::fs::read when
# the sysctl fails, and always in the simulator. A debug build inlines neither objc2's
# version_from_plist into its lookup_version nor the generic wrapper std::fs::read into that, so
# there the reader is version_from_plist and the wrapper is a function of its own, whose callers are
# checked as fs::read's inner function's are. Any other caller, an fs::read of our own too, and an
# executable in which no caller is found or the callers have no names (its symbols stripped), fail.
# Limits: it sees calls, so not a function held as a plain pointer or in a table of data, nor a call
# otool shows as a bare address. It reads the two sections Rust and Swift code is in; a third code
# section beside the linker's two of stubs fails the route.
keeps_known_fstat() {
  local suffix="$3" arch_flags=() section kept=0
  if [ -n "${2:-}" ]; then arch_flags=(-arch "$2"); fi
  # In otool -l the flag 0x80000000 marks a section that holds only instructions.
  run_tool "otool-sections$suffix" otool ${arch_flags[@]+"${arch_flags[@]}"} -l "$1"
  section="$(awk '
    $1 == "sectname" { section = $2 }
    $1 == "segname" { segment = $2 }
    $1 == "flags" && length($2) == 10 && $2 ~ /^0x[89a-f]/ {
      name = segment "," section
      if (name !~ /^__TEXT,(__text|__text_cold|__stubs|__objc_stubs)$/) { print name; exit }
    }
  ' "$out_dir/otool-sections$suffix.log")"
  if [ -n "$section" ]; then check_failed "otool: the _fstat check does not read the code section $section${2:+ ($2 slice)}"; fi
  for section in __text __text_cold; do
    run_tool "otool-text$suffix$section" otool ${arch_flags[@]+"${arch_flags[@]}"} -v -V -s __TEXT "$section" "$1"
  done
  awk '
    /^[^0-9a-f \t].*:$/ { caller = $0; next }
    { known = caller ~ /objc2.*os_version.*(14lookup_version|18version_from_plist):$|_3std3sys16platform_version6darwin/ }
    /: _fstat$/ {
      callers++
      if (!known && caller !~ /_3std12backtrace_rs9symbolize5gimli4mmap:$|_3std2fs4read5inner:$/) others++
    }
    /[ \t]_[^ \t]*_3std2fs4read[^ \t]*$/ { if (!known && caller !~ /_3std2fs4readR[^ \t]*:$/) others++ }
    END { exit !(callers && !others) }
  ' "$out_dir/otool-text$suffix"__text.log "$out_dir/otool-text$suffix"__text_cold.log || kept=1
  # The disassembly is many times the size of the app.
  rm -f "$out_dir/otool-text$suffix"__text.log "$out_dir/otool-text$suffix"__text_cold.log
  return "$kept"
}

# Each required-reason API the executable $1 names is in a category the manifest declares
# (declared_categories); the check fails with one line that names every one that is not. The
# file-timestamp category covers fstat alone, from the callers keeps_known_fstat lists: a manifest
# that declares it for them does not cover another file-time API or a new caller, which needs a
# reason of its own and a change here. $2 is the slice of a universal executable, and $3 is extension
# for the widget extension's executable. A name reached only through dlsym is not seen.
check_required_reasons() {
  local suffix="${3:+-$3}${2:+-$2}" arch_flags=() entry where name categories category log covered known missing=""
  local prefix=NSPrivacyAccessedAPICategory manifest=PrivacyInfo.xcprivacy
  if [ -n "${3:-}" ]; then manifest="the widget extension has no privacy manifest"; fi
  if [ -n "${2:-}" ]; then arch_flags=(-arch "$2"); fi
  run_tool "nm-undefined$suffix" nm ${arch_flags[@]+"${arch_flags[@]}"} -u "$1"
  run_tool "strings$suffix" strings ${arch_flags[@]+"${arch_flags[@]}"} -a "$1"
  # Every app imports symbols and holds strings, so an empty table is a tool that read nothing.
  for log in "nm-undefined$suffix" "strings$suffix"; do
    if [ ! -s "$out_dir/$log.log" ]; then tool_failed "$log"; fi
  done
  for entry in "${required_reason_apis[@]}"; do
    read -r where name categories <<<"$entry"
    log="nm-undefined$suffix"
    if [ "$where" = string ]; then log="strings$suffix"; fi
    if ! command grep -qxF -- "$name" "$out_dir/$log.log"; then continue; fi
    covered=""
    for category in $categories; do
      case "$declared_categories" in *" $category "*) covered+=" $category" ;; esac
    done
    known=0
    if [ "$name" = _fstat ] && keeps_known_fstat "$1" "${2:-}" "$suffix"; then known=1; fi
    case "$known$covered" in
      "1 FileTimestamp") ;;
      1) echo "kept undeclared: _fstat (no reason of Apple's list fits the two version lookups, and its callers stay linked)" ;;
      0) missing+="${missing:+, }$name needs $prefix${categories/ / or $prefix}" ;;
      "0 FileTimestamp") missing+="${missing:+, }$name is refused even with ${prefix}FileTimestamp declared" ;;
    esac
  done
  if [ -n "$missing" ]; then check_failed "$manifest: $missing${2:+ ($2 slice)}"; fi
}

# The gallery's privacy manifest at the root of an iPhone-family bundle ($1), where Apple's page puts
# it, checked by plutil and then against the executable; the other arguments are its slices.
add_privacy_manifest() {
  local app="$1" manifest="$1/PrivacyInfo.xcprivacy" slice
  shift
  run_tool cp cp "$framebind_dir/apple/Gallery/PrivacyInfo.xcprivacy" "$manifest"
  run_tool plutil plutil -lint "$manifest"
  read_declared_categories "$manifest"
  if [ $# -eq 0 ]; then check_required_reasons "$app/FramebindGallery"; fi
  for slice in "$@"; do check_required_reasons "$app/FramebindGallery" "$slice"; done
  echo "ok privacy"
}

# Builds the widget extension into the app bundle $1 for the platform $2, signed, and checks each of
# its slices (the other arguments): its platform, the minimum that its Info.plist names, and the
# required-reason APIs. The extension has no privacy manifest
# of its own and the app's is not read for it, so no category counts as declared.
add_widget_extension() {
  local app="$1" platform="$2" number=2 slice extension expected_minos
  if [ "$platform" = iphonesimulator ]; then number=7; fi
  shift 2
  add_live_activity_extension "$app" "$platform" "$sdk"
  extension="$app/PlugIns/$live_activity_extension.appex"
  # check_build_version reads it.
  expected_minos="$(plutil -extract MinimumOSVersion raw -o - "$extension/Info.plist" 2>/dev/null)" ||
    check_failed "plutil: the extension's Info.plist has no MinimumOSVersion"
  declared_categories=" "
  for slice in "$@"; do
    check_build_version "$extension/$live_activity_extension" "$number" "$slice" "the extension's "
    check_required_reasons "$extension/$live_activity_extension" "$slice" extension
  done
  echo "ok extension"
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
  check_launch_symbols "$arm_archive" -arm64
  check_launch_symbols "$x86_archive" -x86_64
  echo "ok nm"
  collect_gallery_swift_files
  add_live_activity_shim
  add_half_frameworks
  run_tool mkdir mkdir -p "$app"
  local slice
  for slice in arm64 x86_64; do
    local slice_archive="$arm_archive"
    if [ "$slice" = x86_64 ]; then slice_archive="$x86_archive"; fi
    # SDKROOT for this call only, as in the ipa route.
    SDKROOT="$sdk" compile_gallery "swiftc-$slice" "$slice-apple-ios16.0-simulator" "$sdk" \
      "$slice_archive" "$out_dir/FramebindGallery-$slice" "${dead_strip[@]}" \
      "${live_activity_flags[@]}"
  done
  echo "ok swiftc"
  join_slices "$out_dir/FramebindGallery"
  for slice in arm64 x86_64; do check_live_activity_load "$executable" "$slice"; done
  echo "ok live-activity"
  write_iphone_plist "$app" iphonesimulator apple/Gallery/Info.plist gallery
  add_privacy_manifest "$app" arm64 x86_64
  copy_assets "$app"
  add_widget_extension "$app" iphonesimulator arm64 x86_64
  check_no_builder_paths "$app"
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
    "${swift_path_flags[@]}" -module-name FramebindSwiftUITwin -parse-as-library -warnings-as-errors \
    ${optimise[@]+"${optimise[@]}"} "${swift_files[@]#"$framebind_dir"/}" -o "$output"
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
  check_no_builder_paths "$bundle"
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
  check_no_builder_paths "$bundle"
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
  check_no_builder_paths "$app"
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
  check_no_builder_paths "$app"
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

# The Mac bundle's signature. With no --sign it is the ad-hoc one every route makes. With --sign it
# adds the hardened runtime; "-" stays ad hoc. codesign names a named identity in what it prints
# (`<identity>: no identity found`), so with one its output goes nowhere and the failure line names
# no log: no log of the script holds an identity's name.
sign_mac_bundle() {
  if [ "$sign_given" = 0 ]; then
    run_tool codesign codesign --force --sign - "$1"
  elif [ "$sign_identity" = - ]; then
    run_tool codesign codesign --force --sign - --options runtime "$1"
  elif ! codesign --force --sign "$sign_identity" --options runtime "$1" >/dev/null 2>&1; then
    echo "error: codesign failed (its output is not kept, as it names the identity); re-run with --sign - to test the bundle" >&2
    exit 2
  fi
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
  link_frameworks=(Metal QuartzCore AppKit Foundation CoreText ImageIO CoreGraphics)
  add_half_frameworks
  compile_gallery swiftc arm64-apple-macos14.0 "$sdk" "$archive" "$executable" "${dead_strip[@]}"
  echo "ok swiftc"
  run_tool cp cp "$framebind_dir/apple/Gallery/Info-mac.plist" "$bundle/Contents/Info.plist"
  mark_measure_build "$bundle/Contents/Info.plist"
  icon_minimum=14.0
  add_icon "$bundle/Contents/Resources" "$bundle/Contents/Info.plist" --platform macosx --target-device mac
  copy_assets "$bundle/Contents/Resources"
  check_no_builder_paths "$bundle"
  sign_mac_bundle "$bundle"
  echo "ok codesign"
  expected_minos=14.0
  check_build_version "$executable" 1
  echo "ok otool"
  if [ "$check" = 1 ]; then run_check; fi
  echo "bundle: target/apple/macos/Framebind Gallery.app"
}

if [ "$route" = mac ]; then
  build_mac
  say_measure_build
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
  say_measure_build
  exit 0
fi
if [ "$route" = sim ]; then
  build_sim
  say_measure_build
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

# Step 3: each function the header declares is defined in the archive, and the archive links no UIKit
# name iOS 16 lacks.
check_nm "$archive"
check_launch_symbols "$archive"
echo "ok nm"

# Step 4: the Swift shell, the C module and the gallery's own files in one module.
collect_gallery_swift_files
add_half_frameworks
ios_support="$sdk/System/iOSSupport"
run_tool mkdir mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
compile_gallery swiftc arm64-apple-ios16.0-macabi "$sdk" "$archive" "$executable" \
  -Fsystem "$ios_support/System/Library/Frameworks" \
  -I "$ios_support/usr/lib/swift" -L "$ios_support/usr/lib/swift"
echo "ok swiftc"

# Step 5: the bundle. The executable is in place; Info.plist, the icon and the ad-hoc signature
# follow.
run_tool cp cp "$framebind_dir/apple/Gallery/Info.plist" "$bundle/Contents/Info.plist"
mark_measure_build "$bundle/Contents/Info.plist"
add_icon "$bundle/Contents/Resources" "$bundle/Contents/Info.plist" \
  --platform macosx --ui-framework-family uikit --target-device ipad --target-device mac
copy_assets "$bundle/Contents/Resources"
check_no_builder_paths "$bundle"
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
say_measure_build
