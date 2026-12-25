#!/usr/bin/env bash
# Tests forge-pin.sh check and install on a forge install and a forge release this test makes:
# a stand-in plugin, the recorded manifest.json and `rustc -vV` of scripts/fixtures/forge-pin/,
# a throwaway signing key made with the real ssh-keygen, and the real shasum and tar. A stub curl
# serves the release folder and records its arguments; a stub rustc prints the recorded -vV (or
# STUB_VV) and STUB_SYSROOT for --print sysroot. HOME, FORGE_HOME and TMPDIR point into the
# test's folder. The script is copied into a temporary scripts/ folder with the pin.txt and
# allowed_signers of the case. Needs no device, no network and no forge.
# The test's folder must have no folder above it that its group or others can write (the check's
# ownership rule): TMPDIR on macOS (/var/folders/...) is such a folder; /tmp is not.
# Usage: scripts/forge-pin-test.sh (exits non-zero when a case fails)
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fixtures="$here/fixtures/forge-pin"
# The system bash on macOS is 3.2, the oldest the scripts have to run under.
shell=/bin/bash
if [ ! -x "$shell" ]; then shell=bash; fi
work="$(mktemp -d "${TMPDIR:-/tmp}/forge-pin-test.XXXXXX")"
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
    echo "forge-pin-test: $dir is writable by its group or others; set TMPDIR to a folder that is not" >&2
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

# The tools: stub curl and rustc first on PATH.
mkdir -p "$work/bin" "$work/sysroot/lib" "$work/tmp" "$work/scripts/forge"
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
cat >"$work/bin/rustc" <<'STUB'
#!/usr/bin/env bash
set -eu
case "$*" in
  -vV) cat "$STUB_VV" ;;
  "--print sysroot") echo "$STUB_SYSROOT" ;;
  *) echo "stub rustc: unexpected arguments" >&2; exit 64 ;;
esac
STUB
# The build machine: this Mac unless the case sets STUB_UNAME ("<system> <machine>").
cat >"$work/bin/uname" <<'STUB'
#!/usr/bin/env bash
set -eu
machine="${STUB_UNAME:-Darwin arm64}"
case "$1" in
  -sm) echo "$machine" ;;
  *) echo "stub uname: unexpected arguments" >&2; exit 64 ;;
esac
STUB
chmod +x "$work/bin/curl" "$work/bin/rustc" "$work/bin/uname"
driver=librustc_driver-97877d6cb8c2c408.dylib
: >"$work/sysroot/lib/$driver"
cp "$here/forge-pin.sh" "$work/scripts/"

# The release: an archive in the installer's layout, its SHA256SUMS.txt, and their signatures.
ssh-keygen -q -t ed25519 -N '' -C forge-pin-test -f "$work/release-key"
ssh-keygen -q -t ed25519 -N '' -C forge-pin-test-other -f "$work/other-key"
signer=releases@forge.prismsdk.dev
fingerprint="$(ssh-keygen -l -f "$work/release-key.pub" | awk '{ print $2 }')"
asset=forge-v0.2.0-aarch64-apple-darwin.tar.gz
plugin_rel=backend/librustc_codegen_forge.dylib

make_tree() {
  mkdir -p "$1/bin" "$1/backend/1.99.1"
  printf 'stand-in forge plugin for 1.100.1\n' >"$1/$plugin_rel"
  printf '#!/bin/sh\nexit 0\n' >"$1/bin/forge"
  chmod 755 "$1/bin/forge"
  cp "$fixtures/manifest.json" "$1/manifest.json"
}
make_tree "$work/tree"
plugin_sha="$(sha "$work/tree/$plugin_rel")"

# Signs file $2 with key $1 into $2.sig.
sign() {
  rm -f "$2.sig"
  ssh-keygen -q -Y sign -f "$1" -n file "$2" >/dev/null 2>&1
}

# Writes the release into folder $1 from tree $2, and signs SHA256SUMS.txt with key $3.
make_release() {
  mkdir -p "$1"
  tar -czf "$1/$asset" -C "$2" .
  printf '%s  %s\n' "$(sha "$1/$asset")" "$asset" >"$1/SHA256SUMS.txt"
  sign "$3" "$1/SHA256SUMS.txt"
}
make_release "$work/release" "$work/tree" "$work/release-key"
asset_sha="$(sha "$work/release/$asset")"
sums_sha="$(sha "$work/release/SHA256SUMS.txt")"
rustc_commit="$(awk '/^commit-hash:/ { print $2 }' "$fixtures/rustc-vV.txt")"

