#!/usr/bin/env bash
# Tests what build-apple.sh does for the plugins' Apple halves, on the stub tools of
# build-apple-test-support.sh: the frameworks the halves name, the Live Activity of the ipa and sim
# routes, and the measure build of --lab-https-ca.
# Usage: scripts/build-apple-plugins-test.sh (exits non-zero when a case fails)
set -euo pipefail

# shellcheck source=build-apple-test-support.sh
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/build-apple-test-support.sh"

# --- the plugins' Apple halves ------------------------------------------------------------------------
# Every gallery route links what the halves' manifests name, and no twin route does.
use_all_routes="catalyst mac ipa sim"
for route in $use_all_routes; do
  use_route "$route"
  run "$route"
  expect_status "half frameworks, $route" 0
  for file in "$STUB_LOG"/swiftc-args.*; do
    for framework in Network UniformTypeIdentifiers UserNotifications; do
      if ! links_framework "$file" "$framework"; then fail "half frameworks, $route: $(basename "$file") lacks -framework $framework"; fi
    done
    if [ "$(command grep -cx UserNotifications "$file")" != 1 ]; then fail "half frameworks, $route: UserNotifications is not named once"; fi
    if links_framework "$file" Security; then fail "half frameworks, $route: an ordinary build links Security"; fi
  done
done
# A manifest the script cannot read is refused before swiftc, never passed over.
gallery_toml="$fb/crates/framebind-gallery-apple/Cargo.toml"
picker_toml="$fb/plugins/file-picker/apple/Cargo.toml"
cp "$gallery_toml" "$work/gallery.kept"
cp "$picker_toml" "$work/picker.kept"
refuse_manifest() {
  use_route mac
  run mac
  expect_refused "$1" 1
  expect_err "$1" "$2"
  if [[ "$calls" == *swiftc* ]]; then fail "$1: swiftc ran"; fi
  cp "$work/gallery.kept" "$gallery_toml"
  cp "$work/picker.kept" "$picker_toml"
}
printf '[package.metadata.framebind.apple]\nframeworks = [\n    "UniformTypeIdentifiers",\n]\n' >"$picker_toml"
refuse_manifest "frameworks over lines" "plugins/file-picker/apple/Cargo.toml: frameworks is not one line of names"
printf '[package.metadata.framebind.apple]\nframeworks = ["-Xlinker"]\n' >"$picker_toml"
refuse_manifest "a flag as a framework" "plugins/file-picker/apple/Cargo.toml: frameworks is not one line of names"
# Other valid forms of the table, each of which the script does not read.
unread="plugins/file-picker/apple/Cargo.toml names frameworks in a form that this script does not read"
for form in '[package.metadata.framebind.apple] # a comment\nframeworks = ["UniformTypeIdentifiers"]' \
  '  [package.metadata.framebind.apple]\nframeworks = ["UniformTypeIdentifiers"]' \
  '[package.metadata.framebind]\napple.frameworks = ["UniformTypeIdentifiers"]' \
  '[package.metadata."framebind".apple]\n"frameworks" = ["UniformTypeIdentifiers"]' \
  '[package.metadata.framebind.apple]\n"frameworks" = ["UniformTypeIdentifiers"]' \
  '[package.metadata]\nframebind = { apple = { frameworks = ["UniformTypeIdentifiers"] } }'; do
  printf '%b\n' "$form" >"$picker_toml"
  refuse_manifest "form $form" "$unread"
done
rm "$picker_toml"
refuse_manifest "a half with no manifest" "plugins/file-picker/apple/Cargo.toml does not exist"
command grep -v '^framebind-plugin-' "$work/gallery.kept" >"$gallery_toml" || true
refuse_manifest "a gallery with no half" "names no Apple half of a plugin"
# A half that the gallery names in another form would be left out of the link.
unread="crates/framebind-gallery-apple/Cargo.toml names a plugin's Apple half in a form that this script does not read"
for form in '[dependencies.framebind-plugin-sensors-apple]\npath = "x"' '  framebind-plugin-sensors-apple = { path = "x" }' \
  '"framebind-plugin-sensors-apple" = { path = "x" }' 'sensors = { package = "framebind-plugin-sensors-apple", path = "x" }'; do
  printf '%b\n' "$form" >>"$gallery_toml"
  refuse_manifest "half $form" "$unread"
