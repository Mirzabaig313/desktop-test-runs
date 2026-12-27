#!/usr/bin/env bash
# The release gallery on Firebase Test Lab iPhones (lab tooling, never shipped).
# It puts the gallery that `build-apple.sh ipa --release` made beside a UI test
# (apple/Gallery/lab/GalleryLab.swift) in a copy of Xcode's XCTRunner.app, built with swiftc and no
# Xcode project, signs all of it ad hoc, writes the .xctestrun file, zips them, and prints the
# `gcloud firebase test ios run` command. With --run it runs that command: one device run per
# --device.
# Usage: lab-iphone.sh [--run] [--zip <file>] [--only <test>]... [--timeout <minutes>m]
#                      [--device model=<id>,version=<ios>]...
#   --run        runs the printed command. It needs a gcloud signed in to a Firebase project; the
#                script reads and prints neither, and masks the addresses, bucket, project and
#                account in what gcloud prints. gcloud's own output is kept in gcloud.log in the
#                build folder, which git ignores.
#   --zip        uses this zip, built on another Mac, and builds nothing.
#   --timeout    ends the run after this long (15m); Test Lab allows 45m on an iPhone.
#   --only       runs only this test (test2Glass); may be repeated. It is written into the zip.
#   --device     replaces the default device; may be repeated.
# LAB_IPHONE_HOME_IS_NOBODY=1 lets a built file hold a path under the home folder, which else ends the
# build: only for a rented Mac, whose user name names no person.
# Everything is built in target/apple/gallery-lab/, which each build empties first.
# DEVELOPER_DIR is the environment's, else Xcode-beta's; the selected Xcode is not changed.
# Exit: 0 done, 1 a build step or a check failed, 2 bad arguments, else gcloud's own exit code.
set -euo pipefail

usage() {
  echo "usage: $0 [--run] [--zip <file>] [--only <test>]... [--timeout <minutes>m]" \
    "[--device model=<id>,version=<ios>]..." >&2
  exit 2
}

do_run=0
zip_given=""
timeout=15m
only=()
devices=()
device_pattern='^model=[A-Za-z0-9]+(,version=[0-9]+(\.[0-9]+)*)?$'

while [ $# -gt 0 ]; do
  case "$1" in
    --run) do_run=1 ;;
    --zip)
      [ $# -ge 2 ] && [ -n "$2" ] || usage
      zip_given="$2"
      shift
      ;;
    --timeout)
      [ $# -ge 2 ] && [[ "$2" =~ ^[1-9][0-9]?m$ ]] || usage
      timeout="$2"
      shift
      ;;
    --only)
      [ $# -ge 2 ] || usage
      [[ "$2" =~ ^test[A-Za-z0-9]+$ ]] || usage
      only+=("$2")
      shift
      ;;
    --device)
      [ $# -ge 2 ] || usage
      if [[ ! "$2" =~ $device_pattern ]]; then
        echo "error: --device takes model=<id> or model=<id>,version=<ios>, such as model=iphonese3,version=26.3" >&2
        exit 2
      fi
      devices+=("$2")
      shift
      ;;
    *) usage ;;
  esac
  shift
done
if [ -n "$zip_given" ] && [ "${#only[@]}" -gt 0 ]; then usage; fi
if [ "${#devices[@]}" -eq 0 ]; then devices=("model=iphone16pro,version=18.3"); fi

framebind_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode-beta.app/Contents/Developer}"
lab_dir="$framebind_dir/apple/Gallery/lab"
host_dir="$framebind_dir/apple/FramebindHost/Sources"
out_dir="${framebind_dir:?}/target/apple/gallery-lab"
built_app="$framebind_dir/target/apple/ios/Payload/Framebind Gallery.app"
products="$out_dir/Release-iphoneos"
app="$products/Framebind Gallery.app"
runner="$products/GalleryLab-Runner.app"
test_bundle="$runner/PlugIns/GalleryLab.xctest"
xctestrun="$out_dir/GalleryLab.xctestrun"
archive="${zip_given:-$out_dir/gallery-lab.zip}"

