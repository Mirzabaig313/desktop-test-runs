#!/usr/bin/env bash
# Tests build-apple.sh's argument handling and its decisions on stub tools and recorded output,
# with no Xcode, Cargo or window. The tree, the stubs and the helpers are in
# build-apple-test-support.sh; build-apple-plugins-test.sh holds the cases of the plugins' Apple halves,
# the Live Activity and the measure build.
# Usage: scripts/build-apple-test.sh (exits non-zero when a case fails)
set -euo pipefail

# shellcheck source=build-apple-test-support.sh
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/build-apple-test-support.sh"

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
want="xcrun cargo nm nm xcrun xcrun codesign otool cargo "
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
  "-module-name" "Gallery" "-parse-as-library" "-D" "FRAMEBIND_LAB" "$ffi" \
  "$shell_files/Common/HostLog.swift" "$shell_files/Common/HostSession.swift" \
  "$shell_files/iOS/HostView.swift" "$shell_files/iOS/HostSceneDelegate.swift" \
  "apple/Gallery/Gallery/AppDelegate.swift" "apple/Gallery/Gallery/SceneDelegate.swift" \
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
if [ "$(tools_of)" != "xcrun cargo nm nm xcrun xcrun codesign otool FramebindGallery cargo " ]; then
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
if [ "$(tools_of)" != "xcrun cargo nm nm xcrun xcrun codesign otool FramebindGallery " ]; then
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
  "${twin#"$fb"/}/Sources/TwinApp.swift" "${twin#"$fb"/}/Sources/HomePage.swift" "${twin#"$fb"/}/Sources/ListPage.swift" \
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
# case, $2 is the plist, $3 the CFBundleSupportedPlatforms value (JSON) and $4 the DTPlatformName;
# $5 is the CFBundleName (the gallery's by default) and $6 the CFBundleIconName, which the real
# actool writes inside CFBundleIcons for these platforms (AppIcon by default, "missing" for a
# bundle with no icon).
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
  expect_plist_key "$label" "$plist" CFBundleName "${5:-Gallery}" raw
  expect_plist_key "$label" "$plist" CFBundleIcons.CFBundlePrimaryIcon.CFBundleIconName "${6:-AppIcon}" raw
}

# plutil: the keys are set, then the file is checked, then the bundle is signed. $1 labels the
# case and $2 is the bundle.
expect_lint_after_keys() {
  local plutil_lines lint_line sign_line last_replace
  plutil_lines="$(printf '%s\n' "$calls" | awk -F'|' '{ print NR "|" $1 "|" $5 }' | command grep '|plutil|' || true)"
  # The app's own plist and signature: the widget extension inside it has a plist and a signature too.
  plutil_lines="$(printf '%s\n' "$plutil_lines" | command grep -F -- " $2/Info.plist" || true)"
  lint_line="$(printf '%s\n' "$plutil_lines" | command grep -F -- "-lint $2/Info.plist" | cut -d'|' -f1 || true)"
  sign_line="$(printf '%s\n' "$calls" | awk -F'|' -v want="--force --sign - $2" '$1 == "codesign" && $5 == want { print NR }')"
  last_replace="$(printf '%s\n' "$plutil_lines" | command grep -F -- "-replace" | tail -n 1 | cut -d'|' -f1 || true)"
  if [ -z "$lint_line" ] || [ -z "$last_replace" ] || [ "$last_replace" -ge "$lint_line" ] || [ "$lint_line" -ge "$sign_line" ]; then
    fail "$1: plutil -lint is not between the keys and codesign ($plutil_lines)"
  fi
}

# --- ipa: the iPhone build packed into an .ipa, signed ad hoc, never run -------------------------
reset_stubs
# The steps of the widget extension, before the app's signature: swiftc for each slice, lipo, otool
# twice for each slice, the signature and its check, then otool, nm and strings for each slice.
ipa_extension="xcrun xcrun xcrun xcrun codesign codesign otool nm strings "
sim_extension="xcrun xcrun xcrun xcrun xcrun xcrun xcrun codesign codesign otool nm strings otool nm strings "
kept_line="kept undeclared: _fstat (no reason of Apple's list fits the two version lookups, and its callers stay linked)"
shared_plist_kept="$work/shared-plist.kept"
cp "$fb/apple/Gallery/Info.plist" "$shared_plist_kept"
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
want="xcrun cargo nm nm xcrun xcrun xcrun nm strings otool otool otool ${ipa_extension}codesign otool zip "
if [ "$(tools_of | sed 's/plutil //g')" != "$want" ]; then fail "ipa order: '$(tools_of)', expected '$want' with plutil"; fi
want_out="ok sdk"$'\n'"ok cargo"$'\n'"ok nm"$'\n'"ok swiftc"$'\n'"ok live-activity"$'\n'"ok icon"$'\n'"ok plist"$'\n'"$kept_line"$'\n'"ok privacy"$'\n'"ok extension"$'\n'"ok paths"$'\n'"ok codesign"$'\n'"ok otool"$'\n'"ok zip"$'\n'"ipa: target/apple/ios/Framebind Gallery.ipa"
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
  "$shell_files/Common/HostLog.swift" "$shell_files/Common/HostSession.swift" \
  "$shell_files/iOS/HostView.swift" "$shell_files/iOS/HostSceneDelegate.swift" \
  "apple/Gallery/Gallery/AppDelegate.swift" "apple/Gallery/Gallery/SceneDelegate.swift" \
  "$fb/target/aarch64-apple-ios/debug/libframebind_gallery_apple.a" \
  "-framework" "Metal" "QuartzCore" "UIKit" "Foundation" "-lobjc" "-o" "$ios_app/FramebindGallery"; do
  if ! printf '%s\n' "$iargs" | command grep -qxF -- "$want_arg"; then fail "ipa swiftc: no argument '$want_arg'"; fi
done
if ! printf '%s\n' "$iargs" | command grep -qxF -- "-dead_strip"; then fail "ipa swiftc: no -dead_strip"; fi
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
arm_archive="$fb/target/aarch64-apple-ios-sim/debug/libframebind_gallery_apple.a"
x86_archive="$fb/target/x86_64-apple-ios/debug/libframebind_gallery_apple.a"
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
want="xcrun cargo cargo nm nm nm nm xcrun xcrun xcrun xcrun xcrun xcrun xcrun nm strings otool otool otool nm strings otool otool otool ${sim_extension}codesign otool otool ditto "
if [ "$(tools_of | sed 's/plutil //g')" != "$want" ]; then fail "sim order: '$(tools_of)', expected '$want' with plutil"; fi
want_out="ok sdk"$'\n'"ok cargo"$'\n'"ok nm"$'\n'"ok swiftc"$'\n'"ok lipo"$'\n'"ok live-activity"$'\n'"ok icon"$'\n'"ok plist"$'\n'"$kept_line"$'\n'"$kept_line"$'\n'"ok privacy"$'\n'"ok extension"$'\n'"ok paths"$'\n'"ok codesign"$'\n'"ok otool"$'\n'"ok zip"$'\n'"sim: target/apple/sim/Framebind Gallery.zip"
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
    "$shell_files/Common/HostLog.swift" "$shell_files/Common/HostSession.swift" \
    "$shell_files/iOS/HostView.swift" "$shell_files/iOS/HostSceneDelegate.swift" \
    "apple/Gallery/Gallery/AppDelegate.swift" "apple/Gallery/Gallery/SceneDelegate.swift" \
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
  "${twin#"$fb"/}/Sources/TwinApp.swift" "${twin#"$fb"/}/Sources/HomePage.swift" "${twin#"$fb"/}/Sources/ListPage.swift" \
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

# --- twin-ipa: the SwiftUI twin for an iPhone in an .ipa, with no Rust and no icon ------------------
reset_stubs
tios_out="$fb/target/apple/twin-ios"
tios_app="$tios_out/Payload/Framebind SwiftUI Twin.app"
tipa_file="$tios_out/Framebind SwiftUI Twin.ipa"
twin_plist_kept="$work/twin-plist.kept"
cp "$twin/Info.plist" "$twin_plist_kept"
export OTOOL_FIXTURE="$ios_otool"

for bad in "--check" "--bad" "--release --release"; do
  # shellcheck disable=SC2086 # the words are separate arguments
  run twin-ipa $bad
  expect_status "twin-ipa $bad" 64
  expect_no_tool "twin-ipa $bad"
done

rm -rf "$fb/target"
mkdir -p "$tios_out" "$fb/target/apple/ios" "$fb/target/apple/catalyst"
: >"$tios_out/stale"
: >"$fb/target/apple/ios/keep"
: >"$fb/target/apple/catalyst/keep"
KEEP_TARGET=1 run twin-ipa
expect_status "twin-ipa" 0
if [[ "$out$err" == *TOOL-OUTPUT-MARKER* ]]; then fail "twin-ipa: the script printed a tool's output"; fi
want="xcrun xcrun codesign otool zip "
if [ "$(tools_of | sed 's/plutil //g')" != "$want" ]; then fail "twin-ipa order: '$(tools_of)', expected '$want' with plutil"; fi
want_out="ok sdk"$'\n'"ok swiftc"$'\n'"ok plist"$'\n'"ok paths"$'\n'"ok codesign"$'\n'"ok otool"$'\n'"ok zip"$'\n'"ipa: target/apple/twin-ios/Framebind SwiftUI Twin.ipa"
if [ "$out" != "$want_out" ]; then fail "twin-ipa: output is '$out'"; fi
while IFS='|' read -r name developer _; do
  if [ "$developer" != "$xcode" ]; then fail "twin-ipa, unset DEVELOPER_DIR: $name saw '$developer'"; fi
done <<<"$calls"
if [ -e "$tios_out/stale" ]; then fail "twin-ipa: a stale file of its own folder stayed"; fi
for kept in "$fb/target/apple/ios/keep" "$fb/target/apple/catalyst/keep"; do
  if [ ! -f "$kept" ]; then fail "twin-ipa: it removed $kept"; fi
done
if [ ! -f "$tios_out/swiftc.log" ]; then fail "twin-ipa: no tool log in target/apple/twin-ios"; fi
if ! cmp -s "$twin/Info.plist" "$twin_plist_kept"; then fail "twin-ipa: the twin's Info.plist changed"; fi

# The calls: the iPhone SDK, no Rust, no icon, nothing for Catalyst, macOS or the simulator.
if ! printf '%s\n' "$calls" | command grep -qxF "xcrun|$xcode|0|unset|--sdk iphoneos --show-sdk-path"; then
  fail "twin-ipa: no iphoneos SDK query ($calls)"
fi
if [[ "$calls" == *macosx* || "$calls" == *macabi* || "$calls" == *simulator* ]]; then
  fail "twin-ipa: a macOS, Catalyst or simulator argument ($calls)"
fi
if [ -e "$STUB_LOG/actool-args" ]; then fail "twin-ipa: actool ran (the twin has no icon set)"; fi
tiargs="$(command cat "$STUB_LOG/swiftc-args" 2>/dev/null || true)"
for want_arg in "swiftc" "-target" "arm64-apple-ios16.0" "-sdk" "$isdk" \
  "-module-name" "FramebindSwiftUITwin" "-parse-as-library" "-warnings-as-errors" \
  "${twin#"$fb"/}/Sources/TwinApp.swift" "${twin#"$fb"/}/Sources/HomePage.swift" "${twin#"$fb"/}/Sources/ListPage.swift" \
  "-o" "$tios_app/FramebindSwiftUITwin"; do
  if ! printf '%s\n' "$tiargs" | command grep -qxF -- "$want_arg"; then fail "twin-ipa swiftc: no argument '$want_arg'"; fi
done
if printf '%s\n' "$tiargs" | command grep -qx -- "-O"; then fail "twin-ipa debug build passed -O"; fi
if [[ "$tiargs" == *iOSSupport* || "$tiargs" == *-Fsystem* || "$tiargs" == *libframebind* || \
  "$tiargs" == *"-framework"* || "$tiargs" == *FramebindHostFFI* ]]; then
  fail "twin-ipa swiftc: an iOSSupport path, an archive, a framework or the C module ($tiargs)"
fi
if [ "$(command cat "$STUB_LOG/swiftc-sdkroot" 2>/dev/null || true)" != "$isdk" ]; then
  fail "twin-ipa: swiftc saw SDKROOT '$(command cat "$STUB_LOG/swiftc-sdkroot" 2>/dev/null || true)'"
fi
if [ "$(printf '%s\n' "$sdkroots" | awk -F'|' '$1 != "xcrun" && $2 != "unset"')" != "" ]; then
  fail "twin-ipa: SDKROOT reached another tool ($sdkroots)"
fi

# The .ipa: Payload/ at its root, the executable and Info.plist inside the app, no icon.
if [ ! -f "$tipa_file" ]; then fail "twin-ipa: no .ipa at target/apple/twin-ios/Framebind SwiftUI Twin.ipa"; fi
listing="$(unzip -Z1 "$tipa_file" 2>/dev/null || true)"
for want_entry in "Payload/Framebind SwiftUI Twin.app/FramebindSwiftUITwin" \
  "Payload/Framebind SwiftUI Twin.app/Info.plist"; do
  if ! printf '%s\n' "$listing" | command grep -qxF -- "$want_entry"; then fail "twin-ipa: the .ipa lacks '$want_entry'"; fi
