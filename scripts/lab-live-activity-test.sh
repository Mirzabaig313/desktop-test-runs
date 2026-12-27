#!/usr/bin/env bash
# Tests lab-live-activity.sh with no Xcode, no signing and no device. The script is copied into a
# temporary tree laid out as the repository is, with the probe's real sources and plists. One stub,
# linked under the names xcrun, codesign, ditto, zip and gcloud, logs each call; as xcrun it answers
# the SDK's paths and plays swiftc and lipo (it writes the output file); ditto and zip then run the real tool,
# so the folder and the zip are read for real. The stub gcloud prints
# fixtures/lab-live-activity/gcloud-output.txt, lines in the shape of the real tool's with made-up
# names: the script must pass on none of them.
# Usage: scripts/lab-live-activity-test.sh (exits non-zero when a case fails)
# The stub's text is single-quoted on purpose: its variables expand when it runs, not here.
# shellcheck disable=SC2016
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/lab-live-activity-test.XXXXXX")"
work="$(cd "$work" && pwd)"
trap 'rm -rf "$work"' EXIT

failures=0
check() {
  local name="$1" actual="$2" expected="$3"
  if [ "$actual" = "$expected" ]; then
    echo "ok   $name"
  else
    echo "FAIL $name"
    echo "  expected: $expected"
    echo "  actual:   $actual"
    failures=$((failures + 1))
  fi
}

fb="$work/framebind"
platform="$work/Xcode/Platforms/iPhoneOS.platform"
developer="$platform/Developer"
mkdir -p "$fb/scripts" "$fb/plugins/live-update/apple" "$work/bin" "$work/sdk" \
  "$developer/Library/Xcode/Agents/XCTRunner.app"
cp "$here/lab-live-activity.sh" "$fb/scripts/"
for part in lab swift extension include; do
  cp -R "$here/../plugins/live-update/apple/$part" "$fb/plugins/live-update/apple/$part"
done

# Xcode's runner template: its three placeholders and its executable.
printf '%s\n' '<?xml version="1.0" encoding="UTF-8"?>' '<plist version="1.0"><dict>' \
  '<key>CFBundleExecutable</key><string>$(WRAPPEDPRODUCTNAME)</string>' \
  '<key>CFBundleIdentifier</key><string>$(WRAPPEDPRODUCTBUNDLEIDENTIFIER)</string>' \
  '<key>CFBundleName</key><string>$(WRAPPEDPRODUCTNAME)</string>' '</dict></plist>' \
  >"$developer/Library/Xcode/Agents/XCTRunner.app/Info.plist"
printf 'runner\n' >"$developer/Library/Xcode/Agents/XCTRunner.app/XCTRunner"
printf 'APPL????' >"$developer/Library/Xcode/Agents/XCTRunner.app/PkgInfo"
printf 'entitlements\n' >"$developer/Library/Xcode/Agents/XCTRunner.app/RunnerEntitlements.plist"
printf '%s\n' '#!/usr/bin/env bash' 'set -euo pipefail' \
  'tool="$(basename "$0")"' \
  'printf "%s|%s\n" "$tool" "$*" >>"$STUB_LOG"' \
  'case "$tool" in' \
  '  xcrun)' \
  '    case "$*" in' \
  '      *--show-sdk-platform-path) echo "$STUB_PLATFORM"; exit 0 ;;' \
  '      *--show-sdk-path) echo "$STUB_SDK"; exit 0 ;;' \
  '    esac' \
  '    if [ "$1" = otool ]; then' \
  '      case "$*" in' \
  '        *" -Iv "*) echo "0x0000000100004000 7 ${STUB_ENTRY:-_NSExtensionMain}" ;;' \
  '        *) printf "  segname __TEXT\n   vmaddr 0x0000000100000000\n      cmd LC_MAIN\n entryoff 16384\n" ;;' \
  '      esac' \
  '      exit 0' \
  '    fi' \
  '    if [ -n "${STUB_SWIFTC_FAILS:-}" ]; then echo "a compile error"; exit 1; fi' \
  '    while [ $# -gt 0 ]; do' \
  '      if [ "$1" = -o ] || [ "$1" = -output ]; then printf "%s\n" "${STUB_BINARY:-binary}" >"$2"; fi' \
  '      shift' \
  '    done ;;' \
  '  codesign) if [ -n "${STUB_CODESIGN_FAILS:-}" ]; then echo "refused"; exit 1; fi ;;' \
  '  ditto) /usr/bin/ditto "$@" ;;' \
  '  zip) /usr/bin/zip "$@" ;;' \
  '  gcloud) cat "$STUB_GCLOUD_OUTPUT"; exit "${STUB_GCLOUD_EXIT:-0}" ;;' \
  'esac' >"$work/bin/stub"