# Writes the case's pin.txt: the test release's values, then each KEY=value argument in place of
# its line.
write_pin() {
  {
    echo "# forge-pin-test"
    echo "version=0.2.0"
    echo "commit=3d67651fed3d7c99d6664f549d66b2c7a3504063"
    echo "asset=$asset"
    echo "asset_sha256=$asset_sha"
    echo "sums_sha256=$sums_sha"
    echo "plugin=$plugin_rel"
    echo "plugin_sha256=$plugin_sha"
    echo "rustc=1.100.1"
    echo "rustc_commit=$rustc_commit"
    echo "rustc_driver=$driver"
    echo "signer=$signer"
    echo "signer_fingerprint=$fingerprint"
    echo "codegen=forge"
    echo "llvm_units="
  } >"$work/scripts/forge/pin.txt"
  local kv
  for kv in "$@"; do
    awk -v k="${kv%%=*}" -v line="$kv" -F= '$1 == k { print line; next } { print }' \
      "$work/scripts/forge/pin.txt" >"$work/pin.new"
    mv "$work/pin.new" "$work/scripts/forge/pin.txt"
  done
  printf '%s namespaces="file" %s\n' "$signer" "$(cut -d' ' -f1,2 "$work/release-key.pub")" \
    >"$work/scripts/forge/allowed_signers"
}

# A forge install as the installer and `forge setup` leave it, in $1.
make_install() {
  rm -rf "$1"
  make_tree "$1"
  { cat "$fixtures/rustc-vV.txt"; echo "toolchain: 1.100.1"; } >"$1/backend/librustc_codegen_forge.rustc-version"
  chmod 600 "$1/backend/librustc_codegen_forge.rustc-version"
}

# Runs forge-pin.sh with the stubs; HOME is $work/home unless the case sets it. Prints the output
# (both streams) and then "exit=<code>".
pin() {
  local code=0
  PATH="${EXTRA_PATH:-}$work/bin:$PATH" HOME="${CASE_HOME:-$work/home}" TMPDIR="$work/tmp" \
    STUB_VV="${STUB_VV:-$fixtures/rustc-vV.txt}" STUB_SYSROOT="$work/sysroot" \
    STUB_RELEASE="${STUB_RELEASE:-$work/release}" STUB_CURL_LOG="$work/curl.log" \
    "$shell" "$work/scripts/forge-pin.sh" "$@" 2>&1 || code=$?
  echo "exit=$code"
}

# The case's output without its exit line, counted in lines.
lines() { printf '%s\n' "$1" | sed '$d' | wc -l | tr -d ' '; }

home="$work/home/.forge"
mkdir -p "$work/home"

# Checks that `check` fails with exit 2 and one line holding $2, for case name $1.
refused_check() {
  local out
  out="$(FORGE_HOME="$home" pin check)"
  check "check refuses $1: exit 2" "$(printf '%s\n' "$out" | tail -1)" "exit=2"
  check "check refuses $1: one line" "$(lines "$out")" 1
  check "check refuses $1: names it" "$(has "$out" "$2")" yes
}

# check: passes on the fixture install.
write_pin
make_install "$home"
out="$(FORGE_HOME="$home" pin check)"
check "check passes on the fixture install" "$(printf '%s\n' "$out" | tail -1)" "exit=0"
check "check prints one line" "$(lines "$out")" 1
out="$(unset FORGE_HOME; pin check)"
check "check finds ~/.forge without FORGE_HOME" "$(printf '%s\n' "$out" | tail -1)" "exit=0"

