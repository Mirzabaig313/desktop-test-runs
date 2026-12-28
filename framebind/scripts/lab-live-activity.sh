#!/usr/bin/env bash
# Tests Live Activities on iPhones in Firebase Test Lab. It builds an app and the UI tests that
# drive it (plugins/live-update/apple/lab/) in a copy of Xcode's XCTRunner.app, signs all of it ad
# hoc, zips it and prints the `gcloud firebase test ios run` command, or runs it with --run.
# Usage: lab-live-activity.sh [--app probe|plugin|gallery] [--only <test>]... [--run]
#                             [--no-build | --zip <file>] [--entry extension-main|linker-default]
#                             [--device model=<id>,version=<ios>[,locale=<id>]]...
#   --app       probe: ActivityKit alone (the default); plugin: a small app over the plugin's Swift
#               files and widget extension, with the probe beside it; gallery: the gallery that
#               `build-apple.sh ipa --release` made
#   --only      runs only this test (test03Hidden); may be repeated. It is written into the zip.
#   --run       runs the command, one device run for each --device. gcloud has to be signed in to a
#               Firebase project. Names of the project, bucket and account are masked in the output;
#               the full output is in gcloud-<app>.log in the build folder.
#   --no-build  uses the zip of the last build
#   --zip       uses this zip
#   --entry     how the probe's widget extension starts: extension-main as Xcode links it
#               (`-e _NSExtensionMain`), linker-default at Swift's own main, with which it exits at
#               once
#   --device    replaces the two default devices; may be repeated
#
# Needs Xcode; DEVELOPER_DIR names it (default: Xcode-beta). Builds in
# target/apple/live-activity-lab/, which each build empties first. A built file that holds a path
# under the home folder ends the build, unless LAB_LIVE_ACTIVITY_HOME_IS_NOBODY=1 says that the user
# name there names no person.
# Exit codes: 0 done, 1 a build step or a check failed, 2 bad arguments, else gcloud's own.
set -euo pipefail

usage() {
  echo "usage: $0 [--app probe|plugin|gallery] [--only <test>]... [--run]" \
    "[--no-build | --zip <file>] [--entry extension-main|linker-default]" \
    "[--device model=<id>,version=<ios>[,locale=<id>]]..." >&2
  exit 2
}

do_run=0
do_build=1
entry="extension-main"
subject="probe"
zip_given=""
only=()
devices=()
device_pattern='^model=[A-Za-z0-9]+(,version=[0-9]+(\.[0-9]+)*)?(,locale=[A-Za-z_]+)?$'

while [ $# -gt 0 ]; do
  case "$1" in
    --run) do_run=1 ;;
    --no-build) do_build=0 ;;
    --app)
      [ $# -ge 2 ] || usage
      case "$2" in
        probe | plugin | gallery) subject="$2" ;;
        *) usage ;;
      esac
      shift
      ;;
    --only)
      [ $# -ge 2 ] || usage
      [[ "$2" =~ ^test[A-Za-z0-9]+$ ]] || usage
      only+=("$2")
      shift
      ;;
    --zip)
      [ $# -ge 2 ] && [ -n "$2" ] || usage
      zip_given="$2"
      do_build=0
      shift
      ;;
    --entry)
      [ $# -ge 2 ] || usage
      case "$2" in
        extension-main | linker-default) entry="$2" ;;
        *) usage ;;
      esac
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
# The tests to run are written into the zip.
if [ "$do_build" -eq 0 ] && [ "${#only[@]}" -gt 0 ]; then usage; fi
if [ "${#devices[@]}" -eq 0 ]; then
  devices=("model=iphone16pro,version=18.3" "model=iphonese3,version=26.3")
fi

framebind_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode-beta.app/Contents/Developer}"
lab_dir="$framebind_dir/plugins/live-update/apple/lab"
out_dir="${framebind_dir:?}/target/apple/live-activity-lab"
products="$out_dir/Debug-iphoneos"
probe_app="$products/LiveActivityProbe.app"
built_gallery="$framebind_dir/target/apple/ios/Payload/Framebind Gallery.app"
# The apps in the zip, the one under test first.
case "$subject" in
  probe) apps=("$probe_app") test_class=LiveActivityLab timeout=5m ;;
  plugin) apps=("$products/LiveUpdateLab.app" "$probe_app") test_class=PluginActivityLab timeout=25m ;;
  gallery) apps=("$products/Framebind Gallery.app") test_class=GalleryActivityLab timeout=15m ;;
esac
runner="$products/LiveActivityLab-Runner.app"
test_bundle="$runner/PlugIns/LiveActivityLab.xctest"
xctestrun="$out_dir/LiveActivityLab.xctestrun"
archive="${zip_given:-$out_dir/live-activity-$subject.zip}"

# Runs a tool quietly, with its output in $1.log. Shows that and stops when it fails.
run_tool() {
  local label="$1"
  shift
  if ! "$@" >"$out_dir/$label.log" 2>&1; then
    echo "error: ${1##*/} failed:" >&2
    command cat "$out_dir/$label.log" >&2
    exit 1
  fi
}

