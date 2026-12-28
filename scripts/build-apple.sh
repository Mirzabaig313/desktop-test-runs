#!/usr/bin/env bash
# Builds the gallery, or its SwiftUI twin (benchmarks/apple-swiftui), for the Apple platforms.
# Usage: build-apple.sh catalyst [--check] [<options>]   Mac Catalyst app
#        build-apple.sh mac [--check] [--sign <identity>] [<options>]   native Mac app (arm64)
#        build-apple.sh ipa [<options>]                  iPhone app, as an .ipa
#        build-apple.sh sim [<options>]                  universal simulator app, in a zip
#        build-apple.sh twin|twin-mac|twin-ipa|twin-sim [--release]   the twin for the same four
#   --release  optimised Rust and Swift
#   --check    runs the app until its first frame is presented, with BUILD_APPLE_TIMEOUT_S (20) as
#              the limit. The environment reaches the app (MTL_DEBUG_LAYER, for example).
#   --sign     signs with this identity and the hardened runtime instead of ad hoc; "-" is ad hoc
#              with the hardened runtime. Adds no secure timestamp, which notarisation needs. The
#              script never prints the identity's name.
#   --codegen forge|llvm   the codegen of the arm64 Rust libraries. Default: codegen= in
#              scripts/forge/pin.txt. The x86_64 simulator library is always built with LLVM.
#   --assets <dir>   the assets folder to put in the bundle. Default: the Android gallery's,
#              android/gallery/src/main/assets. Refused are links, names with a control character,
#              `:` or `\`, paths over 1,024 bytes, and names that APFS takes for one file.
#   --lab-https-ca <pem>   a measuring build, never one to give away: the HTTPS plugin trusts this
#              throwaway certificate for localhost:8443 alone. The version ends in "-lab-https".
#              Not with a named identity.
#
# Needs macOS and Xcode. DEVELOPER_DIR names it (default: Xcode-beta), and the machine's selected
# Xcode stays as it is.
#
# Apps and logs go to target/apple/<route's folder>/, and each route clears only its own. A finished
# app is checked for its platform and minimum version, for the header's functions in the Rust
# library, for UIKit names that iOS 16 lacks, for a privacy manifest that covers the required-reason
# APIs it links (ipa and sim), and for folder paths of the machine that built it.
#
# Exit codes: 0 passed, 1 a check failed, 2 a tool failed (the line names its log), 64 bad
# arguments. A tool's own output is never printed.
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
# The twin's routes build no Rust.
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
      # `--sign --check` is a mistake: codesign would take the option as a name.
      case "$2" in --*) usage ;; esac
      sign_given=1
      sign_identity="$2"
      shift
      ;;
    --assets)
      if [ -n "$assets_dir" ] || [ $# -lt 2 ] || [ "$twin_route" = 1 ] || [ ! -d "$2" ]; then usage; fi
      # Resolved before the script changes folder.
      assets_dir="$(cd -- "$2" && pwd)" || usage
      shift
      ;;
    --lab-https-ca)
      if [ -n "$lab_ca" ] || [ $# -lt 2 ] || [ "$twin_route" = 1 ] || [ ! -f "$2" ]; then usage; fi
      # As --assets. `--` keeps a name that starts with "-" a name.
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

# The first and the last line of a measuring build's output.
say_measure_build() {
  if [ -n "$lab_ca" ]; then echo "measure build: not for release"; fi
}
say_measure_build

framebind_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$framebind_dir"
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode-beta.app/Contents/Developer}"
export CARGO_INCREMENTAL=0

# The first `$1=value` line of scripts/forge/pin.txt, as forge-pin.sh reads it, or nothing.
pin_file="$framebind_dir/scripts/forge/pin.txt"
pin_value() {
  awk -v k="$1" '/^#/ { next } index($0, k "=") == 1 { print substr($0, length(k) + 2); exit }' "$pin_file"
}