chmod +x "$work/bin/stub"
for tool in xcrun codesign ditto zip gcloud; do ln -s stub "$work/bin/$tool"; done

export STUB_LOG="$work/calls" STUB_PLATFORM="$platform" STUB_SDK="$work/sdk"
export STUB_GCLOUD_OUTPUT="$here/fixtures/lab-live-activity/gcloud-output.txt"
unset LAB_LIVE_ACTIVITY_HOME_IS_NOBODY
export LAB_LIVE_ACTIVITY_STAMP="2026-12-24-120000"
export PATH="$work/bin:$PATH"
script="$fb/scripts/lab-live-activity.sh"
out="$fb/target/apple/live-activity-lab"
products="$out/Debug-iphoneos"

run_script() { # prints the exit code; the output goes to $work/out
  local code=0
  : >"$STUB_LOG"
  "$script" "$@" >"$work/out" 2>&1 || code=$?
  printf '%s' "$code"
}
calls() { grep -c "^$1|" "$STUB_LOG" || true; }
present() { if [ -e "$1" ]; then echo yes; else echo no; fi; }

expected="gcloud firebase test ios run --type xctest --test $out/live-activity-probe.zip"
expected+=" --device model=iphone16pro,version=18.3 --device model=iphonese3,version=26.3"
expected+=" --timeout 5m --results-dir framebind-live-activity-probe-2026-12-24-120000"

check "builds and exits 0" "$(run_script)" "0"
check "the last line is the command" "$(tail -n 1 "$work/out")" "$expected"
check "gcloud is not called without --run" "$(calls gcloud)" "0"

app="$products/LiveActivityProbe.app"
runner="$products/LiveActivityLab-Runner.app"
for path in "$app/LiveActivityProbe" "$app/Info.plist" \
  "$app/PlugIns/LiveActivityProbeWidget.appex/LiveActivityProbeWidget" \
  "$app/PlugIns/LiveActivityProbeWidget.appex/Info.plist" \
  "$runner/LiveActivityLab-Runner" "$runner/Info.plist" \
  "$runner/PlugIns/LiveActivityLab.xctest/LiveActivityLab" \
  "$runner/PlugIns/LiveActivityLab.xctest/Info.plist"; do
  check "holds ${path#"$products/"}" "$(present "$path")" "yes"
done
check "no test framework is packed: the phone has its own" "$(present "$runner/Frameworks")" "no"
check "the runner is arm64 only" "$(grep -c 'lipo .*XCTRunner -thin arm64 -output .*LiveActivityLab-Runner$' "$STUB_LOG" || true)" "1"
check "the template's executable name is gone" "$(present "$runner/XCTRunner")" "no"
check "the template's entitlements are not shipped" "$(present "$runner/RunnerEntitlements.plist")" "no"

plist() { plutil -extract "$2" raw -o - "$1" 2>&1 || true; }
extension_plist="$app/PlugIns/LiveActivityProbeWidget.appex/Info.plist"
check "the runner's executable" "$(plist "$runner/Info.plist" CFBundleExecutable)" "LiveActivityLab-Runner"
check "the runner's name" "$(plist "$runner/Info.plist" CFBundleName)" "LiveActivityLab-Runner"
check "the runner's id" "$(plist "$runner/Info.plist" CFBundleIdentifier)" \
  "dev.framebind.lab.liveactivity.uitests.xctrunner"
check "the app declares Live Activities" "$(plist "$app/Info.plist" NSSupportsLiveActivities)" "true"
check "the extension's id is under the app's" "$(plist "$extension_plist" CFBundleIdentifier)" \
  "$(plist "$app/Info.plist" CFBundleIdentifier).widget"
check "the extension's point" "$(plist "$extension_plist" NSExtension.NSExtensionPointIdentifier)" \
  "com.apple.widgetkit-extension"

# Signed from the inside out: the extension before its app, the test bundle before the runner;
# every signature ad hoc.
signed="$(grep '^codesign|--force' "$STUB_LOG" | sed 's|.*/||' || true)"
check "the first two signatures" "$(printf '%s\n' "$signed" | head -n 2 | tr '\n' ' ')" \
  "LiveActivityProbeWidget.appex LiveActivityProbe.app "