check_failed() {
  echo "error: $1" >&2
  exit 1
}

# The plugin's own build steps, as an app's build uses them.
# shellcheck source=../plugins/live-update/apple/swift/build-live-activity.sh
. "$framebind_dir/plugins/live-update/apple/swift/build-live-activity.sh"

# swiftc for the iPhone with the minimum $1. Relative paths keep this Mac's folders out of the
# build.
compile() {
  local minimum="$1"
  shift
  (cd "$lab_dir" && SDKROOT="$sdk" run_tool swiftc xcrun swiftc -target "arm64-apple-ios$minimum" -sdk "$sdk" \
    -swift-version 5 -O "$@")
}

build_probe() {
  local app="$probe_app" entry_flags=()
  local extension="$app/PlugIns/LiveActivityProbeWidget.appex"
  if [ "$entry" = extension-main ]; then
    entry_flags=(-Xlinker -e -Xlinker _NSExtensionMain)
  fi
  mkdir -p "$extension"
  cp "$lab_dir/probe/app/Info.plist" "$app/Info.plist"
  cp "$lab_dir/probe/widget/Info.plist" "$extension/Info.plist"
  compile 16.2 -parse-as-library -module-name LiveActivityProbe -o "$app/LiveActivityProbe" \
    probe/app/ProbeApp.swift probe/app/SigningReport.swift probe/ProbeAttributes.swift
  compile 16.2 -parse-as-library -module-name LiveActivityProbeWidget -application-extension \
    ${entry_flags[@]+"${entry_flags[@]}"} -o "$extension/LiveActivityProbeWidget" \
    probe/widget/ProbeWidget.swift probe/ProbeAttributes.swift
}

build_plugin_app() {
  local app="${apps[0]}" file sources=() swift_files=() live_activity_flags=()
  mkdir -p "$app"
  cp "$lab_dir/plugin/Info.plist" "$app/Info.plist"
  add_live_activity_shim
  # Relative to the lab folder, where compile runs.
  for file in "${swift_files[@]}"; do sources+=("../swift/${file##*/}"); done
  for file in "$lab_dir"/plugin/*.swift; do sources+=("plugin/${file##*/}"); done
  compile 17.0 -parse-as-library -module-name LiveUpdateLab "${live_activity_flags[@]}" \
    -o "$app/LiveUpdateLab" "${sources[@]}"
  set_live_activity_key "$app/Info.plist"
  (cd "$framebind_dir" && add_live_activity_extension "$app" iphoneos "$sdk")
}

copy_gallery() {
  [ -d "$built_gallery" ] ||
    check_failed "there is no built gallery; run build-apple.sh ipa --release first"
  run_tool ditto ditto "$built_gallery" "${apps[0]}"
}

# Xcode's runner template with its placeholders filled in, and the test bundle. Like an unsigned
# Xcode build it is arm64 only and packs no XCTest framework: Test Lab's Xcode puts its own on the
# phone. With the frameworks and the arm64e part, runs end as "Infrastructure error".
build_runner() {
  local platform template key
  platform="$(xcrun --sdk iphoneos --show-sdk-platform-path)"
  template="$platform/Developer/Library/Xcode/Agents/XCTRunner.app"
  mkdir -p "$test_bundle"
  run_tool ditto ditto "$template/Info.plist" "$runner/Info.plist"
  run_tool ditto ditto "$template/PkgInfo" "$runner/PkgInfo"
  run_tool lipo xcrun lipo "$template/XCTRunner" -thin arm64 -output "$runner/LiveActivityLab-Runner"
  chmod +x "$runner/LiveActivityLab-Runner"
  for key in CFBundleExecutable CFBundleName; do
    run_tool plutil plutil -replace "$key" -string LiveActivityLab-Runner "$runner/Info.plist"
  done
  run_tool plutil plutil -replace CFBundleIdentifier -string dev.framebind.lab.liveactivity.uitests.xctrunner \
    "$runner/Info.plist"
  cp "$lab_dir/LiveActivityLab-Info.plist" "$test_bundle/Info.plist"
  compile 17.0 -parse-as-library -module-name LiveActivityLab -emit-library -Xlinker -bundle \
    -F "$platform/Developer/Library/Frameworks" -I "$platform/Developer/usr/lib" \
    -L "$platform/Developer/usr/lib" -framework XCTest -framework XCUIAutomation \
    -o "$test_bundle/LiveActivityLab" LabCase.swift LiveActivityLab.swift PluginActivityLab.swift \
    GalleryActivityLab.swift
}

