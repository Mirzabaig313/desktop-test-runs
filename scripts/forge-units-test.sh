#!/usr/bin/env bash
# Tests forge-units.sh check, which compares the units log of a forge build with the crates
# `cargo tree` links into the library. A stub cargo prints the recorded tree of the gallery's
# Android, Catalyst or native Mac library (scripts/fixtures/forge-units/tree-*.txt) and records
# its arguments. units-macabi.txt is the units log forge-rustc.sh wrote in a forge release build of
# the Catalyst library (2026-12-14), with its profile and flags fields added (the log had neither
# then); this test adds the plugin field (the pin's plugin_sha256) to a copy of it.
# units-darwin.txt is the units log of a forge debug build of the native Mac library (2026-12-15,
# forge 0.2.1), as written, plugin field included. The Android
# logs are written here from the tree, one forge line a package. The script
# is copied into a temporary scripts/ folder with a pin.txt of the case, since it reads llvm_units
# only from the pin beside it. Needs no device and no build.
# Usage: scripts/forge-units-test.sh (exits non-zero when a case fails)
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fixtures="$here/fixtures/forge-units"
# The system bash on macOS is 3.2, the oldest the scripts have to run under.
shell=/bin/bash
if [ ! -x "$shell" ]; then shell=bash; fi
work="$(mktemp -d "${TMPDIR:-/tmp}/forge-units-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
failed=0
cases=0

arm=aarch64-linux-android
mac=aarch64-apple-ios-macabi

for layout in plain listed; do
  mkdir -p "$work/$layout/scripts/forge"
  cp "$here/forge-units.sh" "$here/forge-pin.sh" "$work/$layout/scripts/"
  cp "$here/forge/pin.txt" "$work/$layout/scripts/forge/pin.txt"
done
sed 's/^llvm_units=.*/llvm_units=zerocopy,framebind_core/' "$here/forge/pin.txt" \
  >"$work/listed/scripts/forge/pin.txt"

# The stub: prints the tree fixture of the target after --target, or exits with STUB_EXIT; appends
# its arguments to STUB_LOG.
mkdir -p "$work/bin"
cat >"$work/bin/cargo" <<'STUB'
#!/usr/bin/env bash
set -eu
echo "$*" >>"$STUB_LOG"
pwd -P >"$STUB_LOG.folder"
if [ -n "${STUB_EXIT:-}" ]; then echo "stub: cargo output that must not be shown" >&2; exit "$STUB_EXIT"; fi
target=""
while [ $# -gt 0 ]; do
  if [ "$1" = "--target" ]; then target="$2"; fi
  shift
done
case "$target" in
  aarch64-linux-android) cat "$STUB_FIXTURES/tree-android.txt" ;;
  aarch64-apple-ios-macabi) cat "$STUB_FIXTURES/tree-macabi.txt" ;;
  aarch64-apple-darwin) cat "$STUB_FIXTURES/tree-darwin.txt" ;;
  # A binary package has no library, so cargo prints an empty {lib} before its name.
  aarch64-unknown-linux-gnu)
    printf '%s\n' ' framebind-gallery-desktop v0.1.0 (/w/crates/framebind-gallery-desktop)' \
      'framebind_core framebind-core v0.1.0 (/w/crates/framebind-core)' 'libc libc v0.2.189' 'libc libc v0.2.189 (*)'
    ;;
  *) echo "stub: unexpected target" >&2; exit 64 ;;
esac
STUB
chmod +x "$work/bin/cargo"

check() {
  cases=$((cases + 1))
  if [ "$2" = "$3" ]; then
    echo "ok   $1"
  else
    echo "FAIL $1: got '$2', want '$3'"
    failed=1
  fi
}

# yes when text $1 contains $2, else no.
has() {
  if [[ $1 == *"$2"* ]]; then echo yes; else echo no; fi
}