done
# Read, not passed over: a half with a digit in its name, and comments that name a table.
echo 'framebind-plugin-nfc2-apple = { path = "x" }' >>"$gallery_toml"
refuse_manifest "a half with a digit" "plugins/nfc2/apple/Cargo.toml does not exist"
printf '# frameworks = ["Fixed"] in [package.metadata.framebind.apple]\n[package]\n' >"$picker_toml"
echo '# framebind-plugin-old-apple = { path = "x" }' >>"$gallery_toml"
use_route mac
run mac
expect_status "comments alone" 0
cp "$work/gallery.kept" "$gallery_toml"
cp "$work/picker.kept" "$picker_toml"

# --- the Live Activity of the ipa and sim routes ------------------------------------------------------
for route in ipa sim; do
  use_route "$route"
  live_app="$ios_app" live_pack="$ipa_file" live_sdk="$isdk" live_platform=iPhoneOS live_suffix="" live_slices="arm64"
  live_root="Payload/"
  if [ "$route" = sim ]; then
    live_app="$sim_app" live_pack="$sim_zip" live_sdk="$ssdk" live_platform=iPhoneSimulator
    live_suffix="-simulator" live_slices="arm64 x86_64" live_root=""
  fi
  appex="$live_app/PlugIns/FramebindLiveUpdate.appex"
  label="$route live activity"
  run "$route"
  expect_status "$label" 0

  # The app: the shim in its module, without its tests, ActivityKit weak, no framework of the views.
  for file in "$STUB_LOG"/swiftc-args.*; do
    for want_arg in "${live#"$fb"/}/swift/LiveActivityShim.swift" "${live#"$fb"/}/swift/LiveAttributes.swift" "$live/include" \
      "-weak_framework" "ActivityKit"; do
      if ! has_line "$file" "$want_arg"; then fail "$label: the app's swiftc has no '$want_arg'"; fi
    done
    if links_framework "$file" ActivityKit; then fail "$label: the app links ActivityKit with -framework"; fi
    if command grep -qE 'WidgetKit|SwiftUI|/Tests/|/extension/' "$file"; then fail "$label: the app's swiftc has a file or framework of the extension or a test"; fi
  done
  expect_plist_key "$label" "$live_app/Info.plist" NSSupportsLiveActivities true raw

  # The extension: one swiftc call a slice, its entry point, its plist, its place in the package.
  n=0
  for slice in $live_slices; do
    for want_arg in "$slice-apple-ios16.1$live_suffix" "$live_sdk" "-application-extension" "-e" "_NSExtensionMain" \
      "plugins/live-update/apple/extension/LiveActivityWidget.swift" "plugins/live-update/apple/swift/LiveAttributes.swift"; do
      if ! has_line "$STUB_LOG/extension-args.$n" "$want_arg"; then fail "$label: the extension's swiftc $n has no '$want_arg'"; fi
    done
    n=$((n + 1))
  done
  if [ -e "$STUB_LOG/extension-args.$n" ]; then fail "$label: the extension's swiftc ran more than $n times"; fi
  expect_plist_key "$label" "$appex/Info.plist" CFBundleIdentifier dev.framebind.gallery.liveupdate raw
  expect_plist_key "$label" "$appex/Info.plist" CFBundleVersion 7 raw
  expect_plist_key "$label" "$appex/Info.plist" CFBundleSupportedPlatforms "[\"$live_platform\"]"
  if ! unzip -Z1 "$live_pack" 2>/dev/null | command grep -qxF -- "${live_root}Framebind Gallery.app/PlugIns/FramebindLiveUpdate.appex/FramebindLiveUpdate"; then
    fail "$label: the package has no extension"
  fi

  # Signed from the inside out: the extension, then the app, which nothing changes afterwards; the
  # app's signature is no --deep one, which would sign the extension over.
  signs="$(printf '%s\n' "$calls" | awk -F'|' '$1 == "codesign" && $5 ~ /--sign/ { print $5 }')"
  if [ "$signs" != "--force --sign - $appex"$'\n'"--force --sign - $live_app" ]; then fail "$label: the signatures are '$signs'"; fi

  # What the app loads: ActivityKit strongly or not at all, or a framework of the views.
  for entry in "strong|ActivityKit is not loaded weakly" "none|ActivityKit is not loaded weakly" \
    "WidgetKit|the app loads WidgetKit" "SwiftUI|the app loads SwiftUI"; do
    use_route "$route"
    case "${entry%%|*}" in
      strong) sed 's/LC_LOAD_WEAK_DYLIB/LC_LOAD_DYLIB/' "$OTOOL_LOAD" >"$work/load.txt" ;;
      none) command grep -v ActivityKit "$OTOOL_LOAD" >"$work/load.txt" ;;
      *) sed "s/Metal/${entry%%|*}/g" "$OTOOL_LOAD" >"$work/load.txt" ;;
    esac
    export OTOOL_LOAD="$work/load.txt"
    run "$route"
    expect_refused "$label, load ${entry%%|*}" 1
    expect_err "$label, load ${entry%%|*}" "otool: ${entry#*|} (arm64 slice)"
  done

  # An extension that starts in its own main draws nothing, so it is refused.
  use_route "$route"
  export OTOOL_STUBS="$fixtures/otool-live-stubs-own-main.txt"
  run "$route"
  expect_refused "$label, own main" 1
  expect_err "$label, own main" "the extension starts at 'its own main', not at _NSExtensionMain"

  # The extension has no privacy manifest: any API of the list is refused, one the app declares too.
  for entry in "nm|_stat needs NSPrivacyAccessedAPICategoryFileTimestamp" \
    "nm|_mach_absolute_time needs NSPrivacyAccessedAPICategorySystemBootTime" \
    "strings|systemUptime needs NSPrivacyAccessedAPICategorySystemBootTime" \
    "strings|NSUserDefaults needs NSPrivacyAccessedAPICategoryUserDefaults"; do
    use_route "$route"
    api="${entry#*|}"
    api_line="$(with_line "$NM_EXTENSION" "${api%% *}")"
    if [ "${entry%%|*}" = nm ]; then export NM_EXTENSION="$api_line"; else export STRINGS_EXTENSION="$api_line"; fi
    run "$route"
    expect_status "$label, extension ${api%% *}" 1
    expect_one_line "$label, extension ${api%% *}"
    expect_err "$label, extension ${api%% *}" "the widget extension has no privacy manifest: $api (arm64 slice)"
    if printf '%s\n' "$calls" | command grep -qxF "codesign|$xcode|0|unset|--force --sign - $live_app" || [ -e "$live_pack" ]; then
      fail "$label, extension ${api%% *}: the app was signed or packed"
    fi
  done

  # Its executable is for the route's platform, with the minimum that its Info.plist names.
  use_route "$route"
  live_platform_number=2
  if [ "$route" = sim ]; then live_platform_number=7; fi
  export OTOOL_EXTENSION="$fixtures/otool-pass.txt"
  run "$route"
  expect_status "$label, the extension's platform" 1
  expect_one_line "$label, the extension's platform"
  expect_err "$label, the extension's platform" "otool: the extension's platform is '6', expected $live_platform_number (arm64 slice)"
  use_route "$route"
  export OTOOL_EXTENSION="$OTOOL_FIXTURE"
  run "$route"
  expect_status "$label, the extension's minimum" 1
  expect_one_line "$label, the extension's minimum"
  expect_err "$label, the extension's minimum" "otool: the extension's minimum is '16.0', expected 16.1 (arm64 slice)"
  if [ -e "$live_pack" ]; then fail "$label, the extension's minimum: the app was packed"; fi

  # Its tools fail as the others do.
  use_route "$route"
  export EXTENSION_SWIFTC_EXIT=1
  run "$route"
  expect_refused "$label, the extension's swiftc fails" 2
  expect_err "$label, the extension's swiftc fails" "swiftc failed (see target/apple/${route/ipa/ios}/swiftc-extension-arm64.log)"
  use_route "$route"
  export CODESIGN_EXTENSION_EXIT=1
  run "$route"
  expect_status "$label, the extension's codesign fails" 2
  expect_one_line "$label, the extension's codesign fails"
  expect_err "$label, the extension's codesign fails" "codesign failed (see target/apple/${route/ipa/ios}/codesign-extension.log)"
  if [ -e "$live_pack" ]; then fail "$label, the extension's codesign fails: the app was packed"; fi
