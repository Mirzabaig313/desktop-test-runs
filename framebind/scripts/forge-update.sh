#!/usr/bin/env bash
# One short check for a new forge release, before the pin (scripts/forge/pin.txt) moves to it
# (spec docs/specs/2026-12-14-forge-codegen.md, section 3.3). About 15 to 20 minutes on this Mac,
# with no agent, no review and no phone. It passes and prints the commands that move the pin, or it
# stops at the first failed step with one line that names the step and its log.
#
#   scripts/forge-update.sh <version>     for example 0.2.3
#
# Steps, in order:
#   signatures   downloads the Mac asset, SHA256SUMS.txt and both .sig files into a new folder; both
#                signatures verify with the pinned signer's key (forge-pin.sh check_signature), and
#                the asset's SHA-256 is its line in the signed sums
#   plugin       unpacks the asset into a temporary forge home; the plugin links the pin's
#                rustc_driver and names the pin's rustc_commit, and manifest.json names the pin's
#                rustc; writes the candidate pin.txt
#   host-tests   scripts/forge-test-host.sh with that home: the heap guard first, the workspace
#                tests and the secret-wipe tests after it
#   android      scripts/build-android.sh release with that home (it checks that every crate was
#                compiled by forge)
#   apple        scripts/build-apple.sh catalyst --check --release with that home
#   pinned-android  the same Android build with the pinned forge, for the size and time comparison
#                   only: a failure there is told in the table and fails nothing
# The host tests and the builds run from a copy of the repository's HEAD (git archive) whose
# scripts/forge/pin.txt is the candidate, so their pin checks and their target folders are the new
# version's own; uncommitted changes are not in the copy. Nothing is run from the download, and
# nothing changes in the repository or in ~/.forge: the commands it prints do that.
#
# Exit codes: 0 passed, 1 a step failed, 2 the check cannot start, 64 bad arguments. The temporary
# folder keeps the logs and the candidate pin.txt; the trees and the temporary home are deleted.
set -euo pipefail

update_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=forge-pin.sh
. "$update_dir/forge-pin.sh"

# Free disk the check needs to start, and the least it may fall to before a step (the maintainer's
# stop line for a build).
start_free_gb=15
step_free_gb=4

update_usage() {
  echo "usage: scripts/forge-update.sh <version>   (for example 0.2.3)" >&2
  exit 64
}

update_refuse() {
  echo "forge-update: $1" >&2
  exit 2
}