done
if printf '%s\n' "$listing" | command grep -qv '^Payload/'; then fail "twin-ipa: an entry outside Payload/ ($listing)"; fi
if printf '%s\n' "$listing" | command grep -q 'Assets.car'; then fail "twin-ipa: the .ipa holds an asset catalog"; fi
rm -rf "$work/tipa-x"
mkdir "$work/tipa-x"
unzip -q "$tipa_file" -d "$work/tipa-x" 2>/dev/null || fail "twin-ipa: the .ipa does not unzip"
if [ ! -x "$work/tipa-x/Payload/Framebind SwiftUI Twin.app/FramebindSwiftUITwin" ]; then
  fail "twin-ipa: the executable is not executable"
fi
expect_iphone_plist "twin-ipa plist" "$work/tipa-x/Payload/Framebind SwiftUI Twin.app/Info.plist" \
  '["iPhoneOS"]' iphoneos "Framebind SwiftUI Twin" missing
expect_lint_after_keys "twin-ipa" "$tios_app"
if ! printf '%s\n' "$calls" | command grep -qF "codesign|$xcode|0|unset|--force --sign - $tios_app"; then
  fail "twin-ipa: codesign is not ad hoc on the bundle ($calls)"
fi
rm -rf "$work/tipa-x"

run twin-ipa --release
expect_status "twin-ipa release" 0
if ! command grep -qx -- "-O" "$STUB_LOG/swiftc-args"; then fail "twin-ipa release: swiftc lacks -O"; fi
if [ ! -f "$tipa_file" ]; then fail "twin-ipa release: no .ipa"; fi

export DEVELOPER_DIR="$work/OtherXcode"
run twin-ipa
expect_status "twin-ipa, own DEVELOPER_DIR" 0
while IFS='|' read -r name developer _; do
  if [ "$developer" != "$work/OtherXcode" ]; then fail "twin-ipa, set DEVELOPER_DIR: $name saw '$developer'"; fi
done <<<"$calls"
unset DEVELOPER_DIR

# A Rust build that would fail is not run by the twin.
export CARGO_EXIT=101 NM_FIXTURE="$work/nm-empty.txt"
run twin-ipa
expect_status "twin-ipa with a failing cargo" 0
reset_stubs
export OTOOL_FIXTURE="$ios_otool"

# The routes keep each other's folders: ipa and twin-ipa clear only their own.
run ipa
KEEP_TARGET=1 run twin-ipa
expect_status "twin-ipa after ipa" 0
if [ ! -f "$ipa_file" ] || [ ! -f "$ios_out/cargo.log" ]; then fail "twin-ipa after ipa: the gallery's .ipa or logs are gone"; fi
KEEP_TARGET=1 run ipa
expect_status "ipa after twin-ipa" 0
if [ ! -f "$tipa_file" ] || [ ! -f "$tios_out/swiftc.log" ]; then fail "ipa after twin-ipa: the twin's .ipa or logs are gone"; fi

# otool: platform 2 and minimum 16.0; a Catalyst executable is not an iPhone one.
export OTOOL_FIXTURE="$fixtures/otool-pass.txt"
run twin-ipa
expect_status "twin-ipa platform 6" 1
expect_err "twin-ipa platform 6" "platform is '6', expected 2"
expect_one_line "twin-ipa platform 6"
export OTOOL_FIXTURE="$fixtures/otool-ios-minos-15.txt"
run twin-ipa
expect_status "twin-ipa minimum 15.0" 1
expect_err "twin-ipa minimum 15.0" "15.0"
expect_one_line "twin-ipa minimum 15.0"
if [ -e "$tipa_file" ]; then fail "twin-ipa otool failure: an .ipa was made"; fi
if [[ "$(tools_of)" == *zip* ]]; then fail "twin-ipa otool failure: zip ran"; fi
reset_stubs
export OTOOL_FIXTURE="$ios_otool"

# A tool that fails: exit 2, one line naming the tool and its log in target/apple/twin-ios.
export SWIFTC_EXIT=1
run twin-ipa
expect_status "twin-ipa swiftc fails" 2
expect_err "twin-ipa swiftc fails" "swiftc failed (see target/apple/twin-ios/swiftc.log)"
expect_one_line "twin-ipa swiftc fails"
if [ "$(tools_of)" != "xcrun xcrun " ]; then fail "twin-ipa swiftc fails: later steps ran ('$(tools_of)')"; fi
reset_stubs
export OTOOL_FIXTURE="$ios_otool"

export PLUTIL_EXIT=1
run twin-ipa
expect_status "twin-ipa plutil -lint fails" 2
expect_err "twin-ipa plutil -lint fails" "plutil failed (see target/apple/twin-ios/plutil.log)"
expect_one_line "twin-ipa plutil -lint fails"
if [[ "$(tools_of)" == *codesign* ]]; then fail "twin-ipa plutil -lint fails: codesign ran"; fi
reset_stubs
export OTOOL_FIXTURE="$ios_otool"

export CODESIGN_EXIT=1
run twin-ipa
expect_status "twin-ipa codesign fails" 2
expect_err "twin-ipa codesign fails" "codesign failed (see target/apple/twin-ios/codesign.log)"
expect_one_line "twin-ipa codesign fails"
reset_stubs
export OTOOL_FIXTURE="$ios_otool"

export ZIP_EXIT=1
run twin-ipa
expect_status "twin-ipa zip fails" 2
expect_err "twin-ipa zip fails" "zip failed (see target/apple/twin-ios/zip.log)"
expect_one_line "twin-ipa zip fails"
reset_stubs
export OTOOL_FIXTURE="$ios_otool"

