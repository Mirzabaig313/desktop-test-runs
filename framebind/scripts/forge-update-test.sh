#!/usr/bin/env bash
# Tests forge-update.sh on a forge release this test makes (version 0.2.3, against a pin on
# 0.2.2): a stand-in plugin, a throwaway signing key made with the real ssh-keygen (a stub that
# only returns 1 would make the bad-signature cases empty), and the real shasum and tar. Stubs:
# curl serves the release folder and records its arguments; git hands out a tar of this test's
# repository folder (the script builds from HEAD); rustc prints the recorded -vV; uname says
# "Darwin arm64"; df says how much disk is free; and forge-test-host.sh, build-android.sh and
# build-apple.sh inside that repository record their call (and the FORGE_HOME and pin they saw) and
# fail when STUB_FAIL names them. HOME and TMPDIR point into the test's folder. Needs no device, no
# network and no forge.
# The test's folder must have no folder above it that its group or others can write (the plugin
# rule of forge-pin.sh): TMPDIR on macOS (/var/folders/...) qualifies; /tmp does not.
# Usage: scripts/forge-update-test.sh (exits non-zero when a case fails)
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fixtures="$here/fixtures/forge-pin"
# The system bash on macOS is 3.2, the oldest the scripts have to run under.
shell=/bin/bash
if [ ! -x "$shell" ]; then shell=bash; fi
work="$(mktemp -d "${TMPDIR:-/tmp}/forge-update-test.XXXXXX")"
work="$(cd "$work" && pwd -P)"
trap 'chmod -R u+w "$work" 2>/dev/null; rm -rf "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
failed=0
cases=0
unset FORGE_HOME

dir="$work"
while :; do
  mode="$(stat -f '%Lp' "$dir" 2>/dev/null || stat -c '%a' "$dir")"
  if [ $((8#$mode & 8#022)) -ne 0 ]; then
    echo "forge-update-test: $dir is writable by its group or others; set TMPDIR to a folder that is not" >&2
    exit 2
  fi
  [ "$dir" = / ] && break
  dir="$(dirname "$dir")"
done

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

sha() { shasum -a 256 "$1" | awk '{ print $1 }'; }

repo="$work/repo"
scripts="$repo/framebind/scripts"
mkdir -p "$work/bin" "$work/home" "$work/tmp" "$scripts/forge" "$work/stub"

# The tools: stubs first on PATH.
cat >"$work/bin/curl" <<'STUB'
#!/usr/bin/env bash
set -eu
echo "$*" >>"$STUB_CURL_LOG"
out=""
url=""
while [ $# -gt 0 ]; do
  case "$1" in
    -o) out="$2"; shift ;;
    -*) ;;
    *) url="$1" ;;
  esac
  shift
done
src="$STUB_RELEASE/${url##*/}"
[ -f "$src" ] || exit 22
cp "$src" "$out"
STUB
cat >"$work/bin/git" <<'STUB'
#!/usr/bin/env bash
set -eu
while [ "${1:-}" = -C ]; do shift 2; done
case "$1" in
  rev-parse) echo "$STUB_REPO" ;;
  archive) tar -cf - -C "$STUB_REPO" framebind ;;
  *) echo "stub git: unexpected arguments" >&2; exit 64 ;;
esac
STUB
cat >"$work/bin/rustc" <<'STUB'
#!/usr/bin/env bash
set -eu
case "$*" in
  -vV) cat "$STUB_VV" ;;
  *) echo "stub rustc: unexpected arguments" >&2; exit 64 ;;
esac
STUB
cat >"$work/bin/uname" <<'STUB'
#!/usr/bin/env bash
set -eu
case "$1" in
  -sm) echo "${STUB_UNAME:-Darwin arm64}" ;;
  *) echo "stub uname: unexpected arguments" >&2; exit 64 ;;
esac
STUB
cat >"$work/bin/df" <<'STUB'
#!/usr/bin/env bash
echo "Filesystem 1024-blocks Used Available Capacity Mounted on"
echo "stub 1 1 ${STUB_DF_KB:-900000000} 1% /"
STUB
chmod +x "$work/bin/curl" "$work/bin/git" "$work/bin/rustc" "$work/bin/uname" "$work/bin/df"