done
# Each simulator slice's loads are read.
use_route sim
sed 's/LC_LOAD_WEAK_DYLIB/LC_LOAD_DYLIB/' "$OTOOL_LOAD" >"$work/load.txt"
export OTOOL_LOAD_x86_64="$work/load.txt"
run sim
expect_refused "sim live activity, x86_64 loads" 1
expect_err "sim live activity, x86_64 loads" "otool: ActivityKit is not loaded weakly (x86_64 slice)"
use_route sim
export OTOOL_EXTENSION_x86_64="$fixtures/otool-sim-pass.txt"
run sim
expect_status "sim live activity, x86_64 extension" 1
expect_err "sim live activity, x86_64 extension" "otool: the extension's minimum is '16.0', expected 16.1 (x86_64 slice)"

# The Mac, Catalyst and the twins have none of it: ActivityKit has no Mac or Catalyst API.
for route in catalyst mac twin twin-mac twin-ipa twin-sim; do
  use_route "$route"
  case "$route" in
    twin-mac) export OTOOL_FIXTURE="$fixtures/otool-macos-pass.txt" ;;
    twin-ipa) export OTOOL_FIXTURE="$ios_otool" ;;
    twin-sim) export OTOOL_FIXTURE="$sim_otool" ;;
  esac
  run "$route"
  expect_status "$route, no live activity" 0
  if [ -e "$STUB_LOG/extension-args.0" ] || [ -n "$(find "$fb/target/apple" -name '*.appex')" ]; then fail "$route: it built the widget extension"; fi
  if command cat "$STUB_LOG"/swiftc-args.* | command grep -qE 'ActivityKit|live-update'; then fail "$route: swiftc has a part of the Live Activity"; fi
  if [ -n "$(find "$fb/target/apple" -name Info.plist -exec grep -l NSSupportsLiveActivities {} +)" ]; then fail "$route: the plist has NSSupportsLiveActivities"; fi