setup_failed() {
  echo "error: $1" >&2
  exit 2
}

forge=0
forge_dir="$framebind_dir/target/forge"
forge_plugin=""
if [ "$twin_route" = 0 ]; then
  # The plugin's path stands in the pin, so --codegen forge needs one too.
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
    # The home that forge-pin.sh checks.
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
# The minimum version check_build_version expects.
expected_minos=16.0
optimise=()
if [ "$release" = 1 ]; then
  profile="release"
  optimise=(-O)
fi

# The keys Xcode writes into an iPhone app's Info.plist, as key|JSON value. They are set on a copy
# of apple/Gallery/Info.plist, which is Catalyst's.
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
# What the simulator build sets for the same keys.
sim_plist_overrides=(
  'CFBundleSupportedPlatforms|["iPhoneSimulator"]'
  'DTPlatformName|"iphonesimulator"'
)

# Apple's required-reason APIs (NSPrivacyAccessedAPIType on developer.apple.com) as a linked
# executable shows them: a symbol is a line of `nm -u`, a string a line of `strings -a`, for an
# Objective-C selector or a class found by name. Then the name and its categories without the
# NSPrivacyAccessedAPICategory prefix.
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

# UIKit names from iOS 17, which the Apple host looks up by name.
launch_symbols=(
  _UIAccessibilityTraitToggleButton
  _UIAccessibilitySpeechAttributeAnnouncementPriority
  _UIAccessibilityPriorityHigh
)

# Folder n of builder_folders gets the neutral name n of builder_names in the app. rustc takes the
# last one that fits, so the home folder comes first. A folder behind a symbolic link is listed in
# both forms, since some tools write the real path.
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

# A label such as cargo-ios names the tool before the dash and its log.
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

# Whether the cargo call for target $1 runs on forge.
on_forge() {
  [ "$forge" = 1 ] || return 1
  case "$1" in
    aarch64-apple-ios | aarch64-apple-ios-sim | aarch64-apple-ios-macabi | aarch64-apple-darwin) return 0 ;;
    *) return 1 ;;
  esac
}

# Checks once a build that the installed forge plugin is the pinned one.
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

# Checks that forge compiled every crate of the library for target $1 and prints that check's line.
# The log is forge-units$2.log.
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

# Prints "build" and "target" for each kind of rustflags in cargo's config files: those of this
# folder, of every folder above it and of cargo's home.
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

# Sets path_args and path_env, the arguments and variables that make the cargo call for target $1
# use the neutral names. Cargo reads rustflags from one source only: CARGO_ENCODED_RUSTFLAGS, else
# RUSTFLAGS, else the target's, else the build's. The flags join the caller's in the source that
# holds them, so none of the caller's is lost. A forge call sees no variable of the caller's.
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
    # The target's flags may be for another target, and then the build's hold. Only cargo knows
    # which.
    if [[ "$kinds" == *build* ]] || { ! on_forge "$1" && [ -n "${CARGO_BUILD_RUSTFLAGS+set}" ]; }; then
      setup_failed "cargo's config files set rustflags for a target and for every build, of which cargo takes one: keep one"
    fi
  fi
  # The option's own --config sets the build's flags.
  if [ "$source" != build ]; then flags+=(${lab_ca:+--cfg framebind_lab}); fi
  for flag in "${flags[@]}"; do
    list+="${list:+, }\"$(printf '%s' "$flag" | sed 's/[\\"]/\\&/g')\""
  done
  path_args=(--config "$source.rustflags=[$list]")
}

# Runs cargo for target $1 with forge's wrapper; $2 is the log label, the rest cargo's flags. LTO is
# off, which forge refuses for a staticlib. The inherited FORGE_* variables, rustflags and
# RUSTC_WORKSPACE_WRAPPER are removed: they would silently change the code forge writes.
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