printf 'x' >>"$home/$plugin_rel"
refused_check "a changed plugin byte" "SHA-256"
make_install "$home"
rm "$home/$plugin_rel"
refused_check "a missing plugin" "no plugin"
make_install "$home"
sed 's/"git_sha": "[0-9a-f]*"/"git_sha": "0000000000000000000000000000000000000000"/' "$home/manifest.json" >"$work/m" && mv "$work/m" "$home/manifest.json"
refused_check "another git_sha in manifest.json" "git_sha"
make_install "$home"
sed 's/"version": "v0.2.0"/"version": "v0.2.1"/' "$home/manifest.json" >"$work/m" && mv "$work/m" "$home/manifest.json"
refused_check "another version in manifest.json" "version"
make_install "$home"
sed 's/^commit-hash: .*/commit-hash: 0000000000000000000000000000000000000000/' "$home/backend/librustc_codegen_forge.rustc-version" >"$work/m" && mv "$work/m" "$home/backend/librustc_codegen_forge.rustc-version"
refused_check "a marker with another commit" "marker"
make_install "$home"
sed 's/^release: .*/release: 1.100.0/' "$home/backend/librustc_codegen_forge.rustc-version" >"$work/m" && mv "$work/m" "$home/backend/librustc_codegen_forge.rustc-version"
refused_check "a marker with another release" "marker"
make_install "$home"
rm "$home/backend/librustc_codegen_forge.rustc-version"
refused_check "a missing marker" "marker"
make_install "$home"
sed 's/^commit-hash: .*/commit-hash: 1111111111111111111111111111111111111111/' "$fixtures/rustc-vV.txt" >"$work/vv-other"
out="$(STUB_VV="$work/vv-other" FORGE_HOME="$home" pin check)"
check "check refuses another active rustc" "$(has "$out" "rustc -vV") $(printf '%s\n' "$out" | tail -1)" "yes exit=2"
rm "$work/sysroot/lib/$driver"
refused_check "a missing rustc driver" "$driver"
: >"$work/sysroot/lib/$driver"
chmod g+w "$home/backend"
refused_check "a group-writable folder above the plugin" "writable"
chmod g-w "$home/backend"
chmod o+w "$home"
refused_check "an other-writable folder above the plugin" "writable"
chmod o-w "$home"
chmod g+w "$work/home"
refused_check "a writable folder two above the plugin" "writable"
chmod g-w "$work/home"
chmod g+w "$home/$plugin_rel"
refused_check "a group-writable plugin" "writable"
chmod g-w "$home/$plugin_rel"
mv "$home/$plugin_rel" "$work/plugin-elsewhere"
ln -s "$work/plugin-elsewhere" "$home/$plugin_rel"
refused_check "a plugin that is a symbolic link" "symbolic link"
make_install "$home"
if [ "$(id -u)" = 0 ]; then
  chown nobody "$home/$plugin_rel"
  refused_check "a plugin owned by another user" "owned by"
  make_install "$home"
else
  echo "skip check refuses a plugin owned by another user: making one needs root"
fi
# The same rule seen from the other side: a stub id makes check run as another user, so the
# plugin and its folders are another user's.
mkdir -p "$work/bin-id"
printf '#!/bin/sh\necho 4242\n' >"$work/bin-id/id"
chmod +x "$work/bin-id/id"
out="$(EXTRA_PATH="$work/bin-id:" FORGE_HOME="$home" pin check)"
check "check refuses a plugin another user owns" "$(has "$out" "owned by another user") $(printf '%s\n' "$out" | tail -1)" "yes exit=2"
out="$(FORGE_HOME=relative/.forge pin check)"
check "check refuses a relative FORGE_HOME" "$(printf '%s\n' "$out" | tail -1)" "exit=2"
write_pin plugin_sha256=
out="$(FORGE_HOME="$home" pin check)"
check "check refuses an empty pin value" "$(has "$out" "plugin_sha256") $(printf '%s\n' "$out" | tail -1)" "yes exit=2"
write_pin
grep -v '^rustc_driver=' "$work/scripts/forge/pin.txt" >"$work/p" && mv "$work/p" "$work/scripts/forge/pin.txt"
out="$(FORGE_HOME="$home" pin check)"
check "check refuses a pin without rustc_driver" "$(has "$out" "rustc_driver") $(printf '%s\n' "$out" | tail -1)" "yes exit=2"
write_pin

# install: a good release installs, in the installer's layout, and passes check.
new="$work/new/.forge"
rm -f "$work/curl.log"
out="$(FORGE_HOME="$new" pin install)"
check "install installs a good release" "$(printf '%s\n' "$out" | tail -1)" "exit=0"
check "install writes the pinned plugin" "$(sha "$new/$plugin_rel" 2>/dev/null || echo none)" "$plugin_sha"
check "install writes bin/forge and manifest.json" "$([ -x "$new/bin/forge" ] && [ -f "$new/manifest.json" ] && echo yes || echo no)" yes
check "install writes the marker of the pinned rustc" "$(grep '^commit-hash:' "$new/backend/librustc_codegen_forge.rustc-version" 2>/dev/null || echo none)" "commit-hash: $rustc_commit"
out="$(FORGE_HOME="$new" pin check)"
check "check passes on what install wrote" "$(printf '%s\n' "$out" | tail -1)" "exit=0"
check "install downloads three files" "$(wc -l <"$work/curl.log" | tr -d ' ')" 3
check "every download is https only and fails on an HTTP error" "$(grep -c -- '--fail .*--proto =https' "$work/curl.log")" 3
check "install leaves no scratch folder" "$(find "$work/tmp" -mindepth 1 | wc -l | tr -d ' ')" 0
out="$(FORGE_HOME="$new" pin install)"
check "install refuses a home that holds a plugin" "$(has "$out" "already") $(printf '%s\n' "$out" | tail -1)" "yes exit=2"