done

# --- --lab-https-ca: a measure build ------------------------------------------------------------------
# The certificate reaches openssl by its absolute path and cargo as DER with the feature; the version
# names the build. Without the option none of it is there, whatever the caller exported.
printf 'pem\n' >"$work/lab ca.pem"
measure_line="measure build: not for release"
for route in $use_all_routes; do
  use_route "$route"
  lab_out="${route/ipa/ios}"
  lab_plist="$(dirname "$(assets_in "$route")")/Info.plist"
  if [ "$route" = mac ]; then lab_out=macos/gallery; fi
  case "$route" in catalyst | mac) lab_plist="$(dirname "$(dirname "$(assets_in "$route")")")/Info.plist" ;; esac
  der="$fb/target/apple/$lab_out/lab-https-ca.der"
  run "$route" --lab-https-ca "../lab ca.pem"
  expect_status "lab, $route" 0
  # The first and the last line say what it is, and no line names the certificate.
  if [ "$(printf '%s\n' "$out" | sed -n '1p;$p')" != "$measure_line"$'\n'"$measure_line" ]; then fail "lab, $route: the first and last lines are not '$measure_line' ($out)"; fi
  if [[ "$out$err" == *"lab ca"* || "$out$err" == *.der* ]]; then fail "lab, $route: the output names the certificate ($out)"; fi
  cargo_calls="$(printf '%s\n' "$calls" | awk -F'|' '$1 == "cargo"')"
  if printf '%s\n' "$cargo_calls" | command grep -qv -- "--features lab-https"; then fail "lab, $route: a cargo call lacks the feature ($cargo_calls)"; fi
  if printf '%s\n' "$cargo_calls" | command grep -qvF -- '--config build.rustflags=["--cfg", "framebind_lab"]'; then fail "lab, $route: a cargo call lacks the compiler flag ($cargo_calls)"; fi
  if [ "$(sort -u "$STUB_LOG/cargo-lab-ca")" != "$der" ]; then fail "lab, $route: cargo saw the certificate '$(command cat "$STUB_LOG/cargo-lab-ca")'"; fi
  if ! printf '%s\n' "$calls" | command grep -qF "|x509 -in $work/lab ca.pem -outform DER -out $der"; then fail "lab, $route: no openssl call on the certificate ($calls)"; fi
  expect_plist_key "lab, $route" "$lab_plist" CFBundleShortVersionString 0.1.0-lab-https raw
  for file in "$STUB_LOG"/swiftc-args.*; do
    if ! links_framework "$file" Security; then fail "lab, $route: $(basename "$file") lacks -framework Security"; fi
  done

  use_route "$route"
  export FRAMEBIND_LAB_HTTPS_CA="$work/lab ca.pem"
  run "$route"
  unset FRAMEBIND_LAB_HTTPS_CA
  expect_status "no lab, $route" 0
  if [[ "$out" == *"measure build"* ]]; then fail "no lab, $route: it calls itself a measure build"; fi
  if [[ "$calls" == *lab-https* || "$calls" == *framebind_lab* || "$calls" == *openssl* ]]; then fail "no lab, $route: a measure build's argument ($calls)"; fi
  expect_plist_key "no lab, $route" "$lab_plist" CFBundleShortVersionString 0.1.0 raw
