#!/usr/bin/env bash
# Builds a stand-in iPhone app with the functions of build-live-activity.sh, for an iPhone and for the
# simulator, and checks what they promise, the refusals too. It runs nothing on a device and starts no
# app. It writes to target/apple/live-update/build/, which it empties first.
# DEVELOPER_DIR is the environment's, else Xcode-beta's; the selected Xcode is not changed.
# Usage: build-live-activity-test.sh
# Exit: 0 every check passed, 1 one failed.
set -euo pipefail

framebind_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../../.." && pwd)"
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode-beta.app/Contents/Developer}"
out_dir="${framebind_dir:?}/target/apple/live-update/build"
cd "$framebind_dir"

run_tool() {
  local label="$1"
  shift
  if ! "$@" >"$out_dir/$label.log" 2>&1; then
    echo "error: $label failed:" >&2
    cat "$out_dir/$label.log" >&2
    exit 1
  fi
}

check_failed() {
  echo "error: $1" >&2
  exit 1
}

# shellcheck source=build-live-activity.sh disable=SC1091
source plugins/live-update/apple/swift/build-live-activity.sh

# Runs the check $2... in a shell of its own, and wants it refused with the message $1.
refused() {
  local wanted="$1" said
  shift
  if said="$("$@" 2>&1)"; then check_failed "accepted, not refused: $wanted"; fi
  if ! grep -qF "$wanted" <<<"$said"; then check_failed "refused with '$said', not '$wanted'"; fi
  echo "ok refused: $wanted"
}

write_sources() {
  cat >"$out_dir/App.swift" <<'SWIFT'
import UIKit

@main
final class AppDelegate: UIResponder, UIApplicationDelegate {}
SWIFT
  cat >"$out_dir/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDisplayName</key><string>Stand-in</string>
  <key>CFBundleExecutable</key><string>StandIn</string>
  <key>CFBundleIdentifier</key><string>dev.framebind.standin</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>1.2</string>
  <key>CFBundleVersion</key><string>3</string>
  <key>MinimumOSVersion</key><string>16.0</string>
</dict>
</plist>
PLIST
}

# The stand-in app for the platform $1, its slice $2 only.
build_app() {
  local platform="$1" slice="$2" suffix="" sdk app="$out_dir/$1/StandIn.app"
  if [ "$platform" = iphonesimulator ]; then suffix="-simulator"; fi
  sdk="$(xcrun --sdk "$platform" --show-sdk-path)"
  mkdir -p "$app"
  swift_files=("$out_dir/App.swift")
  live_activity_flags=()
  add_live_activity_shim
  SDKROOT="$sdk" run_tool "swiftc-app-$platform" xcrun swiftc -target "$slice-apple-ios16.0$suffix" \
    -sdk "$sdk" -module-name StandIn -parse-as-library -warnings-as-errors \
    "${live_activity_flags[@]}" "${swift_files[@]}" -Xlinker -dead_strip -o "$app/StandIn"
  check_live_activity_load "$app/StandIn" "$slice"
  cp "$out_dir/Info.plist" "$app/Info.plist"
  set_live_activity_key "$app/Info.plist"
  add_live_activity_extension "$app" "$platform" "$sdk"
  run_tool codesign-app codesign --force --sign - "$app"
  run_tool codesign-app-verify codesign --verify --deep --strict "$app"
  echo "ok $platform"
}

check_plist() {
  local plist="$out_dir/iphoneos/StandIn.app/PlugIns/FramebindLiveUpdate.appex/Info.plist" pair
  for pair in CFBundleIdentifier=dev.framebind.standin.liveupdate CFBundleVersion=3 \
    CFBundleShortVersionString=1.2 CFBundleDisplayName=Stand-in MinimumOSVersion=16.1 \
    NSExtension.NSExtensionPointIdentifier=com.apple.widgetkit-extension; do
    if [ "$(plutil -extract "${pair%%=*}" raw -o - "$plist")" != "${pair#*=}" ]; then
      check_failed "the extension's Info.plist: not $pair"
    fi
  done
  if [ "$(plutil -extract NSSupportsLiveActivities raw -o - \
    "$out_dir/iphoneos/StandIn.app/Info.plist")" != true ]; then
    check_failed "the app's Info.plist: no NSSupportsLiveActivities"
  fi
  echo "ok plist"
}

# What the checks are for: a program that starts in its own main, and one that loads the frameworks.
check_refusals() {
  local sdk extension="$out_dir/iphoneos/StandIn.app/PlugIns/FramebindLiveUpdate.appex"
  sdk="$(xcrun --sdk iphoneos --show-sdk-path)"
  refused "starts at 'its own main', not at _NSExtensionMain" \
    check_extension_entry "$out_dir/iphoneos/StandIn.app/StandIn" arm64
  refused "ActivityKit is not loaded weakly" \
    check_live_activity_load "$extension/FramebindLiveUpdate" arm64
  printf 'import SwiftUI\nimport WidgetKit\nprint(Color.red, WidgetCenter.shared)\n' >"$out_dir/main.swift"
  SDKROOT="$sdk" run_tool swiftc-loads xcrun swiftc -target arm64-apple-ios16.0 -sdk "$sdk" \
    -Xlinker -needed_framework -Xlinker WidgetKit -Xlinker -weak_framework -Xlinker ActivityKit \
    "$out_dir/main.swift" -o "$out_dir/loads"
  refused "the app loads WidgetKit" check_live_activity_load "$out_dir/loads" arm64
}

rm -rf "$out_dir"
mkdir -p "$out_dir"
write_sources
build_app iphoneos arm64
build_app iphonesimulator arm64
build_app iphonesimulator x86_64
check_plist
check_refusals
echo "live activity build: ok"