# The twin's Info.plist is missing or is not a plist; the sources are missing.
mv "$twin/Info.plist" "$work/Info.plist.kept"
run twin-ipa
mv "$work/Info.plist.kept" "$twin/Info.plist"
expect_status "twin-ipa without Info.plist" 2
expect_err "twin-ipa without Info.plist" "cp failed"
expect_one_line "twin-ipa without Info.plist"
printf '%s\n' 'not a plist' >"$twin/Info.plist"
run twin-ipa
cp "$twin_plist_kept" "$twin/Info.plist"
expect_status "twin-ipa with a broken Info.plist" 2
expect_err "twin-ipa with a broken Info.plist" "plutil failed"
expect_one_line "twin-ipa with a broken Info.plist"
if [ -e "$tipa_file" ]; then fail "twin-ipa with a broken Info.plist: an .ipa was made"; fi
mkdir "$work/tsources.kept"
mv "$twin/Sources"/*.swift "$work/tsources.kept/"
run twin-ipa
mv "$work/tsources.kept"/*.swift "$twin/Sources/"
rmdir "$work/tsources.kept"
expect_status "twin-ipa without sources" 1
expect_err "twin-ipa without sources" "no Swift files"
expect_one_line "twin-ipa without sources"

run_with_apple_a_file twin-ipa
expect_status "twin-ipa with target/apple a file" 2
expect_err "twin-ipa with target/apple a file" "mkdir"
expect_one_line "twin-ipa with target/apple a file"
reset_stubs

# --- twin-sim: the SwiftUI twin for the iOS Simulator, universal, in a zip, no Rust and no icon ----
reset_stubs
tsim_out="$fb/target/apple/twin-sim"
tsim_app="$tsim_out/Framebind SwiftUI Twin.app"
tsim_zip="$tsim_out/Framebind SwiftUI Twin.zip"
export OTOOL_FIXTURE="$sim_otool"

for bad in "--check" "--bad" "--release --release"; do
  # shellcheck disable=SC2086 # the words are separate arguments
  run twin-sim $bad
  expect_status "twin-sim $bad" 64
  expect_no_tool "twin-sim $bad"
done

rm -rf "$fb/target"
mkdir -p "$tsim_out" "$fb/target/apple/sim" "$fb/target/apple/twin-ios"
: >"$tsim_out/stale"
: >"$fb/target/apple/sim/keep"
: >"$fb/target/apple/twin-ios/keep"
KEEP_TARGET=1 run twin-sim
expect_status "twin-sim" 0
if [[ "$out$err" == *TOOL-OUTPUT-MARKER* ]]; then fail "twin-sim: the script printed a tool's output"; fi
want="xcrun xcrun xcrun xcrun xcrun codesign otool otool ditto "
if [ "$(tools_of | sed 's/plutil //g')" != "$want" ]; then fail "twin-sim order: '$(tools_of)', expected '$want' with plutil"; fi
want_out="ok sdk"$'\n'"ok swiftc"$'\n'"ok lipo"$'\n'"ok plist"$'\n'"ok paths"$'\n'"ok codesign"$'\n'"ok otool"$'\n'"ok zip"$'\n'"sim: target/apple/twin-sim/Framebind SwiftUI Twin.zip"
if [ "$out" != "$want_out" ]; then fail "twin-sim: output is '$out'"; fi
while IFS='|' read -r name developer _; do
  if [ "$developer" != "$xcode" ]; then fail "twin-sim, unset DEVELOPER_DIR: $name saw '$developer'"; fi
done <<<"$calls"
if [ -e "$tsim_out/stale" ]; then fail "twin-sim: a stale file of its own folder stayed"; fi
for kept in "$fb/target/apple/sim/keep" "$fb/target/apple/twin-ios/keep"; do
  if [ ! -f "$kept" ]; then fail "twin-sim: it removed $kept"; fi
done
if [ ! -f "$tsim_out/swiftc-arm64.log" ] || [ ! -f "$tsim_out/swiftc-x86_64.log" ]; then
  fail "twin-sim: no swiftc log per architecture in target/apple/twin-sim"
fi
if ! cmp -s "$twin/Info.plist" "$twin_plist_kept"; then fail "twin-sim: the twin's Info.plist changed"; fi
if ! printf '%s\n' "$calls" | command grep -qxF "xcrun|$xcode|0|unset|--sdk iphonesimulator --show-sdk-path"; then
  fail "twin-sim: no iphonesimulator SDK query ($calls)"
fi
if [[ "$calls" == *macosx* || "$calls" == *macabi* || "$calls" == *iphoneos* ]]; then
  fail "twin-sim: a macOS, Catalyst or iphoneos argument ($calls)"
fi
if [ -e "$STUB_LOG/actool-args" ]; then fail "twin-sim: actool ran (the twin has no icon set)"; fi

# swiftc, once per architecture, each with its own target and output; SDKROOT for swiftc only.
for entry in "0|arm64" "1|x86_64"; do
  n="${entry%%|*}"
  slice="${entry#*|}"
  args="$(command cat "$STUB_LOG/swiftc-args.$n" 2>/dev/null || true)"
  for want_arg in "swiftc" "-target" "$slice-apple-ios16.0-simulator" "-sdk" "$ssdk" \
    "-module-name" "FramebindSwiftUITwin" "-parse-as-library" "-warnings-as-errors" \
    "${twin#"$fb"/}/Sources/TwinApp.swift" "${twin#"$fb"/}/Sources/HomePage.swift" "${twin#"$fb"/}/Sources/ListPage.swift" \
    "-o" "$tsim_out/FramebindSwiftUITwin-$slice"; do
    if ! printf '%s\n' "$args" | command grep -qxF -- "$want_arg"; then fail "twin-sim swiftc $slice: no argument '$want_arg'"; fi
  done
  if [[ "$args" == *iOSSupport* || "$args" == *-Fsystem* || "$args" == *libframebind* || "$args" == *"-framework"* ]]; then
    fail "twin-sim swiftc $slice: an iOSSupport path, an archive or a framework ($args)"
  fi
  if printf '%s\n' "$args" | command grep -qx -- "-O"; then fail "twin-sim debug build passed -O to swiftc $slice"; fi
  if [ "$(command cat "$STUB_LOG/swiftc-sdkroot.$n" 2>/dev/null || true)" != "$ssdk" ]; then
    fail "twin-sim: swiftc $slice saw SDKROOT '$(command cat "$STUB_LOG/swiftc-sdkroot.$n" 2>/dev/null || true)'"
  fi
done
if [ -e "$STUB_LOG/swiftc-args.2" ]; then fail "twin-sim: swiftc ran more than twice"; fi
if [ "$(printf '%s\n' "$sdkroots" | awk -F'|' '$1 != "xcrun" && $2 != "unset"')" != "" ]; then
  fail "twin-sim: SDKROOT reached another tool ($sdkroots)"
fi

# lipo joins the two slices into the bundle's executable; otool reads each slice.
lipo_args="$(command cat "$STUB_LOG/lipo-args" 2>/dev/null || true)"
for want_arg in "lipo" "-create" "$tsim_out/FramebindSwiftUITwin-arm64" "$tsim_out/FramebindSwiftUITwin-x86_64" \
  "-output" "$tsim_app/FramebindSwiftUITwin" "-archs"; do
  if ! printf '%s\n' "$lipo_args" | command grep -qxF -- "$want_arg"; then fail "twin-sim lipo: no argument '$want_arg'"; fi
done
if [ -e "$tsim_out/FramebindSwiftUITwin-arm64" ] || [ -e "$tsim_out/FramebindSwiftUITwin-x86_64" ]; then
  fail "twin-sim: a slice stayed beside the bundle"
fi
for slice in arm64 x86_64; do
  if ! printf '%s\n' "$calls" | command grep -qF "otool|$xcode|0|unset|-arch $slice -l $tsim_app/FramebindSwiftUITwin"; then
    fail "twin-sim: otool did not read the $slice slice ($calls)"
  fi
done

# The plist and the zip: the .app at the zip's root, no icon, no AppleDouble entries.
expect_iphone_plist "twin-sim plist" "$tsim_app/Info.plist" '["iPhoneSimulator"]' iphonesimulator \
  "Framebind SwiftUI Twin" missing
expect_lint_after_keys "twin-sim" "$tsim_app"
if ! printf '%s\n' "$calls" | command grep -qF "codesign|$xcode|0|unset|--force --sign - $tsim_app"; then
  fail "twin-sim: codesign is not ad hoc on the bundle ($calls)"
fi
if ! printf '%s\n' "$calls" | command grep -qxF "ditto|$xcode|0|unset|-c -k --keepParent --norsrc --noextattr $tsim_app $tsim_zip"; then
  fail "twin-sim: ditto call is not '-c -k --keepParent --norsrc --noextattr <app> <zip>' ($calls)"
fi
if [ ! -f "$tsim_zip" ]; then fail "twin-sim: no zip at target/apple/twin-sim/Framebind SwiftUI Twin.zip"; fi
listing="$(unzip -Z1 "$tsim_zip" 2>/dev/null || true)"
for want_entry in "Framebind SwiftUI Twin.app/FramebindSwiftUITwin" "Framebind SwiftUI Twin.app/Info.plist"; do
  if ! printf '%s\n' "$listing" | command grep -qxF -- "$want_entry"; then fail "twin-sim: the zip lacks '$want_entry'"; fi
done
if printf '%s\n' "$listing" | command grep -qv '^Framebind SwiftUI Twin.app/'; then fail "twin-sim: an entry outside the .app ($listing)"; fi
if printf '%s\n' "$listing" | command grep -q '\._\|Assets.car'; then fail "twin-sim: AppleDouble entries or an asset catalog ($listing)"; fi

run twin-sim --release
expect_status "twin-sim release" 0
for n in 0 1; do
  if ! command grep -qx -- "-O" "$STUB_LOG/swiftc-args.$n"; then fail "twin-sim release: swiftc $n lacks -O"; fi
done

export DEVELOPER_DIR="$work/OtherXcode"
run twin-sim
expect_status "twin-sim, own DEVELOPER_DIR" 0
while IFS='|' read -r name developer _; do
  if [ "$developer" != "$work/OtherXcode" ]; then fail "twin-sim, set DEVELOPER_DIR: $name saw '$developer'"; fi
done <<<"$calls"
unset DEVELOPER_DIR

export CARGO_EXIT=101 NM_FIXTURE="$work/nm-empty.txt"
run twin-sim
expect_status "twin-sim with a failing cargo" 0
reset_stubs
export OTOOL_FIXTURE="$sim_otool"

# The routes keep each other's folders: sim and twin-sim clear only their own.
run sim
KEEP_TARGET=1 run twin-sim
expect_status "twin-sim after sim" 0
if [ ! -f "$sim_zip" ] || [ ! -f "$sim_out/cargo-arm64.log" ]; then fail "twin-sim after sim: the gallery's zip or logs are gone"; fi
KEEP_TARGET=1 run sim
expect_status "sim after twin-sim" 0
if [ ! -f "$tsim_zip" ] || [ ! -f "$tsim_out/swiftc-arm64.log" ]; then fail "sim after twin-sim: the twin's zip or logs are gone"; fi

# lipo: both architectures must be in the executable.
for archs in "arm64" "x86_64"; do
  export LIPO_ARCHS="$archs"
  run twin-sim
  expect_status "twin-sim lipo with $archs only" 1
  expect_err "twin-sim lipo with $archs only" "lipo"
  expect_one_line "twin-sim lipo with $archs only"
  if [ -e "$tsim_zip" ]; then fail "twin-sim lipo with $archs only: a zip was made"; fi
done
reset_stubs
export OTOOL_FIXTURE="$sim_otool"
export LIPO_EXIT=1
run twin-sim
expect_status "twin-sim lipo fails" 2
expect_err "twin-sim lipo fails" "lipo failed (see target/apple/twin-sim/lipo.log)"
expect_one_line "twin-sim lipo fails"
reset_stubs
export OTOOL_FIXTURE="$sim_otool"

# otool: platform 7 and minimum 16.0 in each slice.
for wrong in otool-platform-2.txt otool-pass.txt; do
  export OTOOL_FIXTURE="$fixtures/$wrong"
  run twin-sim
  expect_status "twin-sim with $wrong" 1
  expect_err "twin-sim with $wrong" "expected 7"
  expect_one_line "twin-sim with $wrong"
done
export OTOOL_FIXTURE="$sim_otool" OTOOL_FIXTURE_x86_64="$fixtures/otool-platform-2.txt"
run twin-sim
expect_status "twin-sim, x86_64 slice with platform 2" 1
expect_err "twin-sim, x86_64 slice with platform 2" "x86_64"
expect_one_line "twin-sim, x86_64 slice with platform 2"
unset OTOOL_FIXTURE_x86_64
export OTOOL_FIXTURE="$fixtures/otool-sim-minos-15.txt"
run twin-sim
expect_status "twin-sim minimum 15.0" 1
expect_err "twin-sim minimum 15.0" "15.0"
expect_one_line "twin-sim minimum 15.0"
if [ -e "$tsim_zip" ]; then fail "twin-sim otool failure: a zip was made"; fi
reset_stubs
export OTOOL_FIXTURE="$sim_otool"

# A tool that fails: exit 2, one line naming the tool and its log in target/apple/twin-sim.
export SWIFTC_EXIT=1
run twin-sim
expect_status "twin-sim swiftc fails" 2
expect_err "twin-sim swiftc fails" "swiftc failed (see target/apple/twin-sim/swiftc-arm64.log)"
expect_one_line "twin-sim swiftc fails"
reset_stubs
export OTOOL_FIXTURE="$sim_otool"

export PLUTIL_EXIT=1
run twin-sim
expect_status "twin-sim plutil -lint fails" 2
expect_err "twin-sim plutil -lint fails" "plutil failed (see target/apple/twin-sim/plutil.log)"
expect_one_line "twin-sim plutil -lint fails"
if [[ "$(tools_of)" == *codesign* ]]; then fail "twin-sim plutil -lint fails: codesign ran"; fi
reset_stubs
export OTOOL_FIXTURE="$sim_otool"

export DITTO_EXIT=1
run twin-sim
expect_status "twin-sim ditto fails" 2
expect_err "twin-sim ditto fails" "ditto failed (see target/apple/twin-sim/ditto.log)"
expect_one_line "twin-sim ditto fails"
reset_stubs

run_with_apple_a_file twin-sim
expect_status "twin-sim with target/apple a file" 2
expect_err "twin-sim with target/apple a file" "mkdir"
expect_one_line "twin-sim with target/apple a file"
reset_stubs

# --- mac: the gallery as a native macOS app (AppKit), beside the twin's bundle -----------------------
reset_stubs
mac_out="$fb/target/apple/macos/gallery"
mac_bundle="$fb/target/apple/macos/Framebind Gallery.app"
mac_executable="$mac_bundle/Contents/MacOS/FramebindGallery"
mac_archive="$fb/target/aarch64-apple-darwin/debug/libframebind_gallery_apple.a"
# otool-macos14-pass.txt is the LC_BUILD_VERSION command of a real mac build (platform 1, minimum
# 14.0, from `otool -l`, trimmed). otool-pass.txt (Catalyst, platform 6) and otool-macos-pass.txt
# (the twin's, minimum 13.0) are the wrong platform and the wrong minimum for it.
mac_otool="$fixtures/otool-macos14-pass.txt"
export OTOOL_FIXTURE="$mac_otool"

run mac --bogus
expect_status "mac unknown option" 64
expect_no_tool "mac unknown option"
run mac --check --check
expect_status "mac --check twice" 64
expect_no_tool "mac --check twice"
run mac --release --release
expect_status "mac option twice" 64
expect_no_tool "mac option twice"

rm -rf "$fb/target"
mkdir -p "$mac_out" "$mac_bundle/Contents" "$fb/target/apple/macos/twin" "$fb/target/apple/catalyst"
: >"$mac_out/stale"
: >"$mac_bundle/Contents/stale"
: >"$fb/target/apple/macos/twin/keep"
: >"$fb/target/apple/macos/keep"
: >"$fb/target/apple/catalyst/keep"
KEEP_TARGET=1 run mac
expect_status "mac" 0
if [[ "$out$err" == *TOOL-OUTPUT-MARKER* ]]; then fail "mac: the script printed a tool's output"; fi
want="xcrun cargo nm xcrun xcrun codesign otool "
if [ "$(tools_of)" != "$want" ]; then fail "mac order: '$(tools_of)', expected '$want'"; fi
want_out="ok sdk"$'\n'"ok cargo"$'\n'"ok nm"$'\n'"ok swiftc"$'\n'"ok icon"$'\n'"ok paths"$'\n'"ok codesign"$'\n'"ok otool"$'\n'"bundle: target/apple/macos/Framebind Gallery.app"
if [ "$out" != "$want_out" ]; then fail "mac: output is '$out'"; fi
while IFS='|' read -r name developer _; do
  if [ "$developer" != "$xcode" ]; then fail "mac, unset DEVELOPER_DIR: $name saw '$developer'"; fi
done <<<"$calls"
for stale in "$mac_out/stale" "$mac_bundle/Contents/stale"; do
  if [ -e "$stale" ]; then fail "mac: a stale file of its own stayed ($stale)"; fi
done
for kept in "$fb/target/apple/macos/twin/keep" "$fb/target/apple/macos/keep" "$fb/target/apple/catalyst/keep"; do
  if [ ! -f "$kept" ]; then fail "mac: it removed $kept"; fi
done
if [ ! -f "$mac_out/cargo.log" ] || [ ! -f "$mac_out/otool.log" ]; then fail "mac: no tool logs in target/apple/macos/gallery"; fi

# The calls: the macOS SDK, the darwin library with the macOS minimum and no iPhone one.
if ! printf '%s\n' "$calls" | command grep -qxF "xcrun|$xcode|0|unset|--sdk macosx --show-sdk-path"; then
  fail "mac: no macosx SDK query ($calls)"
fi
cargo_calls="$(printf '%s\n' "$calls" | awk -F'|' '$1 == "cargo"')"
if [ "$cargo_calls" != "cargo|$xcode|0|unset|build -p framebind-gallery-apple --target aarch64-apple-darwin" ]; then
  fail "mac: cargo call is '$cargo_calls'"
fi
if [ "$(printf '%s\n' "$macos_targets" | awk -F'|' '$1 == "cargo"')" != "cargo|14.0" ]; then
  fail "mac: cargo saw MACOSX_DEPLOYMENT_TARGET '$macos_targets'"
fi
if [[ "$calls" == *macabi* || "$calls" == *iphoneos* || "$calls" == *iphonesimulator* ]]; then
  fail "mac: a Catalyst or iPhone argument ($calls)"
fi

# swiftc: macOS 14 against the macOS SDK, Common/ and macOS/ and the gallery's Mac files, AppKit.
margs="$(command cat "$STUB_LOG/swiftc-args" 2>/dev/null || true)"
for want_arg in "swiftc" "-target" "arm64-apple-macos14.0" "-sdk" "$sdk" "-I" "$ffi" \
  "-module-name" "Gallery" "-parse-as-library" "-warnings-as-errors" \
  "$shell_files/Common/HostLog.swift" "$shell_files/Common/HostSession.swift" \
  "$shell_files/macOS/HostApp.swift" "$shell_files/macOS/HostWindow.swift" \
  "apple/Gallery/macOS/AppDelegate.swift" "$mac_archive" \
  "-framework" "Metal" "QuartzCore" "AppKit" "Foundation" "CoreText" "-lobjc" "-o" "$mac_executable"; do
  if ! printf '%s\n' "$margs" | command grep -qxF -- "$want_arg"; then fail "mac swiftc: no argument '$want_arg'"; fi
done
if [[ "$margs" == *"/iOS/"* || "$margs" == *"/Gallery/Gallery/"* ]]; then fail "mac swiftc: an iOS or UIKit gallery file ($margs)"; fi
if [[ "$margs" == *UIKit* || "$margs" == *iOSSupport* || "$margs" == *macabi* || "$margs" == *-Fsystem* ]]; then
  fail "mac swiftc: UIKit, a Catalyst path or argument ($margs)"
fi
if printf '%s\n' "$margs" | command grep -qx -- "-O"; then fail "mac debug build passed -O to swiftc"; fi
if ! printf '%s\n' "$margs" | command grep -qxF -- "-dead_strip"; then fail "mac swiftc: no -dead_strip"; fi
mac_sdkroot="$(command cat "$STUB_LOG/swiftc-sdkroot" 2>/dev/null || true)"
if [ "$mac_sdkroot" != unset ]; then fail "mac: swiftc saw SDKROOT '$mac_sdkroot'"; fi

# The bundle: the executable, the Mac plist with the icon's keys merged, the compiled catalog.
if [ ! -x "$mac_executable" ]; then fail "mac bundle: no executable"; fi
expect_plist_key "mac bundle" "$mac_bundle/Contents/Info.plist" CFBundleIdentifier dev.framebind.gallery.mac raw
expect_plist_key "mac bundle" "$mac_bundle/Contents/Info.plist" LSMinimumSystemVersion 14.0 raw
expect_plist_key "mac bundle" "$mac_bundle/Contents/Info.plist" UIDeviceFamily missing raw
# The shared catalog's AppIcon set has Mac sizes, so actool writes the catalog into Resources and the
# icon keys merge into the bundle's plist.
expect_plist_key "mac bundle" "$mac_bundle/Contents/Info.plist" CFBundleIconName AppIcon raw
if [ ! -f "$mac_bundle/Contents/Resources/Assets.car" ]; then fail "mac bundle: no compiled asset catalog in Contents/Resources"; fi
margs_actool="$(command cat "$STUB_LOG/actool-args" 2>/dev/null || true)"
for want_arg in "actool" "--platform" "macosx" "--target-device" "mac" "--minimum-deployment-target" "14.0" \
  "--app-icon" "AppIcon" "--output-partial-info-plist" "$mac_out/icon-partial.plist" \
  "--compile" "$mac_bundle/Contents/Resources" "$fb/apple/Gallery/Assets.xcassets"; do
  if ! printf '%s\n' "$margs_actool" | command grep -qxF -- "$want_arg"; then fail "mac actool: no argument '$want_arg'"; fi
done
if printf '%s\n' "$margs_actool" | command grep -qxE -- "uikit|ipad|16.0"; then fail "mac actool: a Catalyst argument ($margs_actool)"; fi
if ! printf '%s\n' "$calls" | command grep -qF "codesign|$xcode|0|unset|--force --sign - $mac_bundle"; then
  fail "mac: codesign is not ad hoc on the bundle ($calls)"
fi
if ! printf '%s\n' "$calls" | command grep -qF "otool|$xcode|0|unset|-l $mac_executable"; then
  fail "mac: otool did not read the executable ($calls)"
fi
if [[ "$(tools_of)" == *FramebindGallery* ]]; then fail "mac without --check: the app ran"; fi

# The other routes keep their iPhone deployment target and see no macOS one.
export OTOOL_FIXTURE="$fixtures/otool-pass.txt"
run catalyst
expect_status "catalyst beside mac" 0
if [ "$(printf '%s\n' "$macos_targets" | awk -F'|' '$1 == "cargo" && $2 != "unset"')" != "" ]; then
  fail "catalyst: cargo saw a MACOSX_DEPLOYMENT_TARGET ($macos_targets)"
fi
export OTOOL_FIXTURE="$mac_otool"

run mac --release
expect_status "mac release" 0
if [ "$(printf '%s\n' "$calls" | awk -F'|' '$1 == "cargo"')" != "cargo|$xcode|0|unset|build -p framebind-gallery-apple --target aarch64-apple-darwin --release" ]; then
  fail "mac release: cargo lacks --release ($calls)"
fi
if ! command grep -qx -- "-O" "$STUB_LOG/swiftc-args" 2>/dev/null; then fail "mac release: swiftc lacks -O"; fi
if ! command grep -qxF "$fb/target/aarch64-apple-darwin/release/libframebind_gallery_apple.a" "$STUB_LOG/swiftc-args" 2>/dev/null; then
  fail "mac release: swiftc has no release archive"
fi

export DEVELOPER_DIR="$work/OtherXcode"
run mac
expect_status "mac, own DEVELOPER_DIR" 0
while IFS='|' read -r name developer _; do
  if [ "$developer" != "$work/OtherXcode" ]; then fail "mac, set DEVELOPER_DIR: $name saw '$developer'"; fi
done <<<"$calls"
unset DEVELOPER_DIR

export CARGO_TARGET_DIR="$work/elsewhere"
run mac
unset CARGO_TARGET_DIR
expect_status "mac with CARGO_TARGET_DIR" 0
if ! command grep -qxF "$work/elsewhere/aarch64-apple-darwin/debug/libframebind_gallery_apple.a" "$STUB_LOG/swiftc-args" 2>/dev/null; then
  fail "mac with CARGO_TARGET_DIR: swiftc has no archive from it"
fi
if [ ! -x "$mac_executable" ]; then fail "mac with CARGO_TARGET_DIR: the bundle is not under target/apple/macos"; fi
rm -rf "$work/elsewhere"

# The routes keep each other's folders: mac and twin-mac share target/apple/macos/.
export OTOOL_FIXTURE="$fixtures/otool-macos-pass.txt"
run twin-mac
export OTOOL_FIXTURE="$mac_otool"
KEEP_TARGET=1 run mac
expect_status "mac after twin-mac" 0
if [ ! -x "$mbundle/Contents/MacOS/FramebindSwiftUITwin" ] || [ ! -f "$fb/target/apple/macos/twin/otool.log" ]; then
  fail "mac after twin-mac: the twin's bundle or logs are gone"
fi
export OTOOL_FIXTURE="$fixtures/otool-macos-pass.txt"
KEEP_TARGET=1 run twin-mac
expect_status "twin-mac after mac" 0
if [ ! -x "$mac_executable" ] || [ ! -f "$mac_out/cargo.log" ]; then fail "twin-mac after mac: the gallery's bundle or logs are gone"; fi
export OTOOL_FIXTURE="$fixtures/otool-pass.txt"
KEEP_TARGET=1 run catalyst
expect_status "catalyst after mac" 0
if [ ! -x "$mac_executable" ]; then fail "catalyst after mac: the Mac bundle is gone"; fi
export OTOOL_FIXTURE="$mac_otool"

# otool: platform 1 and minimum 14.0; a Catalyst build or the twin's 13.0 fails.
export OTOOL_FIXTURE="$fixtures/otool-pass.txt"
run mac
expect_status "mac platform 6" 1
expect_err "mac platform 6" "platform is '6', expected 1"
expect_one_line "mac platform 6"
export OTOOL_FIXTURE="$fixtures/otool-macos-pass.txt"
run mac --check
expect_status "mac minimum 13.0" 1
expect_err "mac minimum 13.0" "minimum is '13.0', expected 14.0"
expect_one_line "mac minimum 13.0"
if [[ "$(tools_of)" == *FramebindGallery* ]]; then fail "mac minimum 13.0: the app ran"; fi
reset_stubs
export OTOOL_FIXTURE="$mac_otool"

# nm: every name the header declares, in the darwin archive.
export NM_FIXTURE="$fixtures/nm-missing-resize.txt"
run mac
expect_status "mac nm without a declared name" 1
expect_err "mac nm without a declared name" "framebind_host_resize"
expect_one_line "mac nm without a declared name"
if [[ "$calls" == *swiftc* ]] || [ -e "$STUB_LOG/swiftc-args" ]; then fail "mac nm failure: swiftc ran"; fi
reset_stubs
export OTOOL_FIXTURE="$mac_otool"
: >"$work/nm-empty.txt"
export NM_FIXTURE="$work/nm-empty.txt" NM_EXIT=0 NM_STDERR=""
run mac
expect_status "mac nm prints nothing" 2
expect_err "mac nm prints nothing" "nm failed (see target/apple/macos/gallery/nm-err.log)"
expect_one_line "mac nm prints nothing"
reset_stubs
export OTOOL_FIXTURE="$mac_otool"

# --check: the run after the checks, its lines printed, its log in the route's folder.
run mac --check
expect_status "mac --check" 0
if [ "$(tools_of)" != "xcrun cargo nm xcrun xcrun codesign otool FramebindGallery " ]; then
  fail "mac check order: '$(tools_of)'"
fi
if ! printf '%s\n' "$calls" | command grep -q '^FramebindGallery|.*|--check$'; then fail "mac check: the app got no --check"; fi
want_out="ok sdk"$'\n'"ok cargo"$'\n'"ok nm"$'\n'"ok swiftc"$'\n'"ok icon"$'\n'"ok paths"$'\n'"ok codesign"$'\n'"ok otool"$'\n'"fonts=1"$'\n'"metal=apple9"$'\n'"ok check"$'\n'"bundle: target/apple/macos/Framebind Gallery.app"
if [ "$out" != "$want_out" ]; then fail "mac check: output is '$out'"; fi
if ! cmp -s "$mac_out/check.log" "$fixtures/check-pass.txt"; then fail "mac check: no run log at target/apple/macos/gallery/check.log"; fi

export APP_FIXTURE="$fixtures/check-no-metal.txt"
run mac --check
expect_status "mac no metal line" 1
expect_err "mac no metal line" "no metal=apple line (see target/apple/macos/gallery/check.log)"
expect_one_line "mac no metal line"
export APP_FIXTURE="$fixtures/check-metal-no-number.txt"
run mac --check
expect_status "mac metal line with no number" 1
expect_one_line "mac metal line with no number"
export APP_FIXTURE="$fixtures/check-no-fonts.txt"
run mac --check
expect_status "mac no fonts line" 1
expect_err "mac no fonts line" "fonts="
expect_one_line "mac no fonts line"
reset_stubs
export OTOOL_FIXTURE="$mac_otool"

export APP_EXIT=1
run mac --check
expect_status "mac run exits 1" 1
expect_err "mac run exits 1" "the run exited 1 (see target/apple/macos/gallery/check.log)"
expect_one_line "mac run exits 1"
reset_stubs
export OTOOL_FIXTURE="$mac_otool"

export APP_HANG=1 BUILD_APPLE_TIMEOUT_S=1
start=$SECONDS
run mac --check
expect_status "mac run hangs" 1
expect_err "mac run hangs" "1 s"
expect_one_line "mac run hangs"
if [ $((SECONDS - start)) -gt 10 ]; then fail "mac run hangs: the script waited $((SECONDS - start)) s"; fi
reset_stubs
export OTOOL_FIXTURE="$mac_otool"

# A tool that fails: exit 2, one line naming the tool and its log in target/apple/macos/gallery.
export CARGO_EXIT=101
run mac
expect_status "mac cargo fails" 2
expect_err "mac cargo fails" "cargo failed (see target/apple/macos/gallery/cargo.log)"
expect_one_line "mac cargo fails"
if [ "$(tools_of)" != "xcrun cargo " ]; then fail "mac cargo fails: later steps ran ('$(tools_of)')"; fi
reset_stubs
export OTOOL_FIXTURE="$mac_otool"

export SWIFTC_EXIT=1
run mac
expect_status "mac swiftc fails" 2
expect_err "mac swiftc fails" "swiftc failed (see target/apple/macos/gallery/swiftc.log)"
expect_one_line "mac swiftc fails"
reset_stubs
export OTOOL_FIXTURE="$mac_otool"

export ACTOOL_EXIT=1
run mac
expect_status "mac actool fails" 2
expect_err "mac actool fails" "actool failed (see target/apple/macos/gallery/actool.log)"
expect_one_line "mac actool fails"
if [[ "$(tools_of)" == *codesign* ]]; then fail "mac actool fails: codesign ran"; fi
reset_stubs
export OTOOL_FIXTURE="$mac_otool"

export CODESIGN_EXIT=1
run mac --check
expect_status "mac codesign fails" 2
expect_err "mac codesign fails" "codesign failed (see target/apple/macos/gallery/codesign.log)"
expect_one_line "mac codesign fails"
if [[ "$(tools_of)" == *FramebindGallery* ]]; then fail "mac codesign fails: the app ran"; fi
reset_stubs
export OTOOL_FIXTURE="$mac_otool"

mv "$fb/apple/Gallery/Info-mac.plist" "$work/Info-mac.plist.kept"
run mac
mv "$work/Info-mac.plist.kept" "$fb/apple/Gallery/Info-mac.plist"
expect_status "mac without Info-mac.plist" 2
expect_err "mac without Info-mac.plist" "cp failed"
expect_one_line "mac without Info-mac.plist"

run_with_apple_a_file mac
expect_status "mac with target/apple a file" 2
expect_err "mac with target/apple a file" "mkdir"
expect_one_line "mac with target/apple a file"
reset_stubs

# --- mac --sign: a named identity with the hardened runtime; ad hoc stays the default ---------------
export OTOOL_FIXTURE="$mac_otool"
# A marker identity with spaces, as a Developer ID name has; no log or output of the script may hold it.
sign_marker="ZZSIGNMARKER Developer ID Application: Marker (TEAMMARK42)"
expect_codesign_args() {
  local name="$1" got want
  shift
  got="$(command cat "$STUB_LOG/codesign-args" 2>/dev/null || true)"
  want="$(printf '%s\n' "$@")"
  if [ "$got" != "$want" ]; then fail "$name codesign arguments: '$got'"; fi
}
# The marker in the script's output or in any file under target/ (its logs, the bundle).
expect_no_marker() {
  if [[ "$out$err" == *ZZSIGNMARKER* ]]; then fail "$1: the output holds the identity"; fi
  if command grep -rlF ZZSIGNMARKER "$fb/target" >/dev/null 2>&1; then
    fail "$1: a file under target/ holds the identity ($(command grep -rlF ZZSIGNMARKER "$fb/target" | tr '\n' ' '))"
  fi
}

# An option where the identity goes is a mistake, not a name: codesign would take it as one.
for args in "mac --sign" "mac --sign ''" "mac --sign a --sign b" "mac --sign a --check --sign b" \
  "mac --sign --check" "mac --sign --release"; do
  eval "run $args"
  expect_status "$args" 64
  expect_no_tool "$args"
done
for other in catalyst twin twin-mac twin-ipa twin-sim ipa sim; do
  run "$other" --sign "$sign_marker"
  expect_status "$other --sign" 64
  expect_no_tool "$other --sign"
  if [[ "$out$err" == *ZZSIGNMARKER* ]]; then fail "$other --sign: the output holds the identity"; fi
done

# Without --sign the call is the ad-hoc one, with no runtime option.
run mac
expect_status "mac ad hoc" 0
if ! printf '%s\n' "$calls" | command grep -qxF "codesign|$xcode|0|unset|--force --sign - $mac_bundle"; then
  fail "mac ad hoc: codesign call is not today's ($calls)"
fi
expect_codesign_args "mac ad hoc" --force --sign - "$mac_bundle"

run mac --check --sign "$sign_marker" --release
expect_status "mac --sign" 0
expect_codesign_args "mac --sign" --force --sign "$sign_marker" --options runtime "$mac_bundle"
want_out="ok sdk"$'\n'"ok cargo"$'\n'"ok nm"$'\n'"ok swiftc"$'\n'"ok icon"$'\n'"ok paths"$'\n'"ok codesign"$'\n'"ok otool"$'\n'"fonts=1"$'\n'"metal=apple9"$'\n'"ok check"$'\n'"bundle: target/apple/macos/Framebind Gallery.app"
if [ "$out" != "$want_out" ]; then fail "mac --sign: output is '$out'"; fi
expect_no_marker "mac --sign"

export CODESIGN_EXIT=1
run mac --sign "$sign_marker"
expect_status "mac --sign codesign fails" 2
expect_err "mac --sign codesign fails" "codesign failed"
expect_err "mac --sign codesign fails" "re-run with --sign - to test the bundle"
expect_one_line "mac --sign codesign fails"
expect_no_marker "mac --sign codesign fails"
reset_stubs
export OTOOL_FIXTURE="$mac_otool"

# --sign - is codesign's own name for an ad-hoc signature: ad hoc under the hardened runtime.
run mac --sign -
expect_status "mac --sign -" 0
expect_codesign_args "mac --sign -" --force --sign - --options runtime "$mac_bundle"
# A name that starts with one dash is a name; codesign takes one such as -zzmark as an identity.
run mac --sign -zzmark
expect_status "mac --sign -zzmark" 0
expect_codesign_args "mac --sign -zzmark" --force --sign -zzmark --options runtime "$mac_bundle"
reset_stubs

# --- The privacy manifest and the required-reason check: the ipa and sim routes ------------------
# The manifest a case reads in place of the gallery's, and the gallery's back after it.
manifest="$fb/apple/Gallery/PrivacyInfo.xcprivacy"
shipped_manifest="$work/PrivacyInfo.kept"
cp "$manifest" "$shipped_manifest" 2>/dev/null || fail "privacy: apple/Gallery/PrivacyInfo.xcprivacy does not exist"
restore_manifest() { cp "$shipped_manifest" "$manifest" 2>/dev/null || rm -f "$manifest"; }

# The shipped manifest: no tracking, no collected data, and one category with its reason.
if [ -f "$shipped_manifest" ]; then
  expect_plist_key "shipped manifest" "$shipped_manifest" NSPrivacyTracking false raw
  expect_plist_key "shipped manifest" "$shipped_manifest" NSPrivacyTrackingDomains '[]'
  expect_plist_key "shipped manifest" "$shipped_manifest" NSPrivacyCollectedDataTypes '[]'
  expect_plist_key "shipped manifest" "$shipped_manifest" NSPrivacyAccessedAPITypes 1 raw
  expect_plist_key "shipped manifest" "$shipped_manifest" \
    NSPrivacyAccessedAPITypes.0.NSPrivacyAccessedAPIType NSPrivacyAccessedAPICategorySystemBootTime raw
  expect_plist_key "shipped manifest" "$shipped_manifest" \
    NSPrivacyAccessedAPITypes.0.NSPrivacyAccessedAPITypeReasons '["35F9.1"]'
fi

for privacy_route in ipa sim; do
  use_route "$privacy_route"
  privacy_app="$ios_app"
  privacy_pack="$ipa_file"
  privacy_entry="Payload/Framebind Gallery.app/PrivacyInfo.xcprivacy"
  if [ "$privacy_route" = sim ]; then
    privacy_app="$sim_app"
    privacy_pack="$sim_zip"
    privacy_entry="Framebind Gallery.app/PrivacyInfo.xcprivacy"
  fi
  label="$privacy_route privacy"

  # The manifest is at the bundle's root, unchanged, before the signature, and in the package.
  run "$privacy_route"
  expect_status "$label" 0
  if ! cmp -s "$shipped_manifest" "$privacy_app/PrivacyInfo.xcprivacy"; then fail "$label: the bundle lacks the manifest"; fi
  if ! unzip -Z1 "$privacy_pack" 2>/dev/null | command grep -qxF -- "$privacy_entry"; then fail "$label: the package lacks '$privacy_entry'"; fi
  if ! printf '%s\n' "$calls" | command grep -qxF "plutil|$xcode|0|unset|-lint $privacy_app/PrivacyInfo.xcprivacy"; then
    fail "$label: no plutil -lint on the manifest ($calls)"
  fi
  if ! printf '%s\n' "$out" | command grep -qxF "ok privacy"; then fail "$label: no 'ok privacy' ($out)"; fi

  # An undeclared symbol fails the route. The file-timestamp category covers fstat alone, from the
  # callers the exception knows: with it declared, another file-time API and another caller of fstat
  # are refused, and nothing is named as kept.
  export NM_UNDEFINED="$fixtures/nm-undefined-stat.txt"
  run "$privacy_route"
  expect_refused "$label, _stat undeclared" 1
  expect_err "$label, _stat undeclared" "_stat needs NSPrivacyAccessedAPICategoryFileTimestamp"
  cp "$fixtures/privacy-file-timestamp.xcprivacy" "$manifest"
  run "$privacy_route"
  expect_refused "$label, _stat under a declared category" 1
  expect_err "$label, _stat under a declared category" "_stat is refused even with NSPrivacyAccessedAPICategoryFileTimestamp declared"
  use_route "$privacy_route"
  run "$privacy_route"
  expect_status "$label, _fstat declared" 0
  if [[ "$out" == *"kept undeclared"* ]]; then fail "$label, _fstat declared: it is named as kept ($out)"; fi
  export CALLS_FIXTURE="$fixtures/otool-calls-file-metadata.txt"
  run "$privacy_route"
  expect_refused "$label, another caller of a declared _fstat" 1
  expect_err "$label, another caller of a declared _fstat" "_fstat is refused even with NSPrivacyAccessedAPICategoryFileTimestamp declared"

  # Another category covers its APIs once it is declared.
  use_route "$privacy_route"
  NM_UNDEFINED="$(with_line "$fixtures/nm-undefined-pass.txt" _statfs)"
  export NM_UNDEFINED
  restore_manifest
  run "$privacy_route"
  expect_refused "$label, _statfs undeclared" 1
  expect_err "$label, _statfs undeclared" "_statfs needs NSPrivacyAccessedAPICategoryDiskSpace"
  cp "$fixtures/privacy-disk-space.xcprivacy" "$manifest"
  run "$privacy_route"
  expect_status "$label, _statfs declared" 0

  # A category that is not Apple's, and a reason that is another category's.
  use_route "$privacy_route"
  cp "$fixtures/privacy-unknown-category.xcprivacy" "$manifest"
  run "$privacy_route"
  expect_refused "$label, unknown category" 1
  expect_err "$label, unknown category" "NSPrivacyAccessedAPICategoryBootTime is not a category of Apple's list"
  cp "$fixtures/privacy-wrong-reason.xcprivacy" "$manifest"
  run "$privacy_route"
  expect_refused "$label, wrong reason" 1
  expect_err "$label, wrong reason" "C617.1 is not a reason of NSPrivacyAccessedAPICategorySystemBootTime"

  # A category with no reason declares nothing.
  export NM_UNDEFINED="$fixtures/nm-undefined-stat.txt"
  cp "$fixtures/privacy-no-reason.xcprivacy" "$manifest"
  run "$privacy_route"
  expect_refused "$label, no reason" 1
  expect_err "$label, no reason" "_stat needs NSPrivacyAccessedAPICategoryFileTimestamp"
  restore_manifest
  use_route "$privacy_route"

  # An Objective-C selector, which nm does not list: the manifest that declares no boot time.
  cp "$fixtures/privacy-empty.xcprivacy" "$manifest"
  run "$privacy_route"
  expect_refused "$label, systemUptime undeclared" 1
  expect_err "$label, systemUptime undeclared" "systemUptime needs NSPrivacyAccessedAPICategorySystemBootTime"

  # The manifest is not a plist (the real plutil -lint refuses it), or is missing.
  cp "$fixtures/privacy-not-a-plist.xcprivacy" "$manifest"
  run "$privacy_route"
  expect_refused "$label, broken manifest" 2
  expect_err "$label, broken manifest" "plutil failed (see target/apple/${privacy_route/ipa/ios}/plutil.log)"
  rm -f "$manifest"
  run "$privacy_route"
  expect_refused "$label, no manifest" 2
  expect_err "$label, no manifest" "cp failed"
  restore_manifest

  # _fstat stays linked through std's backtrace and the two version lookups; any other caller, of
  # fs::read too, or none found, is refused.
  export CALLS_FIXTURE="$fixtures/otool-calls-file-metadata.txt"
  run "$privacy_route"
  expect_refused "$label, another _fstat caller" 1
  expect_err "$label, another _fstat caller" "_fstat needs NSPrivacyAccessedAPICategoryFileTimestamp"
  # A debug build does not inline fs::read into objc2's lookup, so its wrapper is a function too.
  export CALLS_FIXTURE="$fixtures/otool-calls-debug.txt"
  run "$privacy_route"
  expect_status "$label, debug calls" 0
  if [[ "$out" != *"$kept_line"* ]]; then fail "$label, debug calls: _fstat is not named as kept ($out)"; fi
  export CALLS_FIXTURE="$fixtures/otool-calls-debug-wrapper.txt"
  run "$privacy_route"
  expect_refused "$label, another wrapper caller" 1
  expect_err "$label, another wrapper caller" "_fstat needs NSPrivacyAccessedAPICategoryFileTimestamp"
  export CALLS_FIXTURE="$fixtures/otool-calls-fs-read.txt"
  run "$privacy_route"
  expect_refused "$label, another fs::read caller" 1
  expect_err "$label, another fs::read caller" "_fstat needs NSPrivacyAccessedAPICategoryFileTimestamp"
  # The backtrace printer under another name, and an executable with no symbol names.
  for calls_case in renamed stripped; do
    export CALLS_FIXTURE="$fixtures/otool-calls-$calls_case.txt"
    run "$privacy_route"
    expect_refused "$label, $calls_case caller" 1
    expect_err "$label, $calls_case caller" "_fstat needs NSPrivacyAccessedAPICategoryFileTimestamp"
  done
  : >"$work/no-calls.txt"
  export CALLS_FIXTURE="$work/no-calls.txt"
  run "$privacy_route"
  expect_refused "$label, no _fstat caller found" 1
  expect_err "$label, no _fstat caller found" "_fstat needs NSPrivacyAccessedAPICategoryFileTimestamp"
  use_route "$privacy_route"

  # The code sections otool -l lists: the four known ones pass, with a data section beside them;
  # any other holds calls the check does not read.
  code_sections=""
  for section in __text __text_cold __stubs __objc_stubs; do
    code_sections+=$'Section\n  sectname '"$section"$'\n   segname __TEXT\n     flags 0x80000400\n'
  done
  code_sections+=$'Section\n  sectname __const\n   segname __TEXT\n     flags 0x00000000'
  platform_fixture="$OTOOL_FIXTURE"
  OTOOL_FIXTURE="$(with_line "$platform_fixture" "$code_sections")"
  run "$privacy_route"
  expect_status "$label, known code sections" 0
  with_line "$platform_fixture" "$code_sections"$'\nSection\n  sectname __other\n   segname __TEXT\n     flags 0x80000400' >/dev/null
  run "$privacy_route"
  expect_refused "$label, another code section" 1
  expect_err "$label, another code section" "otool: the _fstat check does not read the code section __TEXT,__other"
  use_route "$privacy_route"

  # otool prints the whole table and then fails: what it printed is not trusted.
  export CALLS_EXIT=1
  run "$privacy_route"
  expect_refused "$label, otool fails" 2
  expect_err "$label, otool fails" "otool failed (see target/apple/${privacy_route/ipa/ios}/otool-text"
  use_route "$privacy_route"

  # A tool that fails or prints nothing leaves nothing to check, so it is not a pass.
  export NM_UNDEFINED_EXIT=1
  run "$privacy_route"
  expect_refused "$label, nm -u fails" 2
  expect_err "$label, nm -u fails" "nm failed (see target/apple/${privacy_route/ipa/ios}/nm-undefined"
  use_route "$privacy_route"
  export NM_UNDEFINED="$work/no-calls.txt"
  run "$privacy_route"
  expect_refused "$label, nm -u prints nothing" 2
  expect_err "$label, nm -u prints nothing" "nm failed"
  use_route "$privacy_route"
  export STRINGS_EXIT=1
  run "$privacy_route"
  expect_refused "$label, strings fails" 2
  expect_err "$label, strings fails" "strings failed (see target/apple/${privacy_route/ipa/ios}/strings"
  use_route "$privacy_route"
  export STRINGS_FIXTURE="$work/no-calls.txt"
  run "$privacy_route"
  expect_refused "$label, strings prints nothing" 2
  expect_err "$label, strings prints nothing" "strings failed"
done

# Each simulator slice is read: _stat in the x86_64 slice alone fails the route and is named.
use_route sim
export NM_UNDEFINED_X86_64="$fixtures/nm-undefined-stat.txt"
run sim
expect_refused "sim privacy, x86_64 slice" 1
expect_err "sim privacy, x86_64 slice" "(x86_64 slice)"
use_route sim
run sim
for slice in arm64 x86_64; do
  for slice_call in "nm|-arch $slice -u" "strings|-arch $slice -a" "otool|-arch $slice -l" \
    "otool|-arch $slice -v -V -s __TEXT __text" "otool|-arch $slice -v -V -s __TEXT __text_cold"; do
    if ! printf '%s\n' "$calls" | command grep -qxF -- "${slice_call%%|*}|$xcode|0|unset|${slice_call#*|} $sim_app/FramebindGallery"; then
      fail "sim privacy: no call '$slice_call' on the executable ($calls)"
    fi
  done
done
if [ "$(command cat "$STUB_LOG"/swiftc-args.* | command grep -cxF -- "-dead_strip")" != 2 ]; then
  fail "sim swiftc: not both calls have -dead_strip"
fi

# Every API of Apple's list, in the form a linked executable shows it: a C function, a Foundation
# constant or class in nm's table, an Objective-C selector or class name among the strings.
use_route ipa
cp "$fixtures/privacy-empty.xcprivacy" "$manifest"
export CALLS_FIXTURE="$fixtures/otool-calls-file-metadata.txt"
echo "_objc_msgSend" >"$work/no-names.txt"
while read -r api_source api_name api_category <&3; do
  export NM_UNDEFINED="$work/no-names.txt" STRINGS_FIXTURE="$work/no-names.txt"
  api_line="$(with_line "$work/no-names.txt" "$api_name")"
  if [ "$api_source" = nm ]; then export NM_UNDEFINED="$api_line"; else export STRINGS_FIXTURE="$api_line"; fi
  run ipa
  expect_refused "ipa privacy, $api_name" 1
  expect_err "ipa privacy, $api_name" "$api_name needs NSPrivacyAccessedAPICategory$api_category"
done 3<<'APIS'
nm _stat FileTimestamp
nm _fstat FileTimestamp
nm _fstatat FileTimestamp
nm _lstat FileTimestamp
nm _getattrlist FileTimestamp
nm _getattrlistbulk FileTimestamp
nm _fgetattrlist FileTimestamp
nm _getattrlistat FileTimestamp
nm _NSFileCreationDate FileTimestamp
nm _NSFileModificationDate FileTimestamp
nm _NSURLContentModificationDateKey FileTimestamp
nm _NSURLCreationDateKey FileTimestamp
strings fileModificationDate FileTimestamp
nm _mach_absolute_time SystemBootTime
strings systemUptime SystemBootTime
nm _statfs DiskSpace
nm _statvfs DiskSpace
nm _fstatfs DiskSpace
nm _fstatvfs DiskSpace
nm _NSURLVolumeAvailableCapacityKey DiskSpace
nm _NSURLVolumeAvailableCapacityForImportantUsageKey DiskSpace
nm _NSURLVolumeAvailableCapacityForOpportunisticUsageKey DiskSpace
nm _NSURLVolumeTotalCapacityKey DiskSpace
nm _NSFileSystemFreeSize DiskSpace
nm _NSFileSystemSize DiskSpace
strings activeInputModes ActiveKeyboards
nm _OBJC_CLASS_$_NSUserDefaults UserDefaults
strings NSUserDefaults UserDefaults
APIS
# The getattrlist family is in two categories; either declaration covers it.
cp "$fixtures/privacy-disk-space.xcprivacy" "$manifest"
NM_UNDEFINED="$(with_line "$work/no-names.txt" _getattrlist)"
export NM_UNDEFINED STRINGS_FIXTURE="$work/no-names.txt"
run ipa
expect_status "ipa privacy, getattrlist under disk space" 0
restore_manifest

# The Mac and Catalyst bundles get no manifest and no check (macOS is not in Apple's list, and
# Catalyst is a local check that is not shipped), with a symbol that fails the ipa route; nor do
# the twin's routes, which are never submitted. Of these only mac links with -dead_strip.
rm -f "$manifest"
for other in mac catalyst twin twin-mac twin-ipa twin-sim; do
  use_route "$other"
  case "$other" in
    twin-mac) export OTOOL_FIXTURE="$fixtures/otool-macos-pass.txt" ;;
    twin-ipa) export OTOOL_FIXTURE="$ios_otool" ;;
    twin-sim) export OTOOL_FIXTURE="$sim_otool" ;;
  esac
  export NM_UNDEFINED="$fixtures/nm-undefined-stat.txt"
  run "$other"
  expect_status "$other, no privacy check" 0
  # `nm -u` on the executable is the check's; on the archive it is the launch-symbol check's.
  if [[ "$calls" == *"strings|"* || "$calls" == *"-v -V"* ]] \
    || printf '%s\n' "$calls" | command grep -qE '^nm\|.*-u .*/FramebindGallery$'; then fail "$other: the required-reason check ran ($calls)"; fi
  if [ -n "$(find "$fb/target/apple" -name PrivacyInfo.xcprivacy)" ]; then fail "$other: the bundle holds a privacy manifest"; fi
  if [ "$other" != mac ] && command grep -qxF -- "-dead_strip" "$STUB_LOG/swiftc-args"; then fail "$other: swiftc got -dead_strip"; fi