[ $# -eq 1 ] || update_usage
version="$1"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || update_usage
pinned="$(pin_required version)"
[ "$version" != "$pinned" ] || update_refuse "$version is already the pin"
[ "$forge_machine" = "Darwin arm64" ] || update_refuse "this check needs a Mac with Apple silicon: the pin's Mac asset is the one it tests"
asset="forge-v$version-aarch64-apple-darwin.tar.gz"
real_home="$(forge_home)"

# Prints the free disk in whole GB of the folder $1 is in.
free_gb() { df -Pk "$1" | awk 'NR == 2 { printf "%d", $4 / 1048576 }'; }

free="$(free_gb "${TMPDIR:-/tmp}")"
[ "$free" -ge "$start_free_gb" ] || update_refuse "needs $start_free_gb GB of free disk, found $free GB"

work="$(mktemp -d "${TMPDIR:-/tmp}/forge-update.XXXXXX")"
work="$(cd "$work" && pwd -P)"
logs="$work/logs"
mkdir "$logs"
clean_up() {
  chmod -R u+w "$work" 2>/dev/null || true
  rm -rf "${work:?}/download" "${work:?}/release" "${work:?}/home" "${work:?}/tree-new" "${work:?}/tree-old"
}
trap clean_up EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# Stops the whole check on a failed step $1 with one line: the step, the last line of its log and
# the log.
step_failed() {
  local reason
  reason="$(tail -1 "$logs/$1.log" 2>/dev/null | cut -c1-200)" || reason=""
  echo "forge-update: step $1 failed (${reason:-no output}), log: $logs/$1.log" >&2
  exit 1
}

# Runs step $1 (a function or a command, given as the rest of the arguments) with its output in
# its log, in a subshell where errexit holds, and sets last_status and last_seconds.
run_cmd() {
  local name="$1" start="$SECONDS"
  shift
  echo "forge-update: $name"
  set +e
  ( set -e; "$@" ) >"$logs/$name.log" 2>&1
  last_status=$?
  set -e
  last_seconds=$((SECONDS - start))
}

run_step() {
  run_cmd "$@"
  [ "$last_status" -eq 0 ] || step_failed "$1"
}

# Stops with step $1 failed when less than step_free_gb of disk is free.
need_disk() {
  local free
  free="$(free_gb "$work")"
  if [ "$free" -lt "$step_free_gb" ]; then
    echo "only $free GB of free disk, $step_free_gb GB is the least" >"$logs/$1.log"
    step_failed "$1"
  fi
}

# Step signatures: the signed sums and the signed asset, and the asset against the sums.
verify_release() {
  local dir="$work/download" signed
  mkdir "$dir"
  download_version "$version" SHA256SUMS.txt "$dir"
  download_version "$version" SHA256SUMS.txt.sig "$dir"
  check_signature "$dir" SHA256SUMS.txt
  signed="$(awk -v a="$asset" '$2 == a || $2 == "*" a { print $1; exit }' "$dir/SHA256SUMS.txt")"
  [ -n "$signed" ] || pin_fail "SHA256SUMS.txt has no line for $asset"
  download_version "$version" "$asset" "$dir"
  download_version "$version" "$asset.sig" "$dir"
  check_signature "$dir" "$asset"
  [ "$(sha256_of "$dir/$asset")" = "$signed" ] ||
    pin_fail "the asset's SHA-256 is not its line in the signed SHA256SUMS.txt"
}

# Writes the pin of the pinned release with the six values of the new one to $work/pin.txt, and
# checks that each of the six lines is there.
write_candidate_pin() {
  local key
  awk -v version="$version" -v commit="$1" -v asset="$asset" -v asset_sha256="$2" \
    -v sums_sha256="$3" -v plugin_sha256="$4" '
    BEGIN {
      FS = "="
      new["version"] = version; new["commit"] = commit; new["asset"] = asset
      new["asset_sha256"] = asset_sha256; new["sums_sha256"] = sums_sha256
      new["plugin_sha256"] = plugin_sha256
    }
    /^#/ { print; next }
    $1 in new { print $1 "=" new[$1]; next }
    { print }' "$forge_pin_file" >"$work/pin.txt"
  for key in version commit asset asset_sha256 sums_sha256 plugin_sha256; do
    pin_value_in "$work/pin.txt" "$key" >/dev/null || pin_fail "the pin has no $key line to move"
  done
}

# The plugin was built for the pinned rustc: manifest.json's toolchain, the driver it links and the
# short commit its rustc line names (the full commit is not in the file).
check_plugin_rustc() {
  local plugin="$1" manifest="$2" toolchain commit
  toolchain="$(json_string rustc_toolchain "$manifest")"
  [ "$toolchain" = "$(pin_required rustc)" ] ||
    pin_fail "the plugin was built for another rustc: manifest.json says ${toolchain:-nothing}, the pin says $(pin_required rustc)"
  commit="$(pin_required rustc_commit)"
  LC_ALL=C grep -aqF "$(pin_required rustc_driver)" "$plugin" ||
    pin_fail "the plugin was built for another rustc: it does not link the pin's rustc_driver"
  LC_ALL=C grep -aqF "(${commit:0:9} " "$plugin" ||
    pin_fail "the plugin was built for another rustc: it does not name the pin's rustc_commit"
}

# Step plugin: unpack, check, write the candidate pin and the temporary forge home.
unpack_release() {
  local rel="$work/release" root plugin manifest got commit
  mkdir "$rel"
  tar -xzf "$work/download/$asset" -C "$rel" 2>/dev/null || pin_fail "the asset does not extract"
  root="$(release_root "$rel")"
  plugin="$(pin_required plugin)"
  if [ ! -f "$root/$plugin" ] || [ -L "$root/$plugin" ]; then
    pin_fail "the release has no plugin at the pin's plugin path"
  fi
  manifest="$root/manifest.json"
  got="$(json_string version "$manifest")"
  [ "$got" = "v$version" ] || [ "$got" = "$version" ] || pin_fail "manifest.json's version is not $version"
  commit="$(json_string git_sha "$manifest")"
  [[ "$commit" =~ ^[0-9a-f]{40}$ ]] || pin_fail "manifest.json's git_sha is not 40 hexadecimal digits"
  check_plugin_rustc "$root/$plugin" "$manifest"
  write_candidate_pin "$commit" "$(sha256_of "$work/download/$asset")" \
    "$(sha256_of "$work/download/SHA256SUMS.txt")" "$(sha256_of "$root/$plugin")"
  install_release "$root" "$work/home"
  check_plugin_path "$work/home/$plugin"
}

# Step tree: a copy of HEAD in folder $1 with pin file $2 as its pin.txt, as the host tests and the
# builds find it from their own scripts. The Android SDK's local.properties is not tracked.
make_tree() {
  local top
  top="$(git -C "$forge_framebind_dir" rev-parse --show-toplevel)"
  mkdir "$1"
  git -C "$top" archive HEAD framebind website/public/pdf-fonts website/src/shared/lib/crypto/__tests__ |
    tar -x -C "$1"
  if [ -f "$forge_framebind_dir/android/local.properties" ]; then
    cp "$forge_framebind_dir/android/local.properties" "$1/framebind/android/local.properties"
  fi
  cp "$2" "$1/framebind/scripts/forge/pin.txt"
}

make_trees() {
  make_tree "$work/tree-new" "$work/pin.txt"
  make_tree "$work/tree-old" "$forge_pin_file"
}

# The host tests and the builds with forge home $1 in the tree $2.
host_tests() { FORGE_HOME="$1" "$2/framebind/scripts/forge-test-host.sh"; }
build_android() { FORGE_HOME="$1" "$2/framebind/scripts/build-android.sh" release --allow-screenshots; }
build_apple() { FORGE_HOME="$1" "$2/framebind/scripts/build-apple.sh" catalyst --check --release; }

# Prints the size in bytes of the APK that Android step $1's log names, or nothing.
apk_bytes() {
  local apk
  apk="$(sed -n 's/^APK: //p' "$logs/$1.log" | tail -1)"
  if [ -f "$apk" ]; then wc -c <"$apk" | tr -d ' '; fi
}

# Prints the table cell of an Android build: its APK size and its seconds.
android_cell() {
  printf '%s bytes, %s s' "$1" "$2"
}

# Prints the commands that move the pin to the new version, and what else the move touches.
print_moves() {
  printf '\nforge %s passed every step. Nothing was changed. To move the pin to it:\n' "$version"
  printf '  cp %q %q\n' "$work/pin.txt" "$forge_pin_file"
  printf '  mv %q %q\n' "$real_home" "$real_home-$pinned"
  printf '  %q install\n' "$update_dir/forge-pin.sh"
  printf '  sed -i %s %q %q\n' "''" "s/$(pin_required plugin_sha256)/$(pin_value_in "$work/pin.txt" plugin_sha256)/g" \
    "$update_dir/fixtures/forge-units/units-darwin.txt"
  printf 'Then run scripts/forge-pin-test.sh, forge-units-test.sh, forge-rustc-test.sh, build-android-test.sh and build-apple-test.sh.\n'
  printf 'The Linux pins (pin-linux-aarch64.txt and pin-linux-x86_64.txt) are not changed: forge-pin-test.sh fails until their asset names\n'
  printf 'say %s, and their plugin_sha256 and rustc_driver come from a Linux machine. The signed hashes of their assets:\n' "$version"
  awk -v v="$version" '$2 ~ "^forge-v" v "-.*-unknown-linux-gnu[.]tar[.]gz$" { print "  asset=" $2 " asset_sha256=" $1 }' \
    "$work/download/SHA256SUMS.txt"
}

started="$SECONDS"
run_step signatures verify_release
secs_signatures="$last_seconds"
run_step plugin unpack_release
secs_plugin="$last_seconds"
run_step tree make_trees
need_disk host-tests
run_step host-tests host_tests "$work/home" "$work/tree-new"
secs_host="$last_seconds"
need_disk android
run_step android build_android "$work/home" "$work/tree-new"
secs_android="$last_seconds"
bytes_android="$(apk_bytes android)"
if [ -z "$bytes_android" ]; then
  echo "the build printed no APK line that names a file" >>"$logs/android.log"
  step_failed android
fi
need_disk apple
run_step apple build_apple "$work/home" "$work/tree-new"
secs_apple="$last_seconds"
need_disk pinned-android
cell_pinned="failed, log: $logs/pinned-android.log"
run_cmd pinned-android build_android "$real_home" "$work/tree-old"
bytes_pinned="$(apk_bytes pinned-android)"
if [ "$last_status" -eq 0 ] && [ -n "$bytes_pinned" ]; then
  cell_pinned="$(android_cell "$bytes_pinned" "$last_seconds")"
fi

printf '\n%-12s %-34s %s\n' step "$version (new)" "$pinned (pinned)"
printf '%-12s %-34s\n' signatures "pass, $secs_signatures s"
printf '%-12s %-34s\n' plugin "pass, $secs_plugin s"
printf '%-12s %-34s\n' host-tests "pass, $secs_host s"
printf '%-12s %-34s %s\n' android "pass, $(android_cell "$bytes_android" "$secs_android")" "$cell_pinned"
printf '%-12s %-34s\n' apple "pass, $secs_apple s"
printf 'total %s s; logs: %s\n' "$((SECONDS - started))" "$logs"
printf 'candidate pin: %s\n' "$work/pin.txt"
print_moves