check "the last two signatures" "$(printf '%s\n' "$signed" | tail -n 2 | tr '\n' ' ')" \
  "LiveActivityLab.xctest LiveActivityLab-Runner.app "
check "every signature is ad hoc" \
  "$(grep '^codesign|--force' "$STUB_LOG" | grep -vc -e '--force --sign - ' || true)" "0"
check "the extension, the app and the runner carry the entitlements" \
  "$(grep '^codesign|--force --sign - --entitlements' "$STUB_LOG" | sed 's|.*/||' | tr '\n' ' ' || true)" \
  "LiveActivityProbeWidget.appex LiveActivityProbe.app LiveActivityLab-Runner.app "
check "both apps are verified" "$(grep -c '^codesign|--verify --deep' "$STUB_LOG" || true)" "2"

run_file="$out/LiveActivityLab.xctestrun"
target="LiveActivityLab"
check "xctestrun is a valid plist" "$(plutil -lint "$run_file" >/dev/null 2>&1 && echo ok)" "ok"
check "xctestrun format" "$(plist "$run_file" __xctestrun_metadata__.FormatVersion)" "1"
check "xctestrun target" "$(plist "$run_file" "$target.BlueprintName")" "LiveActivityLab"
check "xctestrun bundle" "$(plist "$run_file" "$target.TestBundlePath")" \
  "__TESTHOST__/PlugIns/LiveActivityLab.xctest"
check "xctestrun host" "$(plist "$run_file" "$target.TestHostPath")" \
  "__TESTROOT__/Debug-iphoneos/LiveActivityLab-Runner.app"
check "xctestrun app" "$(plist "$run_file" "$target.UITargetAppPath")" \
  "__TESTROOT__/Debug-iphoneos/LiveActivityProbe.app"
check "xctestrun keeps the screenshots" "$(plist "$run_file" "$target.UserAttachmentLifetime")" "keepAlways"
check "xctestrun runs the probe's class" "$(plist "$run_file" "$target.OnlyTestIdentifiers.0")" "LiveActivityLab"
check "xctestrun products" "$(plist "$run_file" "$target.DependentProductPaths")" "3"

entries="$(/usr/bin/unzip -Z1 "$out/live-activity-probe.zip" 2>/dev/null || true)"
check "the zip's top level" "$(printf '%s\n' "$entries" | cut -d/ -f1 | sort -u | tr '\n' ' ')" \
  "Debug-iphoneos LiveActivityLab.xctestrun "

check "the extension's default entry point is Xcode's" \
  "$(grep -c 'application-extension.*-e -Xlinker _NSExtensionMain' "$STUB_LOG" || true)" "1"
check "--entry linker-default builds" "$(run_script --entry linker-default)" "0"
check "--entry linker-default names no entry point" "$(grep -c _NSExtensionMain "$STUB_LOG" || true)" "0"
check "--entry refuses another word" "$(run_script --entry main)" "2"
check "--entry needs a value" "$(run_script --entry)" "2"

check "one device replaces both" "$(run_script --no-build --device model=iphonese3,version=18.4)" "0"
check "the one device is printed" "$(grep -o -e '--device [^ ]*' "$work/out" | tr '\n' ' ' || true)" \
  "--device model=iphonese3,version=18.4 "
check "--no-build calls no tool" "$(wc -l <"$STUB_LOG" | tr -d ' ')" "0"
for bad in "" "iphonese3" "model=x;id" "model=a b" "model=x,project=y" "model=x,version="; do
  check "--device '$bad' is refused" "$(run_script --no-build --device "$bad")" "2"
done
check "--device needs a value" "$(run_script --no-build --device)" "2"
check "an unknown flag is refused" "$(run_script --project x)" "2"

check "--run exits as gcloud does" "$(run_script --no-build --run)" "0"
check "--run passes the printed arguments" "$(grep '^gcloud' "$STUB_LOG" || true)" "gcloud|${expected#gcloud }"
check "--run prints no address, project, bucket or account" \
  "$(grep -c -e '://' -e madeup "$work/out" || true)" "0"
check "--run still prints the outcome table" "$(grep -c 'Passed' "$work/out" || true)" "1"
check "--run reports a failed run" "$(STUB_GCLOUD_EXIT=10 run_script --no-build --run)" "10"

check "a compile error stops the build" "$(STUB_SWIFTC_FAILS=1 run_script)" "1"
check "a compile error is shown" "$(grep -c 'a compile error' "$work/out" || true)" "1"
check "a refused signature stops the build" "$(STUB_CODESIGN_FAILS=1 run_script)" "1"
check "a path of this Mac in a bundle stops the build" "$(STUB_BINARY="$HOME/x.swift" run_script)" "1"
check "that refusal prints no command" "$(grep -c '^gcloud' "$work/out" || true)" "0"