# A release with one top folder installs too.
mkdir -p "$work/tree-top"
cp -R "$work/tree" "$work/tree-top/forge-v0.2.0-aarch64-apple-darwin"
make_release "$work/release-top" "$work/tree-top" "$work/release-key"
write_pin asset_sha256="$(sha "$work/release-top/$asset")" sums_sha256="$(sha "$work/release-top/SHA256SUMS.txt")"
out="$(STUB_RELEASE="$work/release-top" FORGE_HOME="$work/top/.forge" pin install)"
check "install takes a release with one top folder" "$(printf '%s\n' "$out" | tail -1) $(sha "$work/top/.forge/$plugin_rel" 2>/dev/null || echo none)" "exit=0 $plugin_sha"
write_pin

# Checks that `install` from release folder $2 fails with exit 2 holding $3, and installs nothing.
refused_install() {
  local out target="$work/refused/.forge"
  rm -rf "$work/refused"
  out="$(STUB_RELEASE="$2" FORGE_HOME="$target" pin install)"
  check "install refuses $1: exit 2" "$(printf '%s\n' "$out" | tail -1)" "exit=2"
  check "install refuses $1: names it" "$(has "$out" "$3")" yes
  check "install refuses $1: installs nothing" "$([ -e "$target" ] && echo installed || echo none)" none
  check "install refuses $1: leaves no scratch folder" "$(find "$work/tmp" -mindepth 1 | wc -l | tr -d ' ')" 0
}

# A wrong asset: other bytes behind the same SHA256SUMS.txt line.
cp -R "$work/release" "$work/release-asset"
printf 'x' >>"$work/release-asset/$asset"
refused_install "a wrong asset hash" "$work/release-asset" "the asset"

# A wrong SHA256SUMS.txt line, signed and pinned, so only the line differs.
cp -R "$work/release" "$work/release-line"
printf '%s  %s\n' "0000000000000000000000000000000000000000000000000000000000000000" "$asset" >"$work/release-line/SHA256SUMS.txt"
sign "$work/release-key" "$work/release-line/SHA256SUMS.txt"
write_pin sums_sha256="$(sha "$work/release-line/SHA256SUMS.txt")"
refused_install "a wrong SHA256SUMS.txt line" "$work/release-line" "line for the asset"
write_pin

# A SHA256SUMS.txt other than the pinned one.
write_pin sums_sha256=0000000000000000000000000000000000000000000000000000000000000000
refused_install "a SHA256SUMS.txt that is not the pinned one" "$work/release" "sums_sha256"
write_pin

# A bad signature: SHA256SUMS.txt signed by another key.
cp -R "$work/release" "$work/release-sig"
sign "$work/other-key" "$work/release-sig/SHA256SUMS.txt"
refused_install "a bad signature" "$work/release-sig" "signature"

# A second allowed_signers line for the same signer, with another key, signs SHA256SUMS.txt: the
# first line's key is the one whose fingerprint matches the pin, and only it may sign.
write_pin
printf '%s namespaces="file" %s\n' "$signer" "$(cut -d' ' -f1,2 "$work/other-key.pub")" \
  >>"$work/scripts/forge/allowed_signers"
refused_install "a signature by a second key for the signer" "$work/release-sig" "signature"
write_pin

# A signer key with another fingerprint than the pin's.
write_pin signer_fingerprint="$(ssh-keygen -l -f "$work/other-key.pub" | awk '{ print $2 }')"
refused_install "a signer key with another fingerprint" "$work/release" "fingerprint"
write_pin

# A missing download.
mkdir -p "$work/release-empty"
refused_install "a release it cannot download" "$work/release-empty" "download"

# A release whose plugin is not the pinned one, behind matching hashes and a good signature.
cp -R "$work/tree" "$work/tree-plugin"
printf 'another plugin\n' >"$work/tree-plugin/$plugin_rel"
make_release "$work/release-plugin" "$work/tree-plugin" "$work/release-key"
write_pin asset_sha256="$(sha "$work/release-plugin/$asset")" sums_sha256="$(sha "$work/release-plugin/SHA256SUMS.txt")"
refused_install "a release with another plugin" "$work/release-plugin" "SHA-256"
write_pin