# The gallery crate compiles the certificate in as DER, from the path in FRAMEBIND_LAB_HTTPS_CA.
# openssl refuses a file that holds none.
read_lab_certificate() {
  export FRAMEBIND_LAB_HTTPS_CA="$out_dir/lab-https-ca.der"
  run_tool openssl openssl x509 -in "$lab_ca" -outform DER -out "$FRAMEBIND_LAB_HTTPS_CA"
}

# Marks a measuring build in the version of Info.plist $1.
mark_measure_build() {
  local version
  if [ -z "$lab_ca" ]; then return 0; fi
  version="$(plutil -extract CFBundleShortVersionString raw -o - "$1" 2>/dev/null)" ||
    check_failed "plutil: the app's Info.plist has no CFBundleShortVersionString"
  run_tool plutil plutil -replace CFBundleShortVersionString -string "$version-lab-https" "$1"
}

# The deployment target sets the minimum version of the archive's objects.
cargo_build() {
  local target="$1"
  local flags=()
  if [ "$release" = 1 ]; then flags+=(--release); fi
  if [ -n "$lab_ca" ]; then
    # The plugin trusts a certificate only under this compiler flag. It goes through --config, since
    # a forge call gets no RUSTFLAGS. Where cargo ignores --config, place_path_flags adds it.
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

# check_build_version <executable> <platform> [<slice> [<message prefix>]]. Platforms: 1 macOS, 2
# iPhone, 6 Mac Catalyst, 7 simulator. The minimum is expected_minos.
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

# Sets archive to the gallery's library for the target. Cargo runs in this folder, so a relative
# CARGO_TARGET_DIR is below it.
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

# Checks that archive $1 defines each function the header declares. $2 ends the logs' names.
check_nm() {
  local names name
  names="$(awk '
    /^[a-z][a-z0-9_ ]* \**framebind_host_[a-z_]+\(/ {
      match($0, /framebind_host_[a-z_]+\(/)
      print substr($0, RSTART, RLENGTH - 1)
    }
  ' "$header")"
  if [ -z "$names" ]; then check_failed "the header declares no framebind_host_ function"; fi
  # Xcode's nm cannot read the LLVM bitcode objects of Rust's std and exits 1 with the rest of the
  # table complete, so its status says nothing. A table with no defined text symbol is a tool
  # failure. Mangled names can contain these words, so a name must be the whole third field.
  nm -gU "$1" >"$out_dir/nm${2:-}.log" 2>"$out_dir/nm-err${2:-}.log" || true
  if ! awk '$2 == "T" { found = 1 } END { exit !found }' "$out_dir/nm${2:-}.log"; then tool_failed "nm-err${2:-}"; fi
  for name in $names; do
    if ! awk -v symbol="_$name" '$3 == symbol { found = 1 } END { exit !found }' "$out_dir/nm${2:-}.log"; then
      check_failed "nm: $name is not defined in the archive"
    fi
  done
}

# A static reference to a symbol that iOS 16 lacks stops the app at launch, so the host finds these
# with dlsym. The archive is read and not the app, where Swift may link them weakly behind
# #available. nm's status says nothing here either.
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

# Empties the route's folder $1 and removes the other paths given, then sets rel_out and out_dir.
# Not for the catalyst route, whose folder also holds the twin's.
clear_route_folder() {
  rel_out="${1:?}"
  shift
  # An empty framebind_dir stops the script before the rm.
  out_dir="${framebind_dir:?}/$rel_out"
  if ! { rm -rf "$out_dir" "$@" && mkdir -p "$out_dir"; } 2>/dev/null; then
    echo "error: mkdir failed ($rel_out)" >&2
    exit 2
  fi
}

if [ -z "$assets_dir" ] && [ -d "$framebind_dir/android/gallery/src/main/assets" ]; then
  assets_dir="$framebind_dir/android/gallery/src/main/assets"
fi

# The number of entries of type $2 (f or d) below folder $1, counted by NUL so no name splits.
count_entries() {
  find "$1" -mindepth 1 -type "$2" -print0 | tr -dc '\000' | wc -c | tr -d ' '
}

# Copies the assets folder into $1 as assets/ after checking its paths. Runs before the signature,
# which seals the files.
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
  # -X leaves extended attributes behind. codesign refuses a bundle with some of them.
  run_tool cp cp -R -X "$assets_dir/." "$dest"
  # Two names that APFS takes for one land as one file, and then the counts differ.
  if [ "$(count_entries "$assets_dir" f)" != "$(count_entries "$dest" f)" ] ||
    [ "$(count_entries "$assets_dir" d)" != "$(count_entries "$dest" d)" ]; then
    check_failed "$route: two assets paths that are one file in the bundle"
  fi
  echo "ok assets"
}

# The iPhone family's and Catalyst's. The mac route sets its own. The Rust library's image decoder
# needs ImageIO and CoreGraphics.
link_frameworks=(Metal QuartzCore UIKit Foundation ImageIO CoreGraphics)

# Adds the frameworks that the plugins' Apple halves name in their Cargo.toml, under
# [package.metadata.framebind.apple]: a static library's own link line does not reach swiftc's link.
# Each list must stand on one line. Any other form fails, since a missing framework may show only
# when the app runs. A measuring build's certificate also needs Security.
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

add_framework() {
  case " ${link_frameworks[*]} " in
    *" $1 "*) ;;
    *) link_frameworks+=("$1") ;;
  esac
}