# The build scripts of the repository's HEAD: each records its name, the forge home and the pin
# version it saw, and fails when STUB_FAIL names it.
cat >"$work/stub/forge-test-host.sh" <<'STUB'
#!/usr/bin/env bash
set -eu
d="$(cd "$(dirname "$0")" && pwd)"
echo "forge-test-host home=${FORGE_HOME:-none} pin=$(sed -n 's/^version=//p' "$d/forge/pin.txt")" >>"$STUB_LOG"
if [ "${STUB_FAIL:-}" = forge-test-host ]; then echo "stub: the heap guard failed"; exit 2; fi
echo "== every step passed"
STUB
cat >"$work/stub/build-android.sh" <<'STUB'
#!/usr/bin/env bash
set -eu
d="$(cd "$(dirname "$0")" && pwd)"
pin="$(sed -n 's/^version=//p' "$d/forge/pin.txt")"
echo "build-android home=${FORGE_HOME:-none} pin=$pin args=$*" >>"$STUB_LOG"
if [ "${STUB_FAIL:-}" = build-android ]; then echo "error: a crate was not compiled by forge"; exit 1; fi
if [ "${STUB_FAIL:-}" = pinned-android ] && [ "$pin" = 0.2.2 ]; then echo "error: the pinned build failed"; exit 1; fi
bytes="${STUB_APK_NEW:-8069253}"
if [ "$pin" = 0.2.2 ]; then bytes="${STUB_APK_OLD:-8068845}"; fi
mkdir -p "$d/../out"
head -c "$bytes" /dev/zero >"$d/../out/app.apk"
echo "BUILD SUCCESSFUL"
echo "APK: $(cd "$d/../out" && pwd)/app.apk"
STUB
cat >"$work/stub/build-apple.sh" <<'STUB'
#!/usr/bin/env bash
set -eu
d="$(cd "$(dirname "$0")" && pwd)"
echo "build-apple home=${FORGE_HOME:-none} pin=$(sed -n 's/^version=//p' "$d/forge/pin.txt") args=$*" >>"$STUB_LOG"
if [ "${STUB_FAIL:-}" = build-apple ]; then echo "error: forge-pin.sh check failed"; exit 1; fi
echo "ok check"
STUB
chmod +x "$work/stub/"*.sh
cp "$work/stub/"*.sh "$scripts/"
cp "$here/forge-pin.sh" "$here/forge-update.sh" "$scripts/" 2>/dev/null || true

# The release: an archive in the installer's layout, its SHA256SUMS.txt, and their signatures.
ssh-keygen -q -t ed25519 -N '' -C forge-update-test -f "$work/release-key"
ssh-keygen -q -t ed25519 -N '' -C forge-update-test-other -f "$work/other-key"
signer=releases@forge.prismsdk.dev
fingerprint="$(ssh-keygen -l -f "$work/release-key.pub" | awk '{ print $2 }')"
driver=librustc_driver-97877d6cb8c2c408.dylib
plugin_rel=backend/librustc_codegen_forge.dylib
new=0.2.3
new_commit=1234567890abcdef1234567890abcdef12345678
asset="forge-v$new-aarch64-apple-darwin.tar.gz"
rustc_commit="$(awk '/^commit-hash:/ { print $2 }' "$fixtures/rustc-vV.txt")"

# Signs file $2 with key $1 into $2.sig.
sign() {
  rm -f "$2.sig"
  ssh-keygen -q -Y sign -f "$1" -n file "$2" >/dev/null 2>&1
}

# Writes release $1 of the new version: PLUGIN_TEXT is the stand-in plugin, MANIFEST_RUSTC the
# manifest's rustc_toolchain; SHA256SUMS.txt and the asset are signed with key $2.
PLUGIN_TEXT="stand-in plugin rustc 1.100.1 (20ddd0171 2026-11-25) @rpath/$driver"
MANIFEST_RUSTC=1.100.1
make_release() {
  local tree="$work/release-tree"
  rm -rf "$tree" "$1"
  mkdir -p "$tree/bin" "$tree/backend/1.99.1" "$1"
  printf '%s\n' "$PLUGIN_TEXT" >"$tree/$plugin_rel"
  printf '#!/bin/sh\nexit 0\n' >"$tree/bin/forge"
  chmod 755 "$tree/bin/forge"
  sed -e "s/\"v0.2.0\"/\"v$new\"/" -e "s/3d67651fed3d7c99d6664f549d66b2c7a3504063/$new_commit/" \
    -e "s/\"rustc_toolchain\": \"1.100.1\"/\"rustc_toolchain\": \"$MANIFEST_RUSTC\"/" \
    "$fixtures/manifest.json" >"$tree/manifest.json"
  tar -czf "$1/$asset" -C "$tree" .
  {
    printf '%s  %s\n' "$(sha "$1/$asset")" "$asset"
    printf '%s  forge-v%s-aarch64-unknown-linux-gnu.tar.gz\n' aaaa1111aaaa1111aaaa1111aaaa1111aaaa1111aaaa1111aaaa1111aaaa1111 "$new"
    printf '%s  forge-v%s-x86_64-unknown-linux-gnu.tar.gz\n' bbbb2222bbbb2222bbbb2222bbbb2222bbbb2222bbbb2222bbbb2222bbbb2222 "$new"
  } >"$1/SHA256SUMS.txt"
  sign "$2" "$1/SHA256SUMS.txt"
  sign "$2" "$1/$asset"
}
make_release "$work/release" "$work/release-key"

