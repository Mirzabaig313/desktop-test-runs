#!/usr/bin/env bash
# Runs the half in a real app in an iPhone simulator: its first start, a restart, an update, an
# uninstall with a new install, a folder that the app empties, and a marker that cannot be opened.
# It makes a simulator of its own and deletes it at the end.
# Usage: run.sh [simulator runtime]   (default: the newest iOS runtime there)
# Exit 0 passed, 1 a step failed, 64 bad arguments.
set -euo pipefail

if [ $# -gt 1 ]; then echo "usage: $0 [simulator runtime]" >&2; exit 64; fi
here="$(cd "$(dirname "$0")" && pwd)"
cd "$here/../../../../.."
export CARGO_INCREMENTAL=0 IPHONEOS_DEPLOYMENT_TARGET=16.0
target=aarch64-apple-ios-sim
bundle_id=dev.framebind.test.securestorecheck
device_type=com.apple.CoreSimulator.SimDeviceType.iPhone-16
newest="$(xcrun simctl list runtimes | sed -n 's/^iOS .* - \(com\.apple[^ ]*\).*/\1/p' | tail -1)"
runtime="${1:-$newest}"
if [ -z "$runtime" ]; then echo "$0: no iOS runtime" >&2; exit 1; fi

work="$(mktemp -d)"
device=
clean_up() {
  if [ -n "$device" ]; then
    xcrun simctl shutdown "$device" >/dev/null 2>&1 || true
    xcrun simctl delete "$device" || true
  fi
  rm -rf "$work"
}
trap clean_up EXIT

# A simulated app's entitlements are a section of its program; no team stands behind this group.
group="$work/entitlements.plist"
plutil -create xml1 "$group"
plutil -insert application-identifier -string "TEAMID0000.$bundle_id" "$group"
plutil -insert keychain-access-groups -json "[\"TEAMID0000.$bundle_id\"]" "$group"
section="-Wl,-sectcreate,__TEXT,__entitlements,$group"
export CARGO_TARGET_AARCH64_APPLE_IOS_SIM_RUSTFLAGS="-C link-arg=$section"
if ! cargo test --target "$target" -p framebind-plugin-secure-store-apple --lib --no-run \
  2>"$work/log"; then
  command cat "$work/log" >&2
  exit 1
fi
binary="$(sed -n 's/^ *Executable .*(\(.*\))$/\1/p' "$work/log")"
if [ -z "$binary" ]; then echo "$0: cargo names no executable" >&2; exit 1; fi

app="$work/SecureStoreCheck.app"
mkdir "$app"
cp "$here/Info.plist" "$app/Info.plist"
cp "$binary" "$app/SecureStoreCheck"
codesign --force --sign - "$app" 2>/dev/null

device="$(xcrun simctl create framebind-secure-store-check "$device_type" "$runtime")"
xcrun simctl boot "$device"
xcrun simctl bootstatus "$device" >/dev/null

step() { # step, what it shows
  local output
  export SIMCTL_CHILD_FRAMEBIND_STORE_STEP="$1"
  output="$(xcrun simctl launch --console-pty "$device" "$bundle_id" \
    --ignored --exact tests::simulator::a_real_app_does_its_step 2>&1)" || true
  if ! grep -q 'test result: ok\. 1 passed' <<<"$output"; then
    printf '%s\n' "$output" >&2
    echo "failed: $2" >&2
    exit 1
  fi
  echo "ok: $2"
}
marker() {
  local data
  data="$(xcrun simctl get_app_container "$device" "$bundle_id" data)"
  echo "$data/Library/Application Support/secure-store-installed"
}

xcrun simctl install "$device" "$app"
step new "a new install starts empty and stores"
if [ ! -s "$(marker)" ]; then echo "failed: no marker with something in it" >&2; exit 1; fi
step kept "a second start finds the secret"
plutil -replace CFBundleVersion -string 2 "$app/Info.plist"
codesign --force --sign - "$app" 2>/dev/null
xcrun simctl install "$device" "$app"
step kept "an update keeps the secret"
step emptied "a put after the app emptied its folder"
step kept "the start after that keeps the secret"
chmod 000 "$(marker)"
step closed "a marker that cannot be opened erases nothing"
chmod 644 "$(marker)"
step kept "the secret is there once it can be opened"
xcrun simctl uninstall "$device" "$bundle_id"
xcrun simctl install "$device" "$app"
step left "the system kept the item of the deleted app"
step new "a new install erases it"
step cleared "a clear leaves nothing"