# Runs `forge-units.sh check <log> <target> <package>` of layout $1 with the stub cargo; prints its
# output (both streams) and then "exit=<code>".
units() {
  local layout="$1"
  shift
  local code=0
  PATH="$work/bin:$PATH" STUB_LOG="$work/cargo.log" STUB_FIXTURES="$fixtures" \
    "$shell" "$work/$layout/scripts/forge-units.sh" "$@" 2>&1 || code=$?
  echo "exit=$code"
}

# The pin's plugin hash, the seventh field of every forge line the wrapper writes.
pin_hash="$(awk -F= '$1 == "plugin_sha256" { print $2 }' "$here/forge/pin.txt")"

# A complete Android log: one forge line for each package of the tree, each with its own metadata.
complete="$work/android.log"
sed 's/ (\*)$//' "$fixtures/tree-android.txt" | sort -u |
  awk -v t="$arm" -v h="$pin_hash" \
    '{ printf "forge %s %s %016x release FORGE_OPT_DISABLE=heap2stack plugin_sha256=%s\n", $1, t, NR, h }' \
  >"$complete"
# The recorded Catalyst log, with the plugin field the wrapper writes since it was recorded.
macabi="$work/units-macabi.txt"
sed "s/\$/ plugin_sha256=$pin_hash/" "$fixtures/units-macabi.txt" >"$macabi"

out="$(units plain check "$complete" "$arm" framebind-gallery-android release)"
check "a complete Android log passes" "$(printf '%s\n' "$out" | tail -1)" "exit=0"
check "the pass names the count" "$(printf '%s\n' "$out" | head -1)" "forge-units: 67 units of framebind-gallery-android for $arm release on forge; llvm_units: none"
check "cargo tree gets the linked crates of the target" "$(tail -1 "$work/cargo.log")" \
  "tree --locked --offline --target $arm -e normal,no-proc-macro --prefix none --format {lib} {p} -p framebind-gallery-android"
check "cargo tree runs in the script's workspace" "$(command cat "$work/cargo.log.folder")" "$(cd "$work/plain" && pwd -P)"
# Another app's library is looked up in that app's own workspace.
mkdir -p "$work/another"
out="$(units plain check "$complete" "$arm" another-app-android release "$work/another")"
check "another workspace passes" "$(printf '%s\n' "$out" | tail -1)" "exit=0"
check "cargo tree runs in the workspace given" "$(command cat "$work/cargo.log.folder")" "$(cd "$work/another" && pwd -P)"
out="$(units plain check "$complete" "$arm" another-app-android release "$work/none")"
check "a workspace that is not there stops" "$(printf '%s\n' "$out" | tail -1)" "exit=2"

out="$(units plain check "$macabi" "$mac" framebind-gallery-apple release)"
check "the recorded Catalyst log passes" "$(printf '%s\n' "$out" | tail -1)" "exit=0"

# The native Mac library is a forge target: its recorded log passes, and fails without objc2.
out="$(units plain check "$fixtures/units-darwin.txt" aarch64-apple-darwin framebind-gallery-apple debug)"
check "the recorded darwin log passes" "$(printf '%s\n' "$out" | tail -1)" "exit=0"
check "the darwin pass names the count" "$(printf '%s\n' "$out" | head -1)" \
  "forge-units: 56 units of framebind-gallery-apple for aarch64-apple-darwin debug on forge; llvm_units: none"
grep -v ' objc2 ' "$fixtures/units-darwin.txt" >"$work/darwin-no-objc2.log"
out="$(units plain check "$work/darwin-no-objc2.log" aarch64-apple-darwin framebind-gallery-apple debug)"
check "a darwin log without objc2 fails naming it" "$(has "$out" "objc2 has no forge line for aarch64-apple-darwin debug") $(printf '%s\n' "$out" | tail -1)" "yes exit=1"

# The Linux gallery is a binary: its own crate needs a forge line like every crate linked into it.
gnu=aarch64-unknown-linux-gnu
for crate in framebind_gallery_desktop framebind_core libc; do
  echo "forge $crate $gnu 01$crate debug FORGE_OPT_DISABLE=heap2stack plugin_sha256=$pin_hash"