# The repository's pin, on 0.2.2, and its signer file.
cat >"$scripts/forge/pin.txt" <<PIN
# forge-update-test
version=0.2.2
commit=a0458e3e42dde5c560ee73daf07a3cab49e8cc38
asset=forge-v0.2.2-aarch64-apple-darwin.tar.gz
asset_sha256=1111111111111111111111111111111111111111111111111111111111111111
sums_sha256=2222222222222222222222222222222222222222222222222222222222222222
plugin=$plugin_rel
plugin_sha256=3333333333333333333333333333333333333333333333333333333333333333
rustc=1.100.1
rustc_commit=$rustc_commit
rustc_driver=$driver
signer=$signer
signer_fingerprint=$fingerprint
codegen=forge
llvm_units=
PIN
printf '%s namespaces="file" %s\n' "$signer" "$(cut -d' ' -f1,2 "$work/release-key.pub")" \
  >"$scripts/forge/allowed_signers"
cp "$scripts/forge/pin.txt" "$work/pin.before"
cp "$scripts/forge/allowed_signers" "$work/signers.before"

# Runs forge-update.sh with the stubs on version $1 (and the case's STUB_* variables); prints the
# output (both streams) and then "exit=<code>".
update() {
  local code=0
  rm -f "$work/stub.log" "$work/curl.log"
  : >"$work/stub.log"
  : >"$work/curl.log"
  PATH="$work/bin:$PATH" HOME="$work/home" TMPDIR="$work/tmp" STUB_REPO="$repo" \
    STUB_VV="$fixtures/rustc-vV.txt" STUB_LOG="$work/stub.log" STUB_CURL_LOG="$work/curl.log" \
    STUB_RELEASE="${STUB_RELEASE:-$work/release}" \
    "$shell" "$scripts/forge-update.sh" "$@" 2>&1 || code=$?
  echo "exit=$code"
}

last_line() { printf '%s\n' "$1" | tail -2 | head -1; }
exit_of() { printf '%s\n' "$1" | tail -1; }
# The stubs that ran, in order.
ran() { awk '{ printf "%s ", $1 }' "$work/stub.log"; }
home_state() { find "$work/home" | sort | tr '\n' ' '; }
leftovers() { find "$work/tmp" -mindepth 2 -maxdepth 2 | sed "s|^$work/tmp/[^/]*/||" | sort | tr '\n' ' '; }

# Checks a refused run $1 of case name $2: exit 1, the last line names step $3 and a log, no
# later stub ran beyond $4, and nothing about moving the pin was printed.
refused() {
  check "$2: exit 1" "$(exit_of "$1")" "exit=1"
  check "$2: the last line names step $3" "$(has "$(last_line "$1")" "step $3 failed")" yes
  check "$2: the last line names the log" "$(has "$(last_line "$1")" "/logs/$3.log")" yes
  check "$2: runs $4" "$(ran)" "$4"
  check "$2: prints no commands to move the pin" "$(has "$1" "forge-pin.sh install")" no
  check "$2: removes the trees" "$(leftovers | grep -c 'tree' || true)" 0
}

# A pass.
home_before="$(home_state)"
out="$(update "$new")"
check "pass: exit 0" "$(exit_of "$out")" "exit=0"
check "pass: runs the four builds in order" "$(ran)" "forge-test-host build-android build-apple build-android "
check "pass: the new version's steps use the temporary home" \
  "$(grep -c "home=$work/tmp/forge-update\.[A-Za-z0-9]*/home pin=$new" "$work/stub.log")" 3
check "pass: the pinned build uses the real home and the pinned version" \
  "$(tail -1 "$work/stub.log" | sed 's/ args=.*//')" "build-android home=$work/home/.forge pin=0.2.2"