# On Linux the five values that differ between build machines come from
# pin-linux-<machine>.txt, and every other value from pin.txt.
linux_plugin=backend/librustc_codegen_forge.so
linux_asset=forge-v0.2.0-aarch64-unknown-linux-gnu.tar.gz
linux_driver=librustc_driver-0123456789abcdef.so
linux_pin="$work/scripts/forge/pin-linux-aarch64.txt"
cp -R "$work/tree" "$work/tree-linux"
rm "$work/tree-linux/$plugin_rel"
printf 'stand-in forge plugin for Linux\n' >"$work/tree-linux/$linux_plugin"
mac_asset="$asset"
asset="$linux_asset"
make_release "$work/release-linux" "$work/tree-linux" "$work/release-key"
asset="$mac_asset"
write_pin sums_sha256="$(sha "$work/release-linux/SHA256SUMS.txt")"
printf '%s\n' "asset=$linux_asset" "asset_sha256=$(sha "$work/release-linux/$linux_asset")" \
  "plugin=$linux_plugin" "plugin_sha256=$(sha "$work/tree-linux/$linux_plugin")" \
  "rustc_driver=$linux_driver" >"$linux_pin"
: >"$work/sysroot/lib/$linux_driver"
linux_home="$work/linux/.forge"
out="$(STUB_UNAME="Linux aarch64" STUB_RELEASE="$work/release-linux" FORGE_HOME="$linux_home" pin install)"
check "linux: install takes the machine's asset" "$(printf '%s\n' "$out" | tail -1)" "exit=0"
check "linux: the marker is named after the .so plugin" \
  "$([ -f "$linux_home/backend/librustc_codegen_forge.rustc-version" ] && echo yes || echo no)" yes
out="$(STUB_UNAME="Linux aarch64" FORGE_HOME="$linux_home" pin check)"
check "linux: check passes on the machine's values" "$(has "$out" "forge 0.2.0 checked") $(printf '%s\n' "$out" | tail -1)" "yes exit=0"
out="$(FORGE_HOME="$linux_home" pin check)"
check "linux: a Mac does not read the Linux values" "$(has "$out" "no plugin at") $(printf '%s\n' "$out" | tail -1)" "yes exit=2"
# A Linux machine with no file of its own never falls back on the Mac's values.
out="$(STUB_UNAME="Linux riscv64" FORGE_HOME="$home" pin check)"
check "linux: a machine with no pin is refused" \
  "$(has "$out" "pin-linux-riscv64.txt has no plugin line") $(printf '%s\n' "$out" | tail -1)" "yes exit=2"
# A shared value in a machine's file changes nothing: pin.txt is its one source.
echo "version=9.9.9" >>"$linux_pin"
out="$(STUB_UNAME="Linux aarch64" FORGE_HOME="$linux_home" pin check)"
check "linux: the version comes from pin.txt alone" "$(has "$out" "forge 0.2.0 checked")" yes
write_pin

# Debian's slim image has sha256sum and no shasum.
mkdir -p "$work/bin-debian"
for tool in awk dirname bash env; do ln -s "$(command -v "$tool")" "$work/bin-debian/$tool"; done
cp "$work/bin/uname" "$work/bin-debian/uname"
# shellcheck disable=SC2016 # the stub's own $1
printf '#!/bin/bash\necho "0123abcd  $1"\n' >"$work/bin-debian/sha256sum"
chmod +x "$work/bin-debian/sha256sum"
# shellcheck disable=SC2016 # the inner bash expands $1 and $2, not this one
check "sha256_of reads sha256sum where there is no shasum" \
  "$(PATH="$work/bin-debian" "$shell" -c '. "$1"; sha256_of "$2"' sha "$work/scripts/forge-pin.sh" /x 2>&1 || true)" 0123abcd

# The repository's own pins name one release: each Linux file holds the five values of its machine
# and no other key, and its asset is that machine's file of pin.txt's version.
pinned_version="$(sed -n 's/^version=//p' "$here/forge/pin.txt")"
for machine in aarch64 x86_64; do
  file="$here/forge/pin-linux-$machine.txt"
  check "pins: $machine holds the machine's keys only" \
    "$(grep -v '^#' "$file" | cut -d= -f1 | sort | tr '\n' ' ')" "asset asset_sha256 codegen plugin plugin_sha256 rustc_driver "
  check "pins: $machine names pin.txt's version" "$(sed -n 's/^asset=//p' "$file")" \
    "forge-v$pinned_version-$machine-unknown-linux-gnu.tar.gz"
  check "pins: $machine has two SHA-256 values" "$(LC_ALL=C grep -cE '^(asset|plugin)_sha256=[0-9a-f]{64}$' "$file")" 2