done >"$work/linux.log"
out="$(units plain check "$work/linux.log" "$gnu" framebind-gallery-desktop debug)"
check "a Linux log counts the binary's own crate" "$out" \
  "$(printf 'forge-units: 3 units of framebind-gallery-desktop for %s debug on forge; llvm_units: none\nexit=0' "$gnu")"
grep -v ' framebind_gallery_desktop ' "$work/linux.log" >"$work/linux-no-bin.log"
out="$(units plain check "$work/linux-no-bin.log" "$gnu" framebind-gallery-desktop debug)"
check "a Linux log without the binary's own crate fails" \
  "$(has "$out" "framebind_gallery_desktop has no forge line for $gnu debug") $(printf '%s\n' "$out" | tail -1)" "yes exit=1"

# A log with one crate's line removed fails and names the crate.
grep -v ' framebind_core ' "$complete" >"$work/no-core.log"
out="$(units plain check "$work/no-core.log" "$arm" framebind-gallery-android release)"
check "a log without framebind_core fails" "$(printf '%s\n' "$out" | tail -1)" "exit=1"
check "the failure names framebind_core" "$(has "$out" "framebind_core has no forge line for $arm release")" yes
check "the failure says to build again" "$(has "$out" "delete target/forge and build again")" yes
grep -v ' objc2 ' "$macabi" >"$work/no-objc2.log"
out="$(units plain check "$work/no-objc2.log" "$mac" framebind-gallery-apple release)"
check "a Catalyst log without objc2 fails naming it" "$(has "$out" "objc2 has no forge line for $mac release") $(printf '%s\n' "$out" | tail -1)" "yes exit=1"

# jni is linked in two versions: one forge line does not cover both.
awk '$2 == "jni" && !seen { seen = 1; next } { print }' "$complete" >"$work/one-jni.log"
out="$(units plain check "$work/one-jni.log" "$arm" framebind-gallery-android release)"
check "one jni line for two jni versions fails" "$(has "$out" "jni has 1 forge line for $arm release, and 2 versions are linked") $(printf '%s\n' "$out" | tail -1)" "yes exit=1"

# An "llvm ... listed" line counts only with its llvm_units entry.
sed 's/^forge framebind_core \([^ ]*\) \([^ ]*\) release FORGE_OPT_DISABLE=heap2stack plugin_sha256=[0-9a-f]*$/llvm framebind_core \1 \2 release listed/' "$complete" >"$work/listed.log"
out="$(units plain check "$work/listed.log" "$arm" framebind-gallery-android release)"
check "llvm listed without an llvm_units entry fails" "$(has "$out" "framebind_core has no forge line for $arm release") $(printf '%s\n' "$out" | tail -1)" "yes exit=1"
out="$(units listed check "$work/listed.log" "$arm" framebind-gallery-android release)"
check "llvm listed with its llvm_units entry passes" "$(printf '%s\n' "$out" | tail -1)" "exit=0"
check "the pass lists the llvm units" "$(printf '%s\n' "$out" | head -1)" "forge-units: 66 units of framebind-gallery-android for $arm release on forge; llvm_units: framebind_core"
# An llvm line with another reason never counts, listed or not.
sed 's/^forge framebind_core \([^ ]*\) \([^ ]*\) release FORGE_OPT_DISABLE=heap2stack plugin_sha256=[0-9a-f]*$/llvm framebind_core \1 \2 release proc-macro/' "$complete" >"$work/macro.log"
out="$(units listed check "$work/macro.log" "$arm" framebind-gallery-android release)"
check "llvm proc-macro for a linked crate fails" "$(printf '%s\n' "$out" | tail -1)" "exit=1"