done
# On forge too.
write_pin forge
use_route ipa
run ipa --lab-https-ca "$work/lab ca.pem"
expect_status "lab on forge" 0
if ! printf '%s\n' "$calls" | awk -F'|' '$1 == "cargo"' | command grep -q -- "--features lab-https"; then fail "lab on forge: cargo lacks the feature"; fi
write_pin llvm

use_route mac
export OPENSSL_EXIT=1
run mac --lab-https-ca "$work/lab ca.pem"
expect_refused "lab, not a certificate" 2
expect_err "lab, not a certificate" "openssl failed (see target/apple/macos/gallery/openssl.log)"
if [[ "$(tools_of)" == *cargo* ]]; then fail "lab, not a certificate: cargo ran"; fi
reset_stubs
run mac --lab-https-ca "$work/no-such.pem"
expect_status "lab, no such file" 64
expect_no_tool "lab, no such file"
run mac --lab-https-ca
expect_status "lab with no file" 64
run mac --lab-https-ca "$work/lab ca.pem" --lab-https-ca "$work/lab ca.pem"
expect_status "lab twice" 64
# A named identity would make an app that runs on other machines; ad hoc under the hardened runtime
# is allowed.
for order in first last; do
  if [ "$order" = first ]; then set -- --sign "Some Identity" --lab-https-ca "$work/lab ca.pem"; else set -- --lab-https-ca "$work/lab ca.pem" --sign "Some Identity"; fi
  run mac "$@"
  expect_status "lab with a named identity, $order" 64
  expect_no_tool "lab with a named identity, $order"
  if [[ "$out$err" == *"Some Identity"* ]]; then fail "lab with a named identity, $order: the output names it"; fi
done
use_route mac
run mac --sign - --lab-https-ca "$work/lab ca.pem"
expect_status "lab signed ad hoc" 0
run twin --lab-https-ca "$work/lab ca.pem"
expect_status "lab on a twin" 64
reset_stubs

if [ "$failures" -ne 0 ]; then
  echo "$failures case(s) failed" >&2
  exit 1
fi
echo "build-apple-plugins-test.sh: all cases pass"