done

# The flag every forge build sets, and the marker that ties a target folder to it, as the
# wrapper and forge-test-host.sh call them: each call sources the script in a fresh bash.
flags_fn() {
  local code=0
  # shellcheck disable=SC2016 # the inner bash expands $1 and $@, not this one
  "$shell" -c '. "$1"; shift; "$@"' flags "$work/scripts/forge-pin.sh" "$@" 2>&1 || code=$?
  echo " exit=$code"
}
for case in "|heap2stack" "dse|dse,heap2stack" "licm,dse|licm,dse,heap2stack" \
  "heap2stack|heap2stack" "dse,heap2stack,licm|dse,heap2stack,licm" \
  "heap2stackx|heap2stackx,heap2stack" "xheap2stack|xheap2stack,heap2stack" "dse,|dse,heap2stack"; do
  check "flags: '${case%%|*}' becomes '${case#*|}'" "$(flags_fn forge_opt_disable "${case%%|*}")" "${case#*|} exit=0"
done
for bad in "dse heap2stack" "dse;rm" DSE "dse=1" "dse/x" "\$x"; do
  check "flags: '$bad' is refused" "$(flags_fn forge_opt_disable "$bad")" " exit=1"
done

# forge-test-host.sh's tie: a folder with no file is tied, a folder that holds files and no
# marker is refused, a marker of other flags is refused, the same flags pass again.
mkdir -p "$work/host-fresh"
check "flags: an empty folder is tied" \
  "$(flags_fn forge_flags_tie "$work/host-fresh" FORGE_OPT_DISABLE=heap2stack forge_folder_has_files)" " exit=0"
check "flags: the tie writes the marker" "$(cat "$work/host-fresh/framebind-forge-flags")" FORGE_OPT_DISABLE=heap2stack
check "flags: the tie leaves no part file" "$(ls "$work/host-fresh")" framebind-forge-flags
check "flags: the same flags pass again" \
  "$(flags_fn forge_flags_tie "$work/host-fresh" FORGE_OPT_DISABLE=heap2stack forge_folder_has_files)" " exit=0"
check "flags: other flags are refused" \
  "$(flags_fn forge_flags_tie "$work/host-fresh" FORGE_OPT_DISABLE=dse,heap2stack forge_folder_has_files)" " exit=1"
check "flags: a refusal keeps the marker" "$(cat "$work/host-fresh/framebind-forge-flags")" FORGE_OPT_DISABLE=heap2stack
mkdir -p "$work/host-old/release"
check "flags: files and no marker are refused" \
  "$(flags_fn forge_flags_tie "$work/host-old" FORGE_OPT_DISABLE=heap2stack forge_folder_has_files)" " exit=2"
check "flags: a refused folder gets no marker" "$([ -e "$work/host-old/framebind-forge-flags" ] && echo marker || echo none)" none
check "flags: a missing folder holds no files" "$(flags_fn forge_folder_has_files "$work/host-missing")" " exit=1"
# A marker that cannot be written is its own refusal (3), not "other flags": a folder that is not
# writable, and a marker path that is a folder (the link lands inside it, no file appears).
mkdir -p "$work/host-locked"
chmod 555 "$work/host-locked"
check "flags: an unwritable folder is refused as such" \
  "$(flags_fn forge_flags_tie "$work/host-locked" FORGE_OPT_DISABLE=heap2stack forge_folder_has_files)" " exit=3"
chmod 755 "$work/host-locked"
mkdir -p "$work/host-dir/framebind-forge-flags"
check "flags: a marker path that is a folder is refused" \
  "$(flags_fn forge_flags_tie "$work/host-dir" FORGE_OPT_DISABLE=heap2stack false)" " exit=3"
# A marker that cannot be read is its own refusal (4), and nothing is printed.
mkdir -p "$work/host-unreadable"
printf 'FORGE_OPT_DISABLE=heap2stack\n' >"$work/host-unreadable/framebind-forge-flags"
chmod 000 "$work/host-unreadable/framebind-forge-flags"
check "flags: an unreadable marker is refused as such" \
  "$(flags_fn forge_flags_tie "$work/host-unreadable" FORGE_OPT_DISABLE=heap2stack false)" " exit=4"
chmod 644 "$work/host-unreadable/framebind-forge-flags"