# Lines of another profile do not count: an android-dev build's lines in the same target folder
# do not stand in for the release build's.
sed 's/ release / android-dev /' "$complete" >"$work/dev.log"
out="$(units plain check "$work/dev.log" "$arm" framebind-gallery-android release)"
check "android-dev lines do not count for release" "$(has "$out" "framebind_core has no forge line for $arm release") $(printf '%s\n' "$out" | tail -1)" "yes exit=1"
out="$(units plain check "$work/dev.log" "$arm" framebind-gallery-android android-dev)"
check "android-dev lines count for android-dev" "$(printf '%s\n' "$out" | tail -1)" "exit=0"
cat "$work/dev.log" "$work/no-core.log" >"$work/dev-and-release.log"
out="$(units plain check "$work/dev-and-release.log" "$arm" framebind-gallery-android release)"
check "an android-dev line does not fill a release gap" "$(has "$out" "framebind_core has no forge line for $arm release") $(printf '%s\n' "$out" | tail -1)" "yes exit=1"
sed 's/^forge framebind_core \([^ ]*\) \([^ ]*\) release FORGE_OPT_DISABLE=heap2stack plugin_sha256=[0-9a-f]*$/llvm framebind_core \1 \2 android-dev listed/' "$complete" >"$work/listed-dev.log"
out="$(units listed check "$work/listed-dev.log" "$arm" framebind-gallery-android release)"
check "llvm listed of another profile does not count" "$(printf '%s\n' "$out" | tail -1)" "exit=1"

# Only a forge line whose sixth field turns heap2stack off counts: a line of a build before the
# flag (five fields) or with the pass on does not, so a warm folder of such a build, whose units
# cargo does not compile again, fails here.
awk '{ print $1, $2, $3, $4, $5 }' "$complete" >"$work/no-flags.log"
out="$(units plain check "$work/no-flags.log" "$arm" framebind-gallery-android release)"
check "forge lines without the flags field fail" "$(printf '%s\n' "$out" | tail -1)" "exit=1"
check "the failure names the flag" "$(has "$out" "framebind_core was compiled for $arm release without FORGE_OPT_DISABLE=heap2stack")" yes
sed 's/ FORGE_OPT_DISABLE=heap2stack / FORGE_OPT_DISABLE=dse /' "$complete" >"$work/pass-on.log"
out="$(units plain check "$work/pass-on.log" "$arm" framebind-gallery-android release)"
check "forge lines with heap2stack on fail" "$(printf '%s\n' "$out" | tail -1)" "exit=1"
sed 's/ FORGE_OPT_DISABLE=heap2stack / FORGE_OPT_DISABLE=heap2stackx /' "$complete" >"$work/pass-like.log"
out="$(units plain check "$work/pass-like.log" "$arm" framebind-gallery-android release)"
check "a pass name that only contains heap2stack fails" "$(printf '%s\n' "$out" | tail -1)" "exit=1"
sed 's/ FORGE_OPT_DISABLE=heap2stack / FORGE_OPT_DISABLE=dse,heap2stack,licm /' "$complete" >"$work/pass-list.log"
out="$(units plain check "$work/pass-list.log" "$arm" framebind-gallery-android release)"
check "heap2stack in a list of passes counts" "$(printf '%s\n' "$out" | tail -1)" "exit=0"
grep -v ' framebind_core ' "$complete" >"$work/old-core.log"
grep ' framebind_core ' "$work/no-flags.log" >>"$work/old-core.log"
out="$(units plain check "$work/old-core.log" "$arm" framebind-gallery-android release)"
check "one crate without the flag fails naming it" "$(has "$out" "framebind_core was compiled for $arm release without") $(printf '%s\n' "$out" | tail -1)" "yes exit=1"
# A crate linked in two versions, one built with the flag and one without, is reported unflagged.
awk '$2 == "jni" && !seen { seen = 1; print $1, $2, $3, $4, $5; next } { print }' "$complete" >"$work/half-jni.log"
out="$(units plain check "$work/half-jni.log" "$arm" framebind-gallery-android release)"
check "half-flagged jni is reported unflagged" "$(has "$out" "jni was compiled for $arm release without FORGE_OPT_DISABLE=heap2stack") $(printf '%s\n' "$out" | tail -1)" "yes exit=1"