# From the inside out, since a bundle's signature covers what is in it. Test Lab signs everything
# again. The entitlements are those of Xcode's runner template (get-task-allow).
sign_products() {
  local app item entitled=(--force --sign - --entitlements "$lab_dir/entitlements.plist")
  for app in "${apps[@]}"; do
    for item in "$app"/PlugIns/*.appex; do run_tool codesign codesign "${entitled[@]}" "$item"; done
    run_tool codesign codesign "${entitled[@]}" "$app"
  done
  run_tool codesign codesign --force --sign - "$test_bundle"
  run_tool codesign codesign "${entitled[@]}" "$runner"
  for item in "${apps[@]}" "$runner"; do
    run_tool codesign codesign --verify --deep --verbose "$item"
  done
}

# Format version 1, which Xcode 27 writes for a scheme with no test plan. xcodebuild fills in
# __TESTROOT__ (this file's folder) and __TESTHOST__ (the runner).
write_xctestrun() {
  local chosen="" test app products_list=""
  for test in ${only[@]+"${only[@]}"}; do chosen+="<string>$test_class/$test</string>"; done
  chosen="${chosen:-<string>$test_class</string>}"
  for app in "${apps[@]}"; do
    products_list+="<string>__TESTROOT__/Debug-iphoneos/${app##*/}</string>"
  done
  command cat >"$xctestrun" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>__xctestrun_metadata__</key>
  <dict><key>FormatVersion</key><integer>1</integer></dict>
  <key>LiveActivityLab</key>
  <dict>
    <key>BlueprintName</key><string>LiveActivityLab</string>
    <key>ProductModuleName</key><string>LiveActivityLab</string>
    <key>IsUITestBundle</key><true/>
    <key>IsXCTRunnerHostedTestBundle</key><true/>
    <key>TestBundlePath</key><string>__TESTHOST__/PlugIns/LiveActivityLab.xctest</string>
    <key>TestHostPath</key><string>__TESTROOT__/Debug-iphoneos/LiveActivityLab-Runner.app</string>
    <key>TestHostBundleIdentifier</key><string>dev.framebind.lab.liveactivity.uitests.xctrunner</string>
    <key>UITargetAppPath</key><string>__TESTROOT__/Debug-iphoneos/${apps[0]##*/}</string>
    <key>OnlyTestIdentifiers</key><array>$chosen</array>
    <key>DependentProductPaths</key>
    <array>
      $products_list
      <string>__TESTROOT__/Debug-iphoneos/LiveActivityLab-Runner.app</string>
      <string>__TESTROOT__/Debug-iphoneos/LiveActivityLab-Runner.app/PlugIns/LiveActivityLab.xctest</string>
    </array>
    <key>SystemAttachmentLifetime</key><string>keepAlways</string>
    <key>UserAttachmentLifetime</key><string>keepAlways</string>
    <key>TestingEnvironmentVariables</key><dict/>
  </dict>
</dict>
</plist>
PLIST
  run_tool plutil plutil -lint "$xctestrun"
}

build() {
  rm -rf "$out_dir"
  mkdir -p "$products"
  sdk="$(xcrun --sdk iphoneos --show-sdk-path)"
  case "$subject" in
    probe) build_probe ;;
    plugin)
      build_probe
      build_plugin_app
      ;;
    gallery) copy_gallery ;;
  esac
  build_runner
  sign_products
  write_xctestrun
  # The zip goes to another company's machine, and a path of this Mac can name its user.
  if [ "${LAB_LIVE_ACTIVITY_HOME_IS_NOBODY:-0}" != 1 ] && command grep -r -q -F -e "$HOME" "$products" "$xctestrun"; then
    echo "error: a built file holds a path under the home folder" >&2
    exit 1
  fi
  (cd "$out_dir" && run_tool zip zip -q -r -X "$archive" Debug-iphoneos LiveActivityLab.xctestrun)
}

# gcloud names the project, its bucket and the account in addresses and in error messages.
mask() {
  sed -E -e 's#(https?|gs)://[^] )]*#<address>#g' -e 's/test-lab-[A-Za-z0-9_-]+/<bucket>/g' \
    -e 's/[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+/<account>/g' \
    -e 's#(projects?)([ /:=]+|[ ]+\[)[A-Za-z0-9-]+#\1 <project>#g'
}

if [ "$do_build" -eq 1 ]; then
  build
elif [ ! -f "$archive" ]; then
  echo "error: there is no zip $archive; build it first" >&2
  exit 1
fi

cmd=(gcloud firebase test ios run --type xctest --test "$archive")
for device in "${devices[@]}"; do cmd+=(--device "$device"); done
cmd+=(
  --timeout "$timeout"
  --results-dir "framebind-live-activity-$subject-${LAB_LIVE_ACTIVITY_STAMP:-$(date +%Y-%m-%d-%H%M%S)}"
)
line="$(printf '%q ' "${cmd[@]}")"
line="${line//\\,/,}"
echo "${line% }"

if [ "$do_run" -eq 1 ]; then
  mkdir -p "$out_dir"
  if ! command -v gcloud >/dev/null 2>&1; then
    echo "error: gcloud is not installed or not on PATH" >&2
    exit 1
  fi
  "${cmd[@]}" 2>&1 | tee "$out_dir/gcloud-$subject.log" | mask
fi