# Runs a tool quietly; shows its output and stops when it fails.
run_tool() {
  if ! "$@" >"$out_dir/tool.log" 2>&1; then
    echo "error: ${1##*/} failed:" >&2
    command cat "$out_dir/tool.log" >&2
    exit 1
  fi
}

# Xcode's runner template with its placeholders filled in, and the test bundle. As in an unsigned
# Xcode build, the runner is arm64 only and packs no XCTest framework: it loads the ones Test Lab's
# own Xcode puts on the phone. swiftc runs in the framework's folder on relative paths, so that no
# path of the building Mac is compiled in. The shell's FontDiscovery.swift is compiled in too: the
# test asks CoreText what the shell asks.
build_runner() {
  local platform template key sdk
  platform="$(xcrun --sdk iphoneos --show-sdk-platform-path)" || exit 1
  sdk="$(xcrun --sdk iphoneos --show-sdk-path)" || exit 1
  template="$platform/Developer/Library/Xcode/Agents/XCTRunner.app"
  mkdir -p "$test_bundle"
  run_tool ditto "$template/Info.plist" "$runner/Info.plist"
  run_tool ditto "$template/PkgInfo" "$runner/PkgInfo"
  run_tool xcrun lipo "$template/XCTRunner" -thin arm64 -output "$runner/GalleryLab-Runner"
  chmod +x "$runner/GalleryLab-Runner"
  for key in CFBundleExecutable CFBundleName; do
    run_tool plutil -replace "$key" -string GalleryLab-Runner "$runner/Info.plist"
  done
  run_tool plutil -replace CFBundleIdentifier -string dev.framebind.lab.gallery.uitests.xctrunner \
    "$runner/Info.plist"
  cp "$lab_dir/GalleryLab-Info.plist" "$test_bundle/Info.plist"
  (cd "$framebind_dir" && SDKROOT="$sdk" run_tool xcrun swiftc \
    -target "arm64-apple-ios17.0" -sdk "$sdk" -swift-version 5 -O \
    -parse-as-library -module-name GalleryLab -emit-library -Xlinker -bundle \
    -I "${host_dir#"$framebind_dir"/}/FramebindHostFFI/include" \
    -F "$platform/Developer/Library/Frameworks" -I "$platform/Developer/usr/lib" \
    -L "$platform/Developer/usr/lib" -framework XCTest -framework XCUIAutomation \
    -o "$test_bundle/GalleryLab" apple/Gallery/lab/GalleryLab.swift \
    apple/FramebindHost/Sources/FramebindHost/Common/FontDiscovery.swift)
}