# A forge library has no LTO, so it carries unused parts of std and objc2, and their required-reason
# APIs with them. The linker drops what the app cannot reach.
dead_strip=(-Xlinker -dead_strip)

# shellcheck source=../plugins/live-update/apple/swift/build-live-activity.sh
source "$framebind_dir/plugins/live-update/apple/swift/build-live-activity.sh"

# Keeps the repository's path out of Swift code: #file becomes the module and the file's name, and
# debug information gets the neutral name. A debug build also writes a source's path as given into
# an actor's checks, so swiftc runs in the repository's root and gets relative paths.
swift_path_flags=(-enable-upcoming-feature ConciseMagicFile)
for index in "${!builder_folders[@]}"; do
  if [ "${builder_names[index]}" = /src ]; then
    swift_path_flags+=(-file-prefix-map "${builder_folders[index]}=/src")
  fi
done

# compile_gallery <log label> <target> <sdk> <archive> <output> [<swiftc flags>...]. A caller that
# needs SDKROOT sets it in front of the call.
compile_gallery() {
  local label="$1" target="$2" sdk_path="$3" gallery_archive="$4" output="$5" framework
  shift 5
  # The linker notes the archive's path for a debugger, less this folder.
  local framework_flags=(-Xlinker -oso_prefix -Xlinker "${gallery_archive%/*/*/*}/")
  for framework in "${link_frameworks[@]}"; do framework_flags+=(-framework "$framework"); done
  run_tool "$label" xcrun swiftc -target "$target" -sdk "$sdk_path" "$@" -I "$ffi_dir" "${swift_path_flags[@]}" \
    -module-name Gallery -parse-as-library -warnings-as-errors -D FRAMEBIND_LAB ${optimise[@]+"${optimise[@]}"} \
    "${swift_files[@]#"$framebind_dir"/}" "$gallery_archive" "${framework_flags[@]}" -lobjc \
    -o "$output"
}

