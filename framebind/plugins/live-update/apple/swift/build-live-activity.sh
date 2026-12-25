# shellcheck shell=bash
# How an iPhone app is built with the Live Updates plugin's Swift side: functions for a script that
# sources this file (bash, `set -euo pipefail`). It defines, before it calls one:
#   framebind_dir                the framework's folder, which it is in when it calls
#   run_tool <label> <command>   runs a tool, and ends the script when the tool fails; the label names
#                                the log, $out_dir/<label>.log, which the checks here read
#   check_failed <message>       ends the script
# An app's route calls them in this order, for the platform iphoneos or iphonesimulator:
#   1. add_live_activity_shim    before swiftc: the Swift files and the flags of the app's module
#   2. check_live_activity_load  after swiftc, for each slice
#   3. set_live_activity_key     when the app's Info.plist is written, with its name and versions
#   4. add_live_activity_extension   when the app's executable is in place
#   5. the app's own codesign    last: its signature covers the extension
# The extension is signed ad hoc here. An app for a real phone signs it again, with its own identity and
# a provisioning profile for the extension's bundle identifier, between 4 and 5.

live_activity_dir="plugins/live-update/apple"
live_activity_extension="FramebindLiveUpdate"

# Adds the shim to the app's Swift module: its files to swift_files, and to live_activity_flags what
# the module's swiftc needs. ActivityKit is weak whatever the compiler makes of it: the app starts on
# iOS 16.0, which has no ActivityKit.
add_live_activity_shim() {
  swift_files+=("${framebind_dir:?}/$live_activity_dir"/swift/*.swift)
  # The caller reads it.
  # shellcheck disable=SC2034
  live_activity_flags=(-I "$framebind_dir/$live_activity_dir/include"
    -Xlinker -weak_framework -Xlinker ActivityKit)
}

# The app's executable $1 (slice $2) loads ActivityKit weakly, and neither WidgetKit nor SwiftUI,
# which only the extension uses: they cost the app launch time and memory.
check_live_activity_load() {
  local kinds framework
  run_tool "otool-load-$2" xcrun otool -arch "$2" -l "$1"
  kinds="$(awk '$1 == "cmd" { cmd = $2 } $1 == "name" { print cmd, $2 }' "${out_dir:?}/otool-load-$2.log")"
  if ! grep -q '^LC_LOAD_WEAK_DYLIB .*/ActivityKit$' <<<"$kinds"; then
    check_failed "otool: ActivityKit is not loaded weakly ($2 slice)"
  fi
  for framework in WidgetKit SwiftUI; do
    if grep -q "/$framework\$" <<<"$kinds"; then
      check_failed "otool: the app loads $framework ($2 slice)"
    fi
  done
}

# Without this key in the app's Info.plist $1 the system says that Live Activities are off.
set_live_activity_key() {
  run_tool plutil-live-activity plutil -replace NSSupportsLiveActivities -bool YES "$1"
}

# Builds the widget extension into the app bundle $1 for the platform $2, SDK $3, and signs it ad hoc.
# Its versions, name and bundle identifier are the app's: the system refuses an extension whose
# identifier does not start with the app's.
add_live_activity_extension() {
  local app="$1" platform="$2" sdk_path="$3" slice suffix="" slices=(arm64)
  local bundle="$app/PlugIns/$live_activity_extension.appex"
  local executable="$bundle/$live_activity_extension"
  if [ "$platform" = iphonesimulator ]; then
    suffix="-simulator"
    slices=(arm64 x86_64)
  fi
  run_tool mkdir-extension mkdir -p "$bundle"
  for slice in "${slices[@]}"; do
    # The linker's own entry point is Swift's main. The system starts such an extension, it exits at
    # once with status 0, and nothing is drawn while every call of the app succeeds.
    SDKROOT="$sdk_path" run_tool "swiftc-extension-$slice" xcrun swiftc \
      -target "$slice-apple-ios16.1$suffix" -sdk "$sdk_path" -swift-version 6 -O \
      -warnings-as-errors -parse-as-library -application-extension \
      -module-name "$live_activity_extension" -Xlinker -e -Xlinker _NSExtensionMain \
      -Xlinker -dead_strip -o "$executable-$slice" \
      "$live_activity_dir"/extension/*.swift "$live_activity_dir/swift/LiveAttributes.swift"
  done
  run_tool lipo-extension xcrun lipo -create "${slices[@]/#/$executable-}" -output "$executable"
  run_tool rm-extension rm "${slices[@]/#/$executable-}"
  for slice in "${slices[@]}"; do check_extension_entry "$executable" "$slice"; done
  write_live_activity_plist "$app/Info.plist" "$bundle/Info.plist" "$platform"
  run_tool codesign-extension codesign --force --sign - "$bundle"
  run_tool codesign-extension-verify codesign --verify --strict "$bundle"
}

# Writes the extension's Info.plist $2 for the platform $3, with what it shares with the app's, $1.
write_live_activity_plist() {
  local key value platform_name=iPhoneOS
  if [ "$3" = iphonesimulator ]; then platform_name=iPhoneSimulator; fi
  run_tool cp-extension cp "$live_activity_dir/extension/Info.plist" "$2"
  for key in CFBundleIdentifier CFBundleDisplayName CFBundleShortVersionString CFBundleVersion; do
    value="$(plutil -extract "$key" raw -o - "$1" 2>/dev/null)" ||
      check_failed "plutil: the app's Info.plist has no $key"
    if [ "$key" = CFBundleIdentifier ]; then value="$value.liveupdate"; fi
    run_tool plutil-extension plutil -replace "$key" -string "$value" "$2"
  done
  run_tool plutil-extension plutil -replace CFBundleSupportedPlatforms -json "[\"$platform_name\"]" "$2"
  run_tool plutil-extension plutil -replace DTPlatformName -string "$3" "$2"
  run_tool plutil-extension plutil -lint "$2"
}

# The entry point of the executable $1 (slice $2) is Foundation's _NSExtensionMain.
check_extension_entry() {
  local name
  run_tool "otool-entry-$2" xcrun otool -arch "$2" -l "$1"
  run_tool "otool-stubs-$2" xcrun otool -arch "$2" -Iv "$1"
  name="$(entry_symbol "$out_dir/otool-entry-$2.log" "$out_dir/otool-stubs-$2.log")"
  if [ "$name" != _NSExtensionMain ]; then
    check_failed "otool: the extension starts at '${name:-its own main}', not at _NSExtensionMain ($2 slice)"
  fi
}

# The imported function that a program starts at, or nothing when it starts in its own code. $1 is
# `otool -l`, whose LC_MAIN has the entry point's distance from __TEXT, and $2 `otool -Iv`, which
# names the function of each stub by its address.
entry_symbol() {
  local base offset
  base="$(awk '$1 == "segname" { text = $2 == "__TEXT" } $1 == "vmaddr" && text { print $2; exit }' "$1")"
  offset="$(awk '$1 == "entryoff" { print $2; exit }' "$1")"
  if [ -z "$base" ] || [ -z "$offset" ]; then return 0; fi
  awk -v at="$(printf '0x%016x' $((base + offset)))" '$1 == at { print $3; exit }' "$2"
}