# The plugin's app, with its real build steps, and the probe's app beside it.
check "--app plugin builds" "$(run_script --app plugin)" "0"
plugin_app="$products/LiveUpdateLab.app"
for path in "$plugin_app/LiveUpdateLab" "$plugin_app/PlugIns/FramebindLiveUpdate.appex/FramebindLiveUpdate" \
  "$app/LiveActivityProbe"; do
  check "--app plugin holds ${path#"$products/"}" "$(present "$path")" "yes"
done
check "the plugin app's extension has an id under the app's" \
  "$(plist "$plugin_app/PlugIns/FramebindLiveUpdate.appex/Info.plist" CFBundleIdentifier)" \
  "$(plist "$plugin_app/Info.plist" CFBundleIdentifier).liveupdate"
check "the plugin app declares Live Activities" "$(plist "$plugin_app/Info.plist" NSSupportsLiveActivities)" "true"
check "the plugin app has the plugin's own files" \
  "$(grep -c 'module-name LiveUpdateLab .* \.\./swift/LiveActivityShim\.swift .*plugin/LabScript\.swift' "$STUB_LOG" || true)" "1"
check "no path of the building Mac is compiled in" \
  "$(grep 'module-name LiveUpdateLab ' "$STUB_LOG" | grep -c -e " $fb/plugins/[^ ]*\.swift" || true)" "0"
check "the plugin app is the one under test" "$(plist "$run_file" "$target.UITargetAppPath")" \
  "__TESTROOT__/Debug-iphoneos/LiveUpdateLab.app"
check "the plugin run has its class" "$(plist "$run_file" "$target.OnlyTestIdentifiers.0")" "PluginActivityLab"
check "the plugin run lists both apps" "$(plist "$run_file" "$target.DependentProductPaths")" "4"
check "the plugin run has more time" "$(grep -c -e '--timeout 25m ' "$work/out" || true)" "1"
check "an extension with another entry point stops the build" \
  "$(STUB_ENTRY=_main run_script --app plugin)" "1"
check "--only builds" "$(run_script --app plugin --only test03Hidden --only test04PublicTitle)" "0"
check "--only is in the zip" "$(plist "$run_file" "$target.OnlyTestIdentifiers.1")" \
  "PluginActivityLab/test04PublicTitle"
check "--only refuses another word" "$(run_script --only 'x;y')" "2"
check "--only and --no-build do not go together" "$(run_script --no-build --only test03Hidden)" "2"

check "--app gallery without a built gallery is refused" "$(run_script --app gallery)" "1"
gallery="$fb/target/apple/ios/Payload/Framebind Gallery.app"
mkdir -p "$gallery/PlugIns/FramebindLiveUpdate.appex"
printf 'binary\n' >"$gallery/Framebind Gallery"
check "--app gallery builds" "$(run_script --app gallery)" "0"
check "--app gallery packs the built app" "$(present "$products/Framebind Gallery.app/Framebind Gallery")" "yes"
check "the gallery and its extension are signed again" \
  "$(grep '^codesign|--force' "$STUB_LOG" | sed 's|.*/||' | head -n 2 | tr '\n' ' ')" \
  "FramebindLiveUpdate.appex Framebind Gallery.app "
check "the gallery run has its class" "$(plist "$run_file" "$target.OnlyTestIdentifiers.0")" "GalleryActivityLab"
check "the gallery run's plist is valid" "$(plutil -lint "$run_file" >/dev/null 2>&1 && echo ok)" "ok"
check "--app refuses another word" "$(run_script --app other)" "2"
printf 'zip' >"$work/other.zip"
check "--zip builds nothing" "$(run_script --app gallery --zip "$work/other.zip")$(wc -l <"$STUB_LOG" | tr -d ' ')" "00"
check "--zip is the one that runs" "$(grep -c -e "--test $work/other.zip " "$work/out" || true)" "1"
check "--device takes a locale" "$(run_script --app gallery --no-build --device model=iphone16pro,version=18.3,locale=ar)" "0"
rm -rf "$out"
check "--zip without the file is refused" "$(run_script --zip "$work/none.zip")" "1"
check "--no-build without a zip is refused" "$(run_script --no-build)" "1"

if [ "$failures" -gt 0 ]; then
  echo "$failures case(s) failed"
  exit 1
fi
echo "all cases passed"