done
restore_manifest
reset_stubs

# --- Launch symbols: UIKit names newer than iOS 16 in the archive, for ipa, sim and catalyst ------
# The passing fixture holds the archive's other UIAccessibility names and a longer name with a
# listed one inside; the failing one adds a listed name, and the other two are added in turn.
for launch_route in ipa sim catalyst; do
  for launch_name in _UIAccessibilityTraitToggleButton _UIAccessibilitySpeechAttributeAnnouncementPriority \
    _UIAccessibilityPriorityHigh; do
    use_route "$launch_route"
    if [ "$launch_name" = _UIAccessibilityTraitToggleButton ]; then
      export NM_ARCHIVE_UNDEFINED="$fixtures/nm-archive-undefined-toggle.txt"
    else
      NM_ARCHIVE_UNDEFINED="$(with_line "$fixtures/nm-archive-undefined-pass.txt" "$launch_name")"
      export NM_ARCHIVE_UNDEFINED
    fi
    run "$launch_route"
    expect_refused "$launch_route, $launch_name" 1
    expect_err "$launch_route, $launch_name" "nm: the archive needs $launch_name, which exists from iOS 17"
    if [[ "$calls" == *swiftc* ]]; then fail "$launch_route, $launch_name: swiftc ran"; fi
  done
  # Object names and no symbol: nothing was read.
  use_route "$launch_route"
  printf '%s\n' 'libframebind_gallery_apple.a(core.o):' >"$work/no-archive-names.txt"
  export NM_ARCHIVE_UNDEFINED="$work/no-archive-names.txt"
  run "$launch_route"
  expect_refused "$launch_route, nm -u prints no archive symbol" 2
  expect_err "$launch_route, nm -u prints no archive symbol" "nm failed (see target/apple/"
