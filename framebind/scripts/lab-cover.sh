#!/usr/bin/env bash
# The privacy cover and Apple's turning glass, tested on an iPhone or in the Simulator (lab tooling, never
# shipped). It packs two builds of the gallery, one with the cover and one from a tree without it (the
# control), the glass probe (apple/Gallery/lab/cover/GlassTurnsApp.swift) and the UI test beside them
# (CoverLab.swift, GlassTurnsLab.swift) in a copy of Xcode's XCTRunner.app, as lab-iphone.sh does, with
# swiftc and no Xcode project, signs all of it ad hoc and writes the .xctestrun file.
# Usage: lab-cover.sh [--simulator] [--only <Class/test>]... <gallery .app> <control .app>
#   Both apps are build-apple.sh's (ipa --release, or sim --release for the Simulator), built with
#   apple/Gallery/lab/cover/LabSceneDelegate.swift in place of apple/Gallery/Gallery/SceneDelegate.swift;
#   the control's tree has no coversWhenInactive, so its copy goes without the line marked "cover only".
#   The script gives the control its own bundle id and name.
#   --only       packs only this test, CoverLab/test14Uncovered for one, or this class; may be repeated.
# It writes target/apple/cover-lab/cover-lab.zip, for `lab-iphone.sh --run --timeout 30m --zip <file>`, and
# for the Simulator the unpacked folder, for `xcodebuild test-without-building -xctestrun`.
# There is no film of a run: Test Lab puts none in an iPhone's results, and Xcode's own recording, which the
# Simulator makes, comes from neither phone (2026-12-27). The tests take pictures about 0.1 s apart.
# The results hold hundreds of full-size pictures: `xcresulttool export attachments`, then the readers in
# apple/Gallery/lab/cover/ (ocr.swift, read-cover.py, read-returns.py, read-times.py, read-turns.py,
# read-turn-time.py), on the rented Mac.
# DEVELOPER_DIR is the environment's, else Xcode-beta's. Paths under the home folder are not looked for:
# build on a rented Mac, whose user name names no person.
# Exit: 0 done, 1 a build step failed, 2 bad arguments.
set -euo pipefail

usage() {
  echo "usage: $0 [--simulator] [--only <Class/test>]... <gallery .app> <control .app>" >&2
  exit 2
}

sdk_name=iphoneos
only=""
while [ $# -gt 0 ]; do
  case "$1" in
    --simulator) sdk_name=iphonesimulator ;;
    --only)
      [ $# -ge 2 ] && [[ "$2" =~ ^[A-Za-z]+(/test[A-Za-z0-9]+)?$ ]] || usage
      only+="<string>$2</string>"
      shift
      ;;
    -*) usage ;;
    *) break ;;
  esac
  shift
done
[ $# -eq 2 ] && [ -d "$1" ] && [ -d "$2" ] || usage

framebind_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode-beta.app/Contents/Developer}"
lab_dir="$framebind_dir/apple/Gallery/lab"
out_dir="${framebind_dir:?}/target/apple/cover-lab"
products="$out_dir/Release-$sdk_name"
gallery="$products/Framebind Gallery.app"
control="$products/Control Gallery.app"
probe="$products/GlassTurns.app"
runner="$products/CoverLab-Runner.app"
test_bundle="$runner/PlugIns/CoverLab.xctest"
xctestrun="$out_dir/CoverLab.xctestrun"
suffix=""
if [ "$sdk_name" = iphonesimulator ]; then suffix=-simulator; fi

# Runs a tool quietly; shows its output and stops when it fails.
run_tool() {
  if ! "$@" >"$out_dir/tool.log" 2>&1; then
    echo "error: ${1##*/} failed:" >&2
    command cat "$out_dir/tool.log" >&2
    exit 1
  fi
}

# swiftc in the lab folder on relative paths, so that no path of this Mac is compiled in.
compile() {
  (cd "$lab_dir" && SDKROOT="$sdk" run_tool xcrun swiftc -target "arm64-apple-ios17.0$suffix" -sdk "$sdk" \
    -swift-version 5 -O -parse-as-library "$@")
}

set_key() { run_tool plutil -replace "$2" "$3" "$4" "$1/Info.plist"; }

copy_galleries() {
  run_tool ditto "$1" "$gallery"
  run_tool ditto "$2" "$control"
  # Without its widget extension, whose bundle id would have to follow the app's.
  rm -rf "${control:?}/PlugIns"
  set_key "$control" CFBundleIdentifier -string dev.framebind.gallery.control
  set_key "$control" CFBundleDisplayName -string "Control Gallery"
}

build_probe() {
  mkdir -p "$probe"
  cp "$lab_dir/cover/GlassTurns-Info.plist" "$probe/Info.plist"
  compile -module-name GlassTurns -o "$probe/GlassTurns" cover/GlassTurnsApp.swift
}