check "pass: the Android builds are release builds" "$(grep -c 'build-android .* args=release' "$work/stub.log")" 2
check "pass: the Apple build is a Catalyst release check" "$(grep -c 'args=catalyst --check --release' "$work/stub.log")" 1
check "pass: the table shows the new APK size" "$(has "$out" 8069253)" yes
check "pass: the table shows the pinned APK size" "$(has "$out" 8068845)" yes
check "pass: the table names both versions" "$(has "$out" "$new") $(has "$out" "0.2.2")" "yes yes"
check "pass: nothing but the four files is downloaded" \
  "$(sed 's/.*\///' "$work/curl.log" | tr '\n' ' ')" "SHA256SUMS.txt SHA256SUMS.txt.sig $asset $asset.sig "
check "pass: every download is https only and fails on an HTTP error" \
  "$(grep -c -- '--fail .*--proto =https' "$work/curl.log")" 4
candidate="$(printf '%s\n' "$out" | sed -n 's/^candidate pin: //p')"
check "pass: prints the candidate pin's path" "$([ -f "$candidate" ] && echo yes || echo no)" yes
check "pass: the candidate pin names the new version" "$(sed -n 's/^version=//p' "$candidate")" "$new"
check "pass: the candidate pin names the new commit" "$(sed -n 's/^commit=//p' "$candidate")" "$new_commit"
check "pass: the candidate pin names the new asset" "$(sed -n 's/^asset=//p' "$candidate")" "$asset"
check "pass: the candidate pin holds the asset's hash" "$(sed -n 's/^asset_sha256=//p' "$candidate")" "$(sha "$work/release/$asset")"
check "pass: the candidate pin holds the sums' hash" "$(sed -n 's/^sums_sha256=//p' "$candidate")" "$(sha "$work/release/SHA256SUMS.txt")"
check "pass: the candidate pin holds the plugin's hash" "$(sed -n 's/^plugin_sha256=//p' "$candidate")" \
  "$(printf '%s\n' "$PLUGIN_TEXT" | shasum -a 256 | awk '{ print $1 }')"
check "pass: the candidate pin changes no other line" \
  "$(diff <(grep -vE '^(version|commit|asset|asset_sha256|sums_sha256|plugin_sha256)=' "$work/pin.before") \
    <(grep -vE '^(version|commit|asset|asset_sha256|sums_sha256|plugin_sha256)=' "$candidate") >/dev/null && echo same || echo different)" same
check "pass: prints the commands that move the pin in" \
  "$(has "$out" "cp $candidate $scripts/forge/pin.txt") $(has "$out" "mv $work/home/.forge $work/home/.forge-0.2.2") $(has "$out" "$scripts/forge-pin.sh install")" "yes yes yes"
check "pass: prints the fixture's plugin hash sed for the units fixture" "$(has "$out" "scripts/fixtures/forge-units/units-darwin.txt")" yes
check "pass: names the Linux pins and the signed hashes of their assets" \
  "$(has "$out" pin-linux-aarch64.txt) $(has "$out" aaaa1111aaaa1111) $(has "$out" bbbb2222bbbb2222)" "yes yes yes"
check "pass: changes no file of the repository" "$(cmp -s "$scripts/forge/pin.txt" "$work/pin.before" && cmp -s "$scripts/forge/allowed_signers" "$work/signers.before" && echo same || echo changed)" same
check "pass: changes nothing in the home folder" "$(home_state)" "$home_before"
check "pass: keeps the pin and the logs, nothing else" "$(leftovers)" "logs pin.txt "
check "pass: keeps a log of each step" "$(find "$(dirname "$candidate")/logs" -type f | sed 's|.*/||' | sort | tr '\n' ' ')" \
  "android.log apple.log host-tests.log pinned-android.log plugin.log signatures.log tree.log "

# A bad signature: SHA256SUMS.txt signed by another key.
make_release "$work/release-sig" "$work/release-key"
sign "$work/other-key" "$work/release-sig/SHA256SUMS.txt"
out="$(STUB_RELEASE="$work/release-sig" update "$new")"
refused "$out" "a bad signature of SHA256SUMS.txt" signatures ""

# A bad signature of the asset: the sums are good.
make_release "$work/release-asig" "$work/release-key"
sign "$work/other-key" "$work/release-asig/$asset"
out="$(STUB_RELEASE="$work/release-asig" update "$new")"
refused "$out" "a bad signature of the asset" signatures ""