done
use_route sim
export NM_ARCHIVE_UNDEFINED_X86_64="$fixtures/nm-archive-undefined-toggle.txt"
run sim
expect_refused "sim launch symbols, x86_64 archive" 1
# The Mac library has no UIKit: the mac route does not read for them.
use_route mac
export NM_ARCHIVE_UNDEFINED="$fixtures/nm-archive-undefined-toggle.txt"
run mac
expect_status "mac, no launch-symbol check" 0
if [[ "$calls" == *"|-u "* ]]; then fail "mac: the launch-symbol check ran ($calls)"; fi
reset_stubs

# --- A missing icon fails every app route before the signature -------------------------------------
# actool exits 0 when the catalog holds no image for the platform; the route reads what it wrote.
for entry in "catalyst|otool-pass.txt" "mac|otool-macos14-pass.txt" "ipa|otool-platform-2.txt" \
  "sim|otool-sim-pass.txt"; do
  icon_route="${entry%%|*}"
  export OTOOL_FIXTURE="$fixtures/${entry#*|}" ACTOOL_PARTIAL=empty
  run "$icon_route"
  expect_status "$icon_route icon catalog missing" 1
  expect_err "$icon_route icon catalog missing" "actool wrote no Assets.car"
  expect_one_line "$icon_route icon catalog missing"
  if [[ "$(tools_of)" == *codesign* ]]; then fail "$icon_route icon catalog missing: codesign ran"; fi
  export ACTOOL_PARTIAL=nokeys
  run "$icon_route"
  expect_status "$icon_route icon keys missing" 1
  expect_err "$icon_route icon keys missing" "the bundle's Info.plist has no CFBundleIconName"
  expect_one_line "$icon_route icon keys missing"
  if [[ "$(tools_of)" == *codesign* ]]; then fail "$icon_route icon keys missing: codesign ran"; fi
  reset_stubs