# Ad hoc: Test Lab signs everything again with its own certificate. From the inside out, since a
# bundle's signature covers what is in it. The entitlements are the ones of Xcode's runner template
# (get-task-allow), on the bundles that run as a process.
sign_products() {
  local item entitled=(--force --sign - --entitlements "$lab_dir/entitlements.plist")
  for item in "$app"/PlugIns/*.appex; do
    if [ -d "$item" ]; then run_tool codesign "${entitled[@]}" "$item"; fi
  done
  run_tool codesign "${entitled[@]}" "$app"
  run_tool codesign --force --sign - "$test_bundle"
  run_tool codesign "${entitled[@]}" "$runner"
  for item in "$app" "$runner"; do
    run_tool codesign --verify --deep --verbose "$item"
  done
}

# Format version 1, the form Xcode 27 writes for a scheme with no test plan. xcodebuild puts its own
# folders in for __TESTROOT__ (the folder of this file) and __TESTHOST__ (the runner).
write_xctestrun() {
  local chosen="" test
  for test in ${only[@]+"${only[@]}"}; do chosen+="<string>GalleryLab/$test</string>"; done
  if [ -n "$chosen" ]; then chosen="<key>OnlyTestIdentifiers</key><array>$chosen</array>"; fi
  command cat >"$xctestrun" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>__xctestrun_metadata__</key>
  <dict><key>FormatVersion</key><integer>1</integer></dict>
  <key>GalleryLab</key>
  <dict>
    <key>BlueprintName</key><string>GalleryLab</string>
    <key>ProductModuleName</key><string>GalleryLab</string>
    <key>IsUITestBundle</key><true/>
    <key>IsXCTRunnerHostedTestBundle</key><true/>
    <key>TestBundlePath</key><string>__TESTHOST__/PlugIns/GalleryLab.xctest</string>
    <key>TestHostPath</key><string>__TESTROOT__/Release-iphoneos/GalleryLab-Runner.app</string>
    <key>TestHostBundleIdentifier</key><string>dev.framebind.lab.gallery.uitests.xctrunner</string>
    <key>UITargetAppPath</key><string>__TESTROOT__/Release-iphoneos/Framebind Gallery.app</string>
    <key>DependentProductPaths</key>
    <array>
      <string>__TESTROOT__/Release-iphoneos/Framebind Gallery.app</string>
      <string>__TESTROOT__/Release-iphoneos/GalleryLab-Runner.app</string>
      <string>__TESTROOT__/Release-iphoneos/GalleryLab-Runner.app/PlugIns/GalleryLab.xctest</string>
    </array>
    <key>SystemAttachmentLifetime</key><string>keepAlways</string>
    <key>UserAttachmentLifetime</key><string>keepAlways</string>
    $chosen
    <key>TestingEnvironmentVariables</key><dict/>
  </dict>
</dict>
</plist>
PLIST
  run_tool plutil -lint "$xctestrun"
}

build() {
  if [ ! -d "$built_app" ]; then
    echo "error: there is no built gallery; run build-apple.sh first ipa --release" >&2
    exit 1
  fi
  rm -rf "$out_dir"
  mkdir -p "$products"
  run_tool ditto "$built_app" "$app"
  build_runner
  sign_products
  write_xctestrun
  # The zip goes to another company's machine: a path of this Mac would carry its user's name. The
  # Rust library holds such paths (the panic places of the crates it is built from).
  if [ "${LAB_IPHONE_HOME_IS_NOBODY:-0}" != 1 ] && command grep -r -q -F -e "$HOME" "$products" "$xctestrun"; then
    echo "error: a built file holds a path under the home folder" >&2
    exit 1
  fi
  (cd "$out_dir" && run_tool zip -q -r -X "$archive" "Release-iphoneos" GalleryLab.xctestrun)
}

# What gcloud prints names the project, its bucket and the account: in the addresses, and, for an
# error, in the sentence. A path under the home folder names the user.
mask() {
  sed -E -e "s#$HOME#~#g" -e 's#(https?|gs)://[^] )]*#<address>#g' -e 's/test-lab-[A-Za-z0-9_-]+/<bucket>/g' \
    -e 's/[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+/<account>/g' \
    -e "s#([Pp]rojects?(Id|_id)?)[][ /:=\"']+[A-Za-z0-9-]+#\1 <project>#g"
}

mkdir -p "$out_dir"
if [ -z "$zip_given" ]; then
  build
elif [ ! -f "$archive" ]; then
  echo "error: there is no zip $archive" >&2
  exit 1
fi

cmd=(gcloud firebase test ios run --type xctest --test "$archive")
for device in "${devices[@]}"; do cmd+=(--device "$device"); done
cmd+=(--timeout "$timeout" --results-dir "framebind-gallery-${LAB_IPHONE_STAMP:-$(date +%Y-%m-%d-%H%M%S)}")
line="$(printf '%q ' "${cmd[@]}")"
line="${line//\\,/,}"
# Unquoted, the shell reads ~ as the home folder again, so the command still runs.
tilde='~'
line="${line//"$HOME"/$tilde}"
echo "${line% }"

if [ "$do_run" -eq 1 ]; then
  if ! command -v gcloud >/dev/null 2>&1; then
    echo "error: gcloud is not installed or not on PATH" >&2
    exit 1
  fi
  "${cmd[@]}" 2>&1 | tee "$out_dir/gcloud.log" | mask
fi