# forge_unset_internal, which the wrapper and forge-test-host.sh run first: every inherited
# __FORGE_* variable is gone from the shell and from what it runs, a name that only looks alike
# and forge's documented FORGE_* knobs stay, and it prints nothing.
internal_names() {
  # shellcheck disable=SC2016 # the inner bash expands $1, $2 and the substitution, not this one
  env __FORGE_LLVM_CODEGEN=1 __FORGE_X=1 __FORGEX=1 FORGE_OPT_DISABLE=dse "$shell" -c \
    '. "$1"; forge_unset_internal; printf "said:%s " "$(forge_unset_internal 2>&1)"
     "$2" -c "compgen -e" | grep FORGE | tr "\n" " "' \
    internal "$work/scripts/forge-pin.sh" "$shell"
}
check "internal: inherited __FORGE_ names are unset" "$(internal_names)" "said: FORGE_OPT_DISABLE __FORGEX "
# A name bash cannot unset (bash 3.2 lists __FORGE_A.B among the exported names): the function
# fails and prints nothing, so its caller stops with a fixed line of its own.
# shellcheck disable=SC2016 # the inner bash expands $1 and $code, not this one
out="$(env '__FORGE_A.B=secret-value' "$shell" -c \
  '. "$1"; code=0; forge_unset_internal || code=$?; echo "exit=$code"' \
  internal "$work/scripts/forge-pin.sh" 2>&1)"
check "internal: a name bash cannot unset fails silently" "$out" "exit=1"

# forge_unset_knobs, which the same two scripts run: every inherited FORGE_* variable is gone but
# the names it is given, and a name that only looks alike stays.
knob_names() {
  # shellcheck disable=SC2016 # the inner bash expands $1, $2 and the substitution, not this one
  env FORGE_NO_FAST_O0=1 FORGE_OPT=0 FORGE_OPT_DISABLE=dse FORGE_HOME=/x FORGEX=1 __FORGE_X=1 "$shell" -c \
    '. "$1"; shell="$2"; shift 2; forge_unset_knobs "$@"; printf "said:%s " "$(forge_unset_knobs "$@" 2>&1)"
     "$shell" -c "compgen -e" | grep FORGE | tr "\n" " "' \
    knobs "$work/scripts/forge-pin.sh" "$shell" "$@"
}
check "knobs: the names kept" "$(knob_names FORGE_HOME FORGE_OPT_DISABLE)" "said: FORGEX FORGE_HOME FORGE_OPT_DISABLE __FORGE_X "
check "knobs: a kept name is a whole name" "$(knob_names FORGE_OPT)" "said: FORGEX FORGE_OPT __FORGE_X "

# forge-test-host.sh, run on the fixture install with forge-pin.sh check's stubs: the fixture's
# bin/forge exits 0, so every test step passes at once and only the script's own logic runs. Its
# target/forge-host marker holds the flags and the pin's plugin hash, and forge-pin.sh check runs
# before the marker is read or written.
cp "$here/forge-test-host.sh" "$work/scripts/"
write_pin
make_install "$home"
host_run() {
  local code=0
  env PATH="$work/bin:$PATH" HOME="$work/home" TMPDIR="$work/tmp" FORGE_HOME="$home" \
    STUB_VV="$fixtures/rustc-vV.txt" STUB_SYSROOT="$work/sysroot" "$@" \
    "$shell" "$work/scripts/forge-test-host.sh" >"$work/host.out" 2>"$work/host.err" || code=$?
  echo "exit=$code"
}
host_dir="$work/target/forge-host"
host_marker() {
  if [ -f "$host_dir/framebind-forge-flags" ]; then command cat "$host_dir/framebind-forge-flags"; else echo none; fi
}
# The forge command gets no FORGE_* variable of the caller's but FORGE_HOME and FORGE_OPT_DISABLE,
# beside the ones the script sets. This bin/forge writes the names it gets, never the values.
# shellcheck disable=SC2016 # the stub's own variables
printf '#!/bin/bash\ncompgen -e | grep "^FORGE_" >"$STUB_KNOBS"\n' >"$home/bin/forge"
rm -rf "$work/target"
host_run STUB_KNOBS="$work/knobs" FORGE_NO_FAST_O0=1 FORGE_OPT=0 FORGE_LTO=1 FORGE_OPT_DISABLE=dse >/dev/null
check "host: the forge command's FORGE_ names" "$(tr '\n' ' ' <"$work/knobs")" \
  "FORGE_HOME FORGE_NO_LLVM_FALLBACK FORGE_OFFLINE FORGE_OPT_DISABLE "