# As lab-iphone.sh's: Xcode's runner template with its placeholders filled in, arm64 only, with no XCTest
# framework packed for a phone.
build_runner() {
  local platform template key
  platform="$(xcrun --sdk "$sdk_name" --show-sdk-platform-path)" || exit 1
  template="$platform/Developer/Library/Xcode/Agents/XCTRunner.app"
  mkdir -p "$test_bundle"
  run_tool ditto "$template/Info.plist" "$runner/Info.plist"
  run_tool ditto "$template/PkgInfo" "$runner/PkgInfo"
  run_tool xcrun lipo "$template/XCTRunner" -thin arm64 -output "$runner/CoverLab-Runner"
  chmod +x "$runner/CoverLab-Runner"
  for key in CFBundleExecutable CFBundleName; do set_key "$runner" "$key" -string CoverLab-Runner; done
  set_key "$runner" CFBundleIdentifier -string dev.framebind.lab.cover.uitests.xctrunner
  cp "$lab_dir/GalleryLab-Info.plist" "$test_bundle/Info.plist"
  for key in CFBundleExecutable CFBundleName; do set_key "$test_bundle" "$key" -string CoverLab; done
  set_key "$test_bundle" CFBundleIdentifier -string dev.framebind.lab.cover.uitests
  compile -module-name CoverLab -emit-library -Xlinker -bundle \
    -F "$platform/Developer/Library/Frameworks" -I "$platform/Developer/usr/lib" \
    -L "$platform/Developer/usr/lib" -framework XCTest -framework XCUIAutomation \
    -o "$test_bundle/CoverLab" cover/CoverLab.swift cover/GlassTurnsLab.swift
}

# Ad hoc, from the inside out; Test Lab signs everything again.
sign_products() {
  local item entitled=(--force --sign -)
  # The Simulator starts no process with the phone's entitlement: macOS does not grant it to an ad-hoc one.
  if [ "$sdk_name" = iphoneos ]; then entitled+=(--entitlements "$lab_dir/entitlements.plist"); fi
  for item in "$gallery"/PlugIns/*.appex; do
    if [ -d "$item" ]; then run_tool codesign "${entitled[@]}" "$item"; fi
  done
  run_tool codesign --force --sign - "$test_bundle"
  for item in "$gallery" "$control" "$probe" "$runner"; do
    run_tool codesign "${entitled[@]}" "$item"
    run_tool codesign --verify --deep --verbose "$item"
  done
}

write_xctestrun() {
  local app list="" root="__TESTROOT__/Release-$sdk_name" chosen="" developer environment=""
  for app in "$gallery" "$control" "$probe" "$runner" "$test_bundle"; do
    list+="<string>$root/${app#"$products"/}</string>"
  done
  if [ -n "$only" ]; then chosen="<key>OnlyTestIdentifiers</key><array>$only</array>"; fi
  # On a phone the XCTest frameworks are where Test Lab's Xcode puts them; in the Simulator, in Xcode.
  if [ "$sdk_name" = iphonesimulator ]; then
    developer="__PLATFORMS__/iPhoneSimulator.platform/Developer"
    environment="<key>DYLD_FRAMEWORK_PATH</key>"
    environment+="<string>$developer/Library/Frameworks:$developer/Library/PrivateFrameworks</string>"
    environment+="<key>DYLD_LIBRARY_PATH</key><string>$developer/usr/lib</string>"
  fi
  command cat >"$xctestrun" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>__xctestrun_metadata__</key>
  <dict><key>FormatVersion</key><integer>1</integer></dict>
  <key>CoverLab</key>
  <dict>
    <key>BlueprintName</key><string>CoverLab</string>
    <key>ProductModuleName</key><string>CoverLab</string>
    <key>IsUITestBundle</key><true/>
    <key>IsXCTRunnerHostedTestBundle</key><true/>
    <key>TestBundlePath</key><string>__TESTHOST__/PlugIns/CoverLab.xctest</string>
    <key>TestHostPath</key><string>$root/CoverLab-Runner.app</string>
    <key>TestHostBundleIdentifier</key><string>dev.framebind.lab.cover.uitests.xctrunner</string>
    <key>UITargetAppPath</key><string>$root/Framebind Gallery.app</string>
    <key>DependentProductPaths</key><array>$list</array>
    <key>SystemAttachmentLifetime</key><string>keepNever</string>
    <key>UserAttachmentLifetime</key><string>keepAlways</string>
    $chosen
    <key>TestingEnvironmentVariables</key><dict>$environment</dict>
  </dict>
</dict>
</plist>
PLIST
  run_tool plutil -lint "$xctestrun"
}

rm -rf "$out_dir"
mkdir -p "$products"
sdk="$(xcrun --sdk "$sdk_name" --show-sdk-path)" || exit 1
copy_galleries "$1" "$2"
build_probe
build_runner
sign_products
write_xctestrun
(cd "$out_dir" && run_tool zip -q -r -X cover-lab.zip "Release-$sdk_name" CoverLab.xctestrun)
echo "target/apple/cover-lab/cover-lab.zip"