# Sets swift_files: the shell's Common/ part, its platform part $1 (iOS by default) and the
# gallery's own files $2 (apple/Gallery/Gallery by default). They form one module, Gallery, the name
# that Info.plist's scene delegate class carries.
collect_gallery_swift_files() {
  local part="${1:-iOS}" gallery_dir="${2:-apple/Gallery/Gallery}" file
  swift_files=()
  for file in "$framebind_dir/$shell_dir"/Common/*.swift "$framebind_dir/$shell_dir/$part"/*.swift \
    "$framebind_dir/$gallery_dir"/*.swift; do
    if [ -f "$file" ]; then swift_files+=("$file"); fi
  done
  if [ ${#swift_files[@]} -eq 0 ]; then check_failed "no Swift files"; fi
}

# Fails when a file of bundle $1 holds one of builder_folders, as it is or with a file URL's %20.
# Files are read as bytes. A folder of one name (/root) is looked for with the slash after it, since
# other words can begin that way. The message names the file, not the path.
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
  # Without SDKROOT the link step uses the macOS sysroot, and clang warns about it.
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

icon_minimum=16.0

# Where actool's partial plist names the icon. write_iphone_plist sets the key inside CFBundleIcons,
# the only place Xcode 27's actool writes it for an iPhone and the simulator.
icon_name_key=CFBundleIconName

# add_icon <resources folder> <plist> <actool's platform arguments>...: compiles the asset catalog
# and merges the icon's keys into the plist. actool exits 0 without an Assets.car when the catalog
# holds no image for the platform, so both are checked after the merge.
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

# write_iphone_plist <app> <iphoneos or iphonesimulator> <source plist> [gallery]. For the gallery
# it adds the icon, the Live Activities key and a measuring build's version.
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

# Sets declared_categories to the categories that privacy manifest $1 declares with a reason,
# without the prefix, each between spaces. App Store Connect refuses a value that is not Apple's, so
# an unknown one fails here.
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

# Whether executable $1 (slice $2; $3 ends the logs' names) calls fstat only from functions that
# stay linked whatever our code does: std's backtrace printer and the lookups of the system's
# version in std and objc2. No reason of Apple's fits those lookups, which read SystemVersion.plist
# when the sysctl fails, and always in the simulator. In a debug build objc2's version_from_plist
# and the wrapper std::fs::read are functions of their own, so their callers are checked too. An
# executable without a caller or without symbols fails.
#
# It sees direct calls only: not a function held as a pointer, and not a call that otool shows as a
# bare address. It reads the two sections that hold Rust and Swift code, and a third one fails.
keeps_known_fstat() {
  local suffix="$3" arch_flags=() section kept=0
  if [ -n "${2:-}" ]; then arch_flags=(-arch "$2"); fi
  # The flag 0x80000000 marks a section that holds only instructions.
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

# Fails when executable $1 (slice $2) names a required-reason API whose category is not in
# declared_categories. $3 is `extension` for the widget extension. The file-timestamp category
# covers only fstat from the callers that keeps_known_fstat allows: another file-time API needs a
# reason of its own. A name reached through dlsym is not seen.
check_required_reasons() {
  local suffix="${3:+-$3}${2:+-$2}" arch_flags=() entry where name categories category log covered known missing=""
  local prefix=NSPrivacyAccessedAPICategory manifest=PrivacyInfo.xcprivacy
  if [ -n "${3:-}" ]; then manifest="the widget extension has no privacy manifest"; fi
  if [ -n "${2:-}" ]; then arch_flags=(-arch "$2"); fi
  run_tool "nm-undefined$suffix" nm ${arch_flags[@]+"${arch_flags[@]}"} -u "$1"
  run_tool "strings$suffix" strings ${arch_flags[@]+"${arch_flags[@]}"} -a "$1"
  # Every app imports symbols and holds strings, so an empty table means the tool read nothing.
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

# Puts the privacy manifest at the root of bundle $1 and checks it against the executable, whose
# slices are the other arguments.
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

# Builds and signs the widget extension in app $1 for platform $2 and checks each slice (the other
# arguments). It has no privacy manifest and the app's does not cover it, so no category counts as
# declared.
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

# Joins the simulator slices $1-arm64 and $1-x86_64 into the executable and removes them.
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
  # ditto would add ._ files for extended attributes inside the signed .app.
  run_tool ditto ditto -c -k --keepParent --norsrc --noextattr "$app" "$out_dir/Framebind Gallery.zip"
  echo "ok zip"
  echo "sim: $rel_out/Framebind Gallery.zip"
}

twin_dir="benchmarks/apple-swiftui"

collect_twin_swift_files() {
  local file
  swift_files=()
  for file in "$framebind_dir/$twin_dir"/Sources/*.swift; do
    if [ -f "$file" ]; then swift_files+=("$file"); fi
  done
  if [ ${#swift_files[@]} -eq 0 ]; then check_failed "no Swift files"; fi
}

# compile_twin <log label> <target> <sdk> <output> [<swiftc flags>...]. A caller that needs SDKROOT
# sets it in front of the call.
compile_twin() {
  local label="$1" target="$2" sdk_path="$3" output="$4"
  shift 4
  run_tool "$label" xcrun swiftc -target "$target" -sdk "$sdk_path" "$@" \
    "${swift_path_flags[@]}" -module-name FramebindSwiftUITwin -parse-as-library -warnings-as-errors \
    ${optimise[@]+"${optimise[@]}"} "${swift_files[@]#"$framebind_dir"/}" -o "$output"
}

# The logs go to a folder of their own inside the gallery's, so neither route clears the other's.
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

# The minimum is macOS 13.0, the lowest with NavigationSplitView, Layout and the grouped Form style.
# A macOS 14 target would deprecate the one-argument onChange that the twin uses.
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
  # No ._ files inside the signed .app, as in the sim route.
  run_tool ditto ditto -c -k --keepParent --norsrc --noextattr "$app" "$out_dir/Framebind SwiftUI Twin.zip"
  echo "ok zip"
  echo "sim: $rel_out/Framebind SwiftUI Twin.zip"
}

# Runs the executable with --check. macOS has no timeout command, so the script waits and kills.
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

# codesign names the identity in its messages, so with a named one its output goes nowhere.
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

# This folder also holds the twin's bundle and logs, which stay.
if ! { mkdir -p "$out_dir" && rm -rf "$bundle" "$out_dir"/*.log; } 2>/dev/null; then
  echo "error: mkdir failed ($rel_out)" >&2
  exit 2
fi

sdk="$(xcrun --sdk macosx --show-sdk-path 2>"$out_dir/xcrun.log")" || tool_failed xcrun
echo "ok sdk"

cargo_build aarch64-apple-ios-macabi cargo
find_archive aarch64-apple-ios-macabi
echo "ok cargo"

check_nm "$archive"
check_launch_symbols "$archive"
echo "ok nm"

collect_gallery_swift_files
add_half_frameworks
ios_support="$sdk/System/iOSSupport"
run_tool mkdir mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
compile_gallery swiftc arm64-apple-ios16.0-macabi "$sdk" "$archive" "$executable" \
  -Fsystem "$ios_support/System/Library/Frameworks" \
  -I "$ios_support/usr/lib/swift" -L "$ios_support/usr/lib/swift"
echo "ok swiftc"

run_tool cp cp "$framebind_dir/apple/Gallery/Info.plist" "$bundle/Contents/Info.plist"
mark_measure_build "$bundle/Contents/Info.plist"
add_icon "$bundle/Contents/Resources" "$bundle/Contents/Info.plist" \
  --platform macosx --ui-framework-family uikit --target-device ipad --target-device mac
copy_assets "$bundle/Contents/Resources"
check_no_builder_paths "$bundle"
run_tool codesign codesign --force --sign - "$bundle"
echo "ok codesign"

check_build_version "$executable" 6
echo "ok otool"

if [ "$check" = 1 ]; then run_check; fi

cargo_build aarch64-apple-ios cargo-ios
echo "ok cargo-ios"

echo "bundle: $rel_out/Framebind Gallery.app"
say_measure_build