# A bad hash: the asset is signed, and the signed sums name other bytes for it.
make_release "$work/release-hash" "$work/release-key"
{
  printf '%s  %s\n' 0000000000000000000000000000000000000000000000000000000000000000 "$asset"
  grep -v " $asset\$" "$work/release-hash/SHA256SUMS.txt"
} >"$work/sums.new"
mv "$work/sums.new" "$work/release-hash/SHA256SUMS.txt"
sign "$work/release-key" "$work/release-hash/SHA256SUMS.txt"
out="$(STUB_RELEASE="$work/release-hash" update "$new")"
refused "$out" "a bad hash" signatures ""
check "a bad hash: names the asset's hash" "$(has "$(command cat "$(last_line "$out" | sed 's/.*log: //')")" "SHA-256")" yes

# A signature by a key whose fingerprint is not the pin's.
mv "$scripts/forge/allowed_signers" "$work/signers.keep"
printf '%s namespaces="file" %s\n' "$signer" "$(cut -d' ' -f1,2 "$work/other-key.pub")" >"$scripts/forge/allowed_signers"
out="$(update "$new")"
refused "$out" "a signer key with another fingerprint" signatures ""
mv "$work/signers.keep" "$scripts/forge/allowed_signers"

# A plugin built for another rustc: another driver, another commit, another toolchain.
PLUGIN_TEXT="stand-in plugin rustc 1.100.1 (20ddd0171 2026-11-25) @rpath/librustc_driver-ffffffffffffffff.dylib"
make_release "$work/release-driver" "$work/release-key"
out="$(STUB_RELEASE="$work/release-driver" update "$new")"
refused "$out" "a plugin that links another rustc driver" plugin ""
PLUGIN_TEXT="stand-in plugin rustc 1.100.1 (ffffffff0 2026-11-25) @rpath/$driver"
make_release "$work/release-commit" "$work/release-key"
out="$(STUB_RELEASE="$work/release-commit" update "$new")"
refused "$out" "a plugin built from another rustc commit" plugin ""
PLUGIN_TEXT="stand-in plugin rustc 1.100.1 (20ddd0171 2026-11-25) @rpath/$driver"
MANIFEST_RUSTC=1.101.0
make_release "$work/release-toolchain" "$work/release-key"
out="$(STUB_RELEASE="$work/release-toolchain" update "$new")"
refused "$out" "a manifest for another toolchain" plugin ""
MANIFEST_RUSTC=1.100.1

# A failing guard: the host run stops the update, so no build runs.
out="$(STUB_FAIL=forge-test-host update "$new")"
refused "$out" "a failing guard" host-tests "forge-test-host "
# A failing Android build: the Apple build and the pinned build do not run.
out="$(STUB_FAIL=build-android update "$new")"
refused "$out" "a failing Android build" android "forge-test-host build-android "
# A failing Apple build: the pinned build does not run.
out="$(STUB_FAIL=build-apple update "$new")"
refused "$out" "a failing Apple build" apple "forge-test-host build-android build-apple "

# The pinned build is a comparison only: its failure is told, and the new version still passes.
out="$(STUB_FAIL=pinned-android update "$new")"
check "a failing pinned build: exit 0" "$(exit_of "$out")" "exit=0"
check "a failing pinned build: the table says so" "$(has "$out" "failed, log: ")" yes
check "a failing pinned build: the new version's row still holds its size" "$(has "$out" "8069253 bytes")" yes

# Refusals before any download.
out="$(update)"
check "no version: exit 64" "$(exit_of "$out")" "exit=64"
out="$(update 0.2)"
check "a version that is not x.y.z: exit 64" "$(exit_of "$out")" "exit=64"
out="$(update 0.2.2)"
check "the pinned version: exit 2" "$(exit_of "$out") $(has "$out" "already the pin")" "exit=2 yes"
out="$(STUB_UNAME="Linux aarch64" update "$new")"
check "a Linux machine: exit 2" "$(exit_of "$out") $(has "$out" "Mac")" "exit=2 yes"
check "a Linux machine: downloads nothing" "$(wc -l <"$work/curl.log" | tr -d ' ')" 0
out="$(STUB_DF_KB=1000 update "$new")"
check "a full disk: exit 2, names the disk" "$(exit_of "$out") $(has "$out" "free disk")" "exit=2 yes"
check "a full disk: downloads nothing" "$(wc -l <"$work/curl.log" | tr -d ' ')" 0
mkdir -p "$work/release-none"
out="$(STUB_RELEASE="$work/release-none" update "$new")"
refused "$out" "a release that cannot be downloaded" signatures ""

echo "$cases cases"
if [ "$failed" -ne 0 ]; then
  echo "forge-update-test: FAILED" >&2
  exit 1
fi
echo "forge-update-test: all passed"