make_install "$home"
zeros="$(printf '0%.0s' $(seq 64))"
rm -rf "$work/target"
check "host: a fresh run passes" "$(host_run)" "exit=0"
check "host: the marker holds the flags and the pin's plugin hash" "$(host_marker)" \
  "FORGE_OPT_DISABLE=heap2stack plugin_sha256=$plugin_sha"
check "host: the pin step runs first" "$(grep -m1 '^== step' "$work/host.out")" "== step pin: scripts/forge-pin.sh check"
# Refused with one line, before any test step, the marker kept: another plugin hash, a marker
# with no hash (written before the hash was recorded), other flags.
host_refused() {
  local name="$1" marker="$2" want="$3"
  mkdir -p "$host_dir"
  printf '%s\n' "$marker" >"$host_dir/framebind-forge-flags"
  check "host: $name: exit 2" "$(host_run)" "exit=2"
  check "host: $name: one line" "$(command cat "$work/host.err")" "forge-test-host: $want"
  check "host: $name: no test step" "$(grep -c '^== step heap-guard' "$work/host.out")" 0
  check "host: $name: the marker kept" "$(host_marker)" "$marker"
}
host_refused "another plugin" "FORGE_OPT_DISABLE=heap2stack plugin_sha256=$zeros" \
  "target/forge-host was built with another forge plugin: delete it, run again"
host_refused "a marker with no plugin hash" "FORGE_OPT_DISABLE=heap2stack" \
  "target/forge-host was built with another forge plugin: delete it, run again"
host_refused "other flags" "FORGE_OPT_DISABLE=dse,heap2stack plugin_sha256=$plugin_sha" \
  "target/forge-host was built with other flags than FORGE_OPT_DISABLE=heap2stack: delete it, run again"
# On Linux, in the container, framebind/target is the Mac's: the run has its own folder, and no
# step for the Metal tests, which exist on Apple targets only.
rm -rf "$work/target"
cp "$work/scripts/forge/pin.txt" "$linux_pin"
check "host: a Linux run passes" "$(host_run STUB_UNAME="Linux aarch64")" "exit=0"
check "host: a Linux run has its own folder" "$(ls "$work/target")" container
check "host: a Linux run keeps its marker there" "$(ls "$work/target/container/forge-host" 2>/dev/null)" framebind-forge-flags
check "host: a Linux run has no Metal step" "$(grep -c '^== step metal-bound: forge_test' "$work/host.out")" 0
check "host: a Mac run has the Metal step" "$(host_run) $(grep -c '^== step metal-bound: forge_test' "$work/host.out")" "exit=0 1"
# GNU mktemp refuses a name without X's, which macOS's -t takes.
# shellcheck disable=SC2016 # the script's own text
check "host: mktemp gets a template both systems take" "$(grep -c 'mktemp "${TMPDIR:-/tmp}/forge-test-host.XXXXXX"' "$here/forge-test-host.sh")" 1
# A failing check stops the run before the marker is written.
rm -rf "$work/target"
printf 'x' >>"$home/$plugin_rel"
check "host: a failing check stops the run" "$(host_run)" "exit=2"
check "host: a failing check writes no marker" "$(host_marker)" none
make_install "$home"
# An inherited __FORGE_ name bash cannot unset stops the run with one fixed line.
check "host: an invalid __FORGE_ name stops the run" "$(host_run '__FORGE_A.B=secret-value')" "exit=2"
check "host: an invalid __FORGE_ name: one fixed line" "$(command cat "$work/host.err")" \
  "forge-test-host: an inherited variable whose name starts with __FORGE_ cannot be unset: remove it"
check "host: an invalid FORGE_ name stops the run" "$(host_run 'FORGE_A.B=secret-value')" "exit=2"
check "host: an invalid FORGE_ name: one fixed line" "$(command cat "$work/host.err")" \
  "forge-test-host: an inherited variable whose name starts with FORGE_ cannot be unset: remove it"
rm -rf "$work/target"

# Bad arguments.
out="$(pin)"
check "no command exits 64" "$(printf '%s\n' "$out" | tail -1)" "exit=64"
out="$(pin verify)"
check "an unknown command exits 64" "$(printf '%s\n' "$out" | tail -1)" "exit=64"

echo "$cases cases"
if [ "$failed" -ne 0 ]; then
  echo "forge-pin-test: FAILED"
  exit 1
fi
echo "forge-pin-test: all passed"