done

# --- codegen: the arm64 libraries on forge through the wrapper, x86_64 on LLVM -------------------
forge_dir="$fb/target/forge"
plugin_path="$FORGE_HOME/backend/librustc_codegen_forge.dylib"
# What a forge cargo call sees: the wrapper, the plugin, LTO off, the forge folder, and no inherited
# FORGE_LTO, __FORGE_LLVM_CODEGEN or FORGE_HOME.
forge_seen="$fb/scripts/forge-rustc.sh|$plugin_path|false|$forge_dir|unset|unset|unset"

# The variables (fields 2 to 8 of the stub's line) the cargo call for target $1 saw.
cargo_vars_for() {
  printf '%s\n' "$forge_vars" | awk -F'|' -v t="$1" \
    '$1 == "cargo" && index(" " $9 " ", " --target " t " ") { print $2 "|" $3 "|" $4 "|" $5 "|" $6 "|" $7 "|" $8 }'
}

# Every call other than cargo's (xcrun as swiftc, actool and lipo, nm, otool, codesign, plutil,
# zip, ditto, the app) saw none of the four variables a forge build sets.
expect_no_forge_vars_outside_cargo() {
  local line
  line="$(printf '%s\n' "$forge_vars" | awk -F'|' 'NF && $1 != "cargo" && ($2 != "unset" || $3 != "unset" || $4 != "unset" || $5 != "unset")')"
  if [ -n "$line" ]; then fail "$1: a step other than cargo saw a forge variable ($line)"; fi
}

expect_forge_cargo() {
  local got
  got="$(cargo_vars_for "$2")"
  if [ "$got" != "$forge_seen" ]; then fail "$1: cargo for $2 saw '$got', expected '$forge_seen'"; fi
}

# The cargo call for $2 saw none of the forge variables and CARGO_TARGET_DIR $3 ("unset" for none).
expect_llvm_cargo() {
  local got
  got="$(cargo_vars_for "$2" | awk -F'|' '{ print $1 "|" $2 "|" $3 "|" $4 }')"
  if [ "$got" != "unset|unset|unset|$3" ]; then fail "$1: cargo for $2 saw '$got', expected no forge variable"; fi
}

forge_calls() { printf '%s\n' "$calls" | awk -F'|' '$1 == "forge-pin" || $1 == "forge-units" { print $1 " " $5 }'; }

expect_no_forge_step() {
  if [ -n "$(forge_calls)" ]; then fail "$1: a forge step ran ($(forge_calls))"; fi
  if [ -n "$(printf '%s\n' "$forge_vars" | awk -F'|' 'NF && ($2 != "unset" || $3 != "unset" || $4 != "unset")')" ]; then
    fail "$1: a call saw a forge variable"
  fi
}

units_args() { echo "forge-units check $forge_dir/framebind-forge-units.log $1 framebind-gallery-apple $2"; }

write_pin forge