# Only a forge line whose seventh field is the pin's plugin hash counts: cargo compiles no unit
# again when only the plugin changes, so a warm folder built by another plugin, or before the
# field (six fields), fails here.
sed "s/ plugin_sha256=$pin_hash\$/ plugin_sha256=$(printf '0%.0s' $(seq 64))/" "$complete" >"$work/other-plugin.log"
out="$(units plain check "$work/other-plugin.log" "$arm" framebind-gallery-android release)"
check "forge lines of another plugin fail" "$(printf '%s\n' "$out" | tail -1)" "exit=1"
check "the failure names the plugin" "$(has "$out" "framebind_core was compiled for $arm release by another forge plugin")" yes
awk '{ print $1, $2, $3, $4, $5, $6 }' "$complete" >"$work/no-plugin.log"
out="$(units plain check "$work/no-plugin.log" "$arm" framebind-gallery-android release)"
check "forge lines without the plugin field fail" "$(has "$out" "framebind_core was compiled for $arm release by another forge plugin") $(printf '%s\n' "$out" | tail -1)" "yes exit=1"
grep -v ' framebind_core ' "$complete" >"$work/old-plugin-core.log"
grep ' framebind_core ' "$work/other-plugin.log" >>"$work/old-plugin-core.log"
out="$(units plain check "$work/old-plugin-core.log" "$arm" framebind-gallery-android release)"
check "one crate of another plugin fails naming it" "$(has "$out" "framebind_core was compiled for $arm release by another forge plugin") $(has "$out" "objc2") $(printf '%s\n' "$out" | tail -1)" "yes no exit=1"

# An empty or missing log fails.
: >"$work/empty.log"
out="$(units plain check "$work/empty.log" "$arm" framebind-gallery-android release)"
check "an empty log fails" "$(has "$out" "the units log is empty") $(printf '%s\n' "$out" | tail -1)" "yes exit=1"
out="$(units plain check "$work/none.log" "$arm" framebind-gallery-android release)"
check "a missing log fails" "$(has "$out" "no units log at") $(printf '%s\n' "$out" | tail -1)" "yes exit=1"

# Lines of another target do not count.
sed "s/ $arm / aarch64-apple-ios /" "$complete" >"$work/other-target.log"
out="$(units plain check "$work/other-target.log" "$arm" framebind-gallery-android release)"
check "lines of another target do not count" "$(printf '%s\n' "$out" | tail -1)" "exit=1"
cat "$macabi" "$work/no-core.log" >"$work/mixed.log"
out="$(units plain check "$work/mixed.log" "$arm" framebind-gallery-android release)"
check "Catalyst lines do not stand in for Android ones" "$(has "$out" "framebind_core has no forge line for $arm release") $(printf '%s\n' "$out" | tail -1)" "yes exit=1"

# cargo tree failing is a tool failure, and its output is not shown.
out="$(STUB_EXIT=101 units plain check "$complete" "$arm" framebind-gallery-android release)"
check "a failing cargo tree exits 2" "$(printf '%s\n' "$out" | tail -1)" "exit=2"
check "cargo's output is not shown" "$(has "$out" "must not be shown")" no

# Bad arguments.
out="$(units plain check "$complete" "$arm" framebind-gallery-android)"
check "a missing profile exits 64" "$(printf '%s\n' "$out" | tail -1)" "exit=64"
out="$(units plain check "$complete" "$arm" framebind-gallery-android "")"
check "an empty profile exits 64" "$(printf '%s\n' "$out" | tail -1)" "exit=64"
out="$(units plain verify "$complete" "$arm" framebind-gallery-android release)"
check "an unknown command exits 64" "$(printf '%s\n' "$out" | tail -1)" "exit=64"
out="$(units plain check "$complete" x86_64-linux-android framebind-gallery-android release)"
check "a target forge does not build exits 64" "$(printf '%s\n' "$out" | tail -1)" "exit=64"

echo "$cases cases"
if [ "$failed" -ne 0 ]; then
  echo "forge-units-test: FAILED"
  exit 1
fi
echo "forge-units-test: all passed"