# catalyst: the pin check once, before the first cargo call; a units check after each forge cargo
# call (the Catalyst library and the iPhone link check); swiftc links the forge archive.
reset_stubs
run catalyst
expect_status "forge catalyst" 0
want="xcrun forge-pin cargo forge-units nm nm xcrun xcrun codesign otool cargo forge-units "
if [ "$(tools_of)" != "$want" ]; then fail "forge catalyst order: '$(tools_of)', expected '$want'"; fi
want_forge="forge-pin check"$'\n'"$(units_args aarch64-apple-ios-macabi debug)"$'\n'"$(units_args aarch64-apple-ios debug)"
if [ "$(forge_calls)" != "$want_forge" ]; then fail "forge catalyst: forge steps '$(forge_calls)'"; fi
expect_forge_cargo "forge catalyst" aarch64-apple-ios-macabi
expect_forge_cargo "forge catalyst" aarch64-apple-ios
expect_no_forge_vars_outside_cargo "forge catalyst"
if ! command grep -qxF "$forge_dir/aarch64-apple-ios-macabi/debug/libframebind_gallery_apple.a" "$STUB_LOG/swiftc-args"; then
  fail "forge catalyst: swiftc has no archive from target/forge"
fi
if [[ "$(printf '%s\n' "$calls" | awk -F'|' '$1 == "cargo"')" != *"|16.0|build -p framebind-gallery-apple --target aarch64-apple-ios-macabi"* ]]; then
  fail "forge catalyst: the cargo call lost IPHONEOS_DEPLOYMENT_TARGET=16.0"
fi
want_out="ok sdk"$'\n'"ok forge-pin"$'\n'"forge-units: 53 units of framebind-gallery-apple for aarch64-apple-ios-macabi debug on forge; llvm_units: none"$'\n'"ok cargo"$'\n'"ok nm"$'\n'"ok swiftc"$'\n'"ok icon"$'\n'"ok paths"$'\n'"ok codesign"$'\n'"ok otool"$'\n'"forge-units: 53 units of framebind-gallery-apple for aarch64-apple-ios debug on forge; llvm_units: none"$'\n'"ok cargo-ios"$'\n'"bundle: target/apple/catalyst/Framebind Gallery.app"
if [ "$out" != "$want_out" ]; then fail "forge catalyst: output is '$out'"; fi

run catalyst --release --check
expect_status "forge catalyst release check" 0
if [ "$(forge_calls)" != "forge-pin check"$'\n'"$(units_args aarch64-apple-ios-macabi release)"$'\n'"$(units_args aarch64-apple-ios release)" ]; then
  fail "forge catalyst release: forge steps '$(forge_calls)'"
fi
expect_forge_cargo "forge catalyst release" aarch64-apple-ios-macabi
expect_no_forge_vars_outside_cargo "forge catalyst release check"
if ! command grep -qxF "$forge_dir/aarch64-apple-ios-macabi/release/libframebind_gallery_apple.a" "$STUB_LOG/swiftc-args"; then
  fail "forge catalyst release: swiftc has no release archive from target/forge"
fi

# A caller's CARGO_TARGET_DIR does not move a forge build: its folder is target/forge.
export CARGO_TARGET_DIR="$work/elsewhere"
run catalyst
unset CARGO_TARGET_DIR
expect_status "forge catalyst, own CARGO_TARGET_DIR" 0
expect_forge_cargo "forge catalyst, own CARGO_TARGET_DIR" aarch64-apple-ios-macabi
rm -rf "$work/elsewhere"

# forge's knobs are not passed on: an inherited FORGE_LTO, __FORGE_LLVM_CODEGEN or FORGE_HOME
# reaches no forge cargo call; FORGE_HOME still names the plugin's home.
export FORGE_LTO=1 __FORGE_LLVM_CODEGEN=1
run catalyst
unset FORGE_LTO __FORGE_LLVM_CODEGEN
expect_status "forge catalyst, inherited knobs" 0
expect_forge_cargo "forge catalyst, inherited knobs" aarch64-apple-ios-macabi
# Without FORGE_HOME the plugin is in ~/.forge.
saved_forge_home="$FORGE_HOME"
unset FORGE_HOME
HOME="$work/home" run catalyst
export FORGE_HOME="$saved_forge_home"
expect_status "forge catalyst, no FORGE_HOME" 0
if [ "$(cargo_vars_for aarch64-apple-ios-macabi | awk -F'|' '{ print $2 }')" != "$work/home/.forge/backend/librustc_codegen_forge.dylib" ]; then
  fail "forge catalyst, no FORGE_HOME: plugin '$(cargo_vars_for aarch64-apple-ios-macabi)'"
fi

# mac: the darwin library on forge, with its own deployment target.
export OTOOL_FIXTURE="$fixtures/otool-macos14-pass.txt"
run mac --check
expect_status "forge mac" 0
want="xcrun forge-pin cargo forge-units nm xcrun xcrun codesign otool FramebindGallery "
if [ "$(tools_of)" != "$want" ]; then fail "forge mac order: '$(tools_of)', expected '$want'"; fi
if [ "$(forge_calls)" != "forge-pin check"$'\n'"$(units_args aarch64-apple-darwin debug)" ]; then
  fail "forge mac: forge steps '$(forge_calls)'"
fi
expect_forge_cargo "forge mac" aarch64-apple-darwin
expect_no_forge_vars_outside_cargo "forge mac"
if [ "$(printf '%s\n' "$macos_targets" | awk -F'|' '$1 == "cargo" { print $2 }')" != 14.0 ]; then
  fail "forge mac: cargo lost MACOSX_DEPLOYMENT_TARGET=14.0 ($macos_targets)"
fi
if ! command grep -qxF "$forge_dir/aarch64-apple-darwin/debug/libframebind_gallery_apple.a" "$STUB_LOG/swiftc-args"; then
  fail "forge mac: swiftc has no archive from target/forge"
fi
reset_stubs

# ipa: the iPhone library on forge.
export OTOOL_FIXTURE="$fixtures/otool-platform-2.txt"
run ipa --release
expect_status "forge ipa" 0
want="xcrun forge-pin cargo forge-units nm nm xcrun xcrun xcrun nm strings otool otool otool ${ipa_extension}codesign otool zip "
if [ "$(tools_of | sed 's/plutil //g')" != "$want" ]; then fail "forge ipa order: '$(tools_of)', expected '$want' with plutil"; fi
if [ "$(forge_calls)" != "forge-pin check"$'\n'"$(units_args aarch64-apple-ios release)" ]; then
  fail "forge ipa: forge steps '$(forge_calls)'"
fi
expect_forge_cargo "forge ipa" aarch64-apple-ios
expect_no_forge_vars_outside_cargo "forge ipa"
if ! command grep -qxF "$forge_dir/aarch64-apple-ios/release/libframebind_gallery_apple.a" "$STUB_LOG/swiftc-args"; then
  fail "forge ipa: swiftc has no archive from target/forge"
fi
reset_stubs

# sim: the arm64 slice on forge; the x86_64 slice on LLVM, built and read as before.
export OTOOL_FIXTURE="$fixtures/otool-sim-pass.txt"
run sim --release
expect_status "forge sim" 0
want="xcrun forge-pin cargo forge-units cargo nm nm nm nm xcrun xcrun xcrun xcrun xcrun xcrun xcrun nm strings otool otool otool nm strings otool otool otool ${sim_extension}codesign otool otool ditto "
if [ "$(tools_of | sed 's/plutil //g')" != "$want" ]; then fail "forge sim order: '$(tools_of)', expected '$want' with plutil"; fi
if [ "$(forge_calls)" != "forge-pin check"$'\n'"$(units_args aarch64-apple-ios-sim release)" ]; then
  fail "forge sim: forge steps '$(forge_calls)'"
fi
expect_forge_cargo "forge sim" aarch64-apple-ios-sim
expect_llvm_cargo "forge sim" x86_64-apple-ios unset
expect_no_forge_vars_outside_cargo "forge sim"
if [ "$(cargo_vars_for x86_64-apple-ios | awk -F'|' '{ print $7 }')" != "$FORGE_HOME" ]; then
  fail "forge sim: the x86_64 call lost the caller's FORGE_HOME"
fi
for want_arg in "$forge_dir/aarch64-apple-ios-sim/release/libframebind_gallery_apple.a" \
  "$fb/target/x86_64-apple-ios/release/libframebind_gallery_apple.a"; do
  if ! command cat "$STUB_LOG"/swiftc-args.* | command grep -qxF -- "$want_arg"; then fail "forge sim: swiftc has no '$want_arg'"; fi
done
# The x86_64 slice follows the caller's CARGO_TARGET_DIR, as before.
export CARGO_TARGET_DIR="$work/elsewhere"
run sim
unset CARGO_TARGET_DIR
expect_status "forge sim, own CARGO_TARGET_DIR" 0
expect_forge_cargo "forge sim, own CARGO_TARGET_DIR" aarch64-apple-ios-sim
expect_llvm_cargo "forge sim, own CARGO_TARGET_DIR" x86_64-apple-ios "$work/elsewhere"
if ! command cat "$STUB_LOG"/swiftc-args.* | command grep -qxF -- "$work/elsewhere/x86_64-apple-ios/debug/libframebind_gallery_apple.a"; then
  fail "forge sim, own CARGO_TARGET_DIR: swiftc has no x86_64 archive from it"
fi
rm -rf "$work/elsewhere"
reset_stubs

# The twins build no Rust: no pin is read, no forge step runs, and --codegen is refused.
for twin_route in twin twin-mac twin-ipa twin-sim; do
  case "$twin_route" in
    twin-mac) export OTOOL_FIXTURE="$fixtures/otool-macos-pass.txt" ;;
    twin-ipa) export OTOOL_FIXTURE="$fixtures/otool-platform-2.txt" ;;
    twin-sim) export OTOOL_FIXTURE="$fixtures/otool-sim-pass.txt" ;;
  esac
  mv "$fb/scripts/forge/pin.txt" "$work/pin.aside"
  run "$twin_route"
  mv "$work/pin.aside" "$fb/scripts/forge/pin.txt"
  expect_status "$twin_route with no pin" 0
  expect_no_forge_step "$twin_route with no pin"
  run "$twin_route"
  expect_status "$twin_route on a forge pin" 0
  expect_no_forge_step "$twin_route on a forge pin"
  run "$twin_route" --codegen llvm
  expect_status "$twin_route --codegen" 64
  expect_no_tool "$twin_route --codegen"
  reset_stubs
done

# --codegen llvm over a forge pin builds as the llvm pin does: the same calls, the same variables.
for entry in "catalyst|otool-pass.txt" "mac|otool-macos14-pass.txt" "ipa|otool-platform-2.txt" \
  "sim|otool-sim-pass.txt"; do
  llvm_route="${entry%%|*}"
  export OTOOL_FIXTURE="$fixtures/${entry#*|}"
  write_pin llvm
  run "$llvm_route"
  expect_status "$llvm_route on an llvm pin" 0
  expect_no_forge_step "$llvm_route on an llvm pin"
  pin_calls="$calls" pin_vars="$forge_vars" pin_out="$out"
  write_pin forge
  run "$llvm_route" --codegen llvm
  expect_status "$llvm_route --codegen llvm" 0
  expect_no_forge_step "$llvm_route --codegen llvm"
  if [ "$calls" != "$pin_calls" ] || [ "$forge_vars" != "$pin_vars" ]; then
    fail "$llvm_route --codegen llvm: the calls differ from the llvm pin's"
  fi
  if [ "$out" != "$pin_out" ]; then fail "$llvm_route --codegen llvm: output '$out', the llvm pin's '$pin_out'"; fi
  # No pin is read for --codegen llvm.
  mv "$fb/scripts/forge/pin.txt" "$work/pin.aside"
  run "$llvm_route" --codegen llvm
  mv "$work/pin.aside" "$fb/scripts/forge/pin.txt"
  expect_status "$llvm_route --codegen llvm with no pin" 0
  reset_stubs
done

# The rustflags sources and RUSTC_WORKSPACE_WRAPPER the cargo call for target $1 saw.
rustflags_for() {
  printf '%s\n' "$rustflags" | awk -F'|' -v t="$1" \
    '$1 == "cargo" && index(" " $7 " ", " --target " t " ") { print $2 "|" $3 "|" $4 "|" $5 "|" $6 }'
}
# The script adds the flags for the builder's folders to CARGO_ENCODED_RUSTFLAGS, after the caller's.
without_path_flags() { tr '\037' '~' | sed -E 's/(~--remap-path-prefix=[^~|]*)+//g'; }
# Inherited rustflags and RUSTC_WORKSPACE_WRAPPER reach no forge cargo call, since a flag there
# changes forge's code with no error; the LLVM calls (the x86_64 slice, every call of an llvm
# build) still get them, as before forge.
inherited="-Cinherited|-Cinherited|-Cinherited|-Cinherited|/inherited-wrapper"
export RUSTFLAGS=-Cinherited CARGO_ENCODED_RUSTFLAGS=-Cinherited CARGO_BUILD_RUSTFLAGS=-Cinherited \
  RUSTC_WORKSPACE_WRAPPER=/inherited-wrapper
for triple in aarch64-apple-ios-macabi aarch64-apple-ios aarch64-apple-ios-sim aarch64-apple-darwin \
  x86_64-apple-ios; do
  export "CARGO_TARGET_$(printf '%s' "$triple" | tr 'a-z-' 'A-Z_')_RUSTFLAGS=-Cinherited"
done
for entry in "catalyst|otool-pass.txt|aarch64-apple-ios-macabi aarch64-apple-ios" \
  "mac|otool-macos14-pass.txt|aarch64-apple-darwin" "ipa|otool-platform-2.txt|aarch64-apple-ios" \
  "sim|otool-sim-pass.txt|aarch64-apple-ios-sim"; do
  flags_route="${entry%%|*}"
  rest="${entry#*|}"
  export OTOOL_FIXTURE="$fixtures/${rest%%|*}"
  for codegen_arg in forge llvm; do
    run "$flags_route" --codegen "$codegen_arg"
    expect_status "$flags_route --codegen $codegen_arg, inherited rustflags" 0
    for triple in ${rest#*|}; do
      want="unset|unset|unset|unset|unset"
      if [ "$codegen_arg" = llvm ]; then want="$inherited"; fi
      got="$(rustflags_for "$triple" | without_path_flags)"
      if [ "$got" != "$want" ]; then
        fail "$flags_route --codegen $codegen_arg, inherited rustflags: cargo for $triple saw '$got', expected '$want'"
      fi
    done
    if [ "$flags_route" = sim ] && [ "$(rustflags_for x86_64-apple-ios | without_path_flags)" != "$inherited" ]; then
      fail "sim --codegen $codegen_arg, inherited rustflags: the x86_64 call saw '$(rustflags_for x86_64-apple-ios)'"
    fi
  done
  reset_stubs
done
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_RUSTFLAGS RUSTC_WORKSPACE_WRAPPER
for name in $(compgen -e); do
  case "$name" in CARGO_TARGET_*_RUSTFLAGS) unset "$name" ;; esac
done
# The llvm pin's cargo call holds exactly today's variables: none of forge's, the caller's folder.
write_pin llvm
export CARGO_TARGET_DIR="$work/elsewhere"
run catalyst
unset CARGO_TARGET_DIR
expect_llvm_cargo "llvm pin, own CARGO_TARGET_DIR" aarch64-apple-ios-macabi "$work/elsewhere"
rm -rf "$work/elsewhere"
run catalyst --codegen forge
expect_status "--codegen forge over an llvm pin" 0
expect_forge_cargo "--codegen forge over an llvm pin" aarch64-apple-ios-macabi
write_pin forge

# Bad codegen arguments and pins: no tool runs.
for bad in "--codegen" "--codegen gcc" "--codegen llvm --codegen llvm" "--codegen forge --codegen llvm"; do
  # shellcheck disable=SC2086 # each entry is the argument list
  run catalyst $bad
  expect_status "catalyst $bad" 64
  expect_no_tool "catalyst $bad"
done
write_pin cranelift
run catalyst
expect_status "pin with an unknown codegen" 2
expect_err "pin with an unknown codegen" "scripts/forge/pin.txt: codegen is neither forge nor llvm"
expect_one_line "pin with an unknown codegen"
expect_no_tool "pin with an unknown codegen"
rm -f "$fb/scripts/forge/pin.txt"
run ipa
expect_status "no pin" 2
expect_err "no pin" "scripts/forge/pin.txt not found"
expect_one_line "no pin"
expect_no_tool "no pin"
printf 'codegen=forge\n' >"$fb/scripts/forge/pin.txt"
run sim
expect_status "a forge pin with no plugin line" 2
expect_err "a forge pin with no plugin line" "scripts/forge/pin.txt has no plugin line"
expect_one_line "a forge pin with no plugin line"
expect_no_tool "a forge pin with no plugin line"
write_pin forge

# A failing pin check stops the build before any cargo call, with one line that names its log.
for route_name in catalyst mac ipa sim; do
  export FORGE_PIN_EXIT=2
  run "$route_name"
  unset FORGE_PIN_EXIT
  expect_status "$route_name, failing pin check" 2
  expect_err "$route_name, failing pin check" "forge-pin.sh check failed (see target/apple/"
  expect_one_line "$route_name, failing pin check"
  if [[ "$(tools_of)" == *cargo* ]]; then fail "$route_name, failing pin check: cargo ran"; fi
done

# A failing forge cargo call skips the units check.
export CARGO_EXIT=101
run catalyst
reset_stubs
expect_status "forge, failing cargo" 2
expect_one_line "forge, failing cargo"
if [[ "$(tools_of)" == *forge-units* ]]; then fail "forge, failing cargo: forge-units.sh ran"; fi

# A crate not on forge fails the build (exit 1) before nm; a units check that cannot run is a tool
# failure (exit 2). Each prints one line, none of the check's own.
for entry in "1|a crate of the library was not compiled by forge" "2|forge-units.sh failed"; do
  export FORGE_UNITS_EXIT="${entry%%|*}"
  run catalyst
  unset FORGE_UNITS_EXIT
  expect_status "forge units exit ${entry%%|*}" "${entry%%|*}"
  expect_err "forge units exit ${entry%%|*}" "${entry#*|} (see target/apple/catalyst/forge-units.log)"
  expect_one_line "forge units exit ${entry%%|*}"
  if [[ "$(tools_of)" == *nm* ]]; then fail "forge units exit ${entry%%|*}: nm ran"; fi
done
# In the sim route the x86_64 slice is never checked, and a failing arm64 check stops before it.
export FORGE_UNITS_EXIT=1 OTOOL_FIXTURE="$fixtures/otool-sim-pass.txt"
run sim
unset FORGE_UNITS_EXIT
expect_status "forge sim, units fail" 1
expect_err "forge sim, units fail" "(see target/apple/sim/forge-units-arm64.log)"
if [ "$(printf '%s\n' "$calls" | awk -F'|' '$1 == "cargo"' | wc -l | tr -d ' ')" != 1 ]; then
  fail "forge sim, units fail: the x86_64 cargo call ran"
fi
reset_stubs
write_pin llvm

# --- the bundle's assets ----------------------------------------------------------------------------
# Each gallery route copies the assets folder into the bundle, before the signature: Contents/
# Resources/assets/ in a Mac or Catalyst app, assets/ at the root of an iPhone or simulator app.
reset_stubs
for route in catalyst mac ipa sim; do
  export OTOOL_FIXTURE
  OTOOL_FIXTURE="$(otool_for "$route")"
  run "$route" --assets "$fixtures/assets"
  expect_status "assets, $route" 0
  placed="$(assets_in "$route")"
  for file in images/grey.png notes/note.txt; do
    if ! cmp -s "$fixtures/assets/$file" "$placed/$file"; then fail "assets, $route: $file is not in the bundle's assets/"; fi
  done
  if [ "$(cd "$placed" && find . -type f | wc -l | tr -d ' ')" != 2 ]; then fail "assets, $route: assets/ holds other files"; fi
  if [[ "$out" != *"ok assets"*"ok codesign"* ]]; then fail "assets, $route: the copy is not before the signature ($out)"; fi
  # No folder given and none at the default place: no assets/.
  run "$route"
  expect_status "no assets, $route" 0
  if [ -e "$(assets_in "$route")" ]; then fail "no assets, $route: an assets/ was made"; fi
done

# The default folder is the one the Android gallery packs.
mkdir -p "$fb/android/gallery/src/main/assets/images"
cp "$fixtures/assets/images/grey.png" "$fb/android/gallery/src/main/assets/images/"
export OTOOL_FIXTURE="$fixtures/otool-macos14-pass.txt"
run mac
expect_status "default assets" 0
if ! cmp -s "$fixtures/assets/images/grey.png" "$(assets_in mac)/images/grey.png"; then fail "default assets: the gallery's folder was not copied"; fi

# --assets takes another folder in place of the default.
other="$work/other-assets"
mkdir -p "$other"
printf 'other\n' >"$other/only.txt"
run mac --assets "$other"
expect_status "other assets" 0
if [ "$(cd "$(assets_in mac)" && find . -type f)" != "./only.txt" ]; then fail "other assets: assets/ is not the given folder"; fi
rm -rf "$fb/android"

# A refused folder fails the route with exit 1 and one line that names the route, before the
# signature.
bad="$work/bad-assets"
refuse_assets() {
  local label="$1" route="$2" want="$3"
  export OTOOL_FIXTURE
  OTOOL_FIXTURE="$(otool_for "$route")"
  run "$route" --assets "$bad"
  expect_status "$label" 1
  expect_err "$label" "check failed: $route: $want"
  expect_one_line "$label"
  if [[ "$(tools_of)" == *codesign* ]]; then fail "$label: codesign ran"; fi
  rm -rf "$bad"
}
for route in catalyst mac ipa sim; do
  mkdir -p "$bad/images"
  printf 'x' >"$bad/images/a.png"
  ln -s "$bad/images/a.png" "$bad/images/link.png"
  refuse_assets "assets link, $route" "$route" "a symbolic link in the assets folder"
done
# APFS folds case by default, so the two names live on a case-sensitive disk image of the test's own
# ($case_mount, set with the EXIT trap).
hdiutil create -quiet -size 8m -fs "Case-sensitive APFS" -volname framebind-case "$work/case.dmg"
hdiutil attach -quiet -nobrowse -mountpoint "$case_mount" "$work/case.dmg"
bad="$case_mount/bad-assets"
mkdir -p "$bad"
printf 'x' >"$bad/Photo.png"
printf 'y' >"$bad/photo.png"
refuse_assets "assets case" mac "two assets paths that differ only in case"
# A pair outside ASCII passes the case check; APFS merges it in the bundle, and the counts after
# the copy catch it.
mkdir -p "$bad/images"
printf 'x' >"$bad/images/"$'\xc3\x84'".png"
printf 'y' >"$bad/images/"$'\xc3\xa4'".png"
refuse_assets "assets merged in the bundle" sim "two assets paths that are one file in the bundle"
hdiutil detach -quiet "$case_mount"
bad="$work/bad-assets"
mkdir -p "$bad"
printf 'x' >"$bad/a"$'\n'"b.png"
refuse_assets "assets newline" mac "an assets path the asset path rules refuse"
mkdir -p "$bad/images"
printf 'x' >"$bad/images/a"$'\001'"b.png"
refuse_assets "assets control character" catalyst "an assets path the asset path rules refuse"
mkdir -p "$bad"
printf 'x' >"$bad/a:b.png"
refuse_assets "assets colon" ipa "an assets path the asset path rules refuse"
mkdir -p "$bad"
printf 'x' >"$bad/a\\b.png"
refuse_assets "assets backslash" sim "an assets path the asset path rules refuse"
mkdir -p "$bad"
mkfifo "$bad/pipe.png"
refuse_assets "assets fifo" catalyst "a file in the assets folder that is not a regular file"
mkdir -p "$bad"
printf 'x' >"$bad/...png"
export OTOOL_FIXTURE="$fixtures/otool-macos14-pass.txt"
run mac --assets "$bad"
expect_status "assets dots in a name" 0
rm -rf "$bad"
# A leading dot is a name the asset path rules accept, so the file is copied.
mkdir -p "$bad/images"
printf 'x' >"$bad/.hidden"
printf 'y' >"$bad/images/.DS_Store"
run mac --assets "$bad"
expect_status "assets dot-files" 0
for file in .hidden images/.DS_Store; do
  if ! cmp -s "$bad/$file" "$(assets_in mac)/$file"; then fail "assets dot-files: $file is not in the bundle's assets/"; fi
done
rm -rf "$bad"

# --assets twice, with no folder, with a folder that does not exist, and on a twin route: 64.
run mac --assets "$fixtures/assets" --assets "$fixtures/assets"
expect_status "assets twice" 64
run mac --assets
expect_status "assets with no folder" 64
run ipa --assets "$work/no-such-folder"
expect_status "assets missing folder" 64
expect_no_tool "assets missing folder"
run twin-mac --assets "$fixtures/assets"
expect_status "assets on a twin" 64
reset_stubs

# --- the image frameworks ---------------------------------------------------------------------------
# Every gallery route links ImageIO and CoreGraphics, which the Rust library's image decoder calls:
# each swiftc call carries `-framework ImageIO` and `-framework CoreGraphics`.
reset_stubs
export OTOOL_FIXTURE="$fixtures/otool-pass.txt"
for route in catalyst mac ipa sim; do
  case "$route" in
    mac) export OTOOL_FIXTURE="$fixtures/otool-macos14-pass.txt" ;;
    ipa) export OTOOL_FIXTURE="$fixtures/otool-platform-2.txt" ;;
    sim) export OTOOL_FIXTURE="$fixtures/otool-sim-pass.txt" ;;
    *) export OTOOL_FIXTURE="$fixtures/otool-pass.txt" ;;
  esac
  run "$route"
  expect_status "image frameworks, $route" 0
  for file in "$STUB_LOG"/swiftc-args.*; do
    for framework in ImageIO CoreGraphics; do
      if ! links_framework "$file" "$framework"; then fail "image frameworks, $route: $(basename "$file") lacks -framework $framework"; fi
    done
  done
done
reset_stubs

if [ "$failures" -ne 0 ]; then
  echo "$failures case(s) failed" >&2
  exit 1
fi
echo "build-apple-test.sh: all cases pass"
