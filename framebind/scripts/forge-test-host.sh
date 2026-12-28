#!/usr/bin/env bash
# Runs tests of the workspace on this machine with code compiled by forge: the workspace tests, the
# release-mode heap and secret tests and, on a Mac, the Metal scene-set bound. It stops at the first
# failure and prints each step's exit code and forge's warnings and errors.
#
# Usage: scripts/forge-test-host.sh
#
# Needs the pinned forge in $FORGE_HOME, else ~/.forge (forge-pin.sh install). It is called by its
# absolute path, since forge on PATH can be another program. The build goes to target/forge-host, on
# Linux to target/container/forge-host.
#
# forge's heap2stack pass is off, as in the shipped libraries (see forge-pin.sh). The target folder
# has a flags marker like the wrapper's. When the marker does not fit, delete the folder and run
# again.
set -euo pipefail

framebind_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
forge_bin="${FORGE_HOME:-$HOME/.forge}/bin/forge"
cd "$framebind_dir"

host_fail() {
  echo "forge-test-host: $1" >&2
  exit 2
}

# shellcheck source=forge-pin.sh
. "$framebind_dir/scripts/forge-pin.sh"
# The forge command sets its own switches for the rustc it starts and gets none from the caller's
# shell.
forge_unset_internal || host_fail "$(forge_unset_refusal __FORGE_)"
forge_unset_knobs FORGE_HOME FORGE_OPT_DISABLE || host_fail "$(forge_unset_refusal FORGE_)"

export CARGO_TARGET_DIR=target/forge-host
case "$forge_machine" in "Linux "*) CARGO_TARGET_DIR=target/container/forge-host ;; esac
export CARGO_INCREMENTAL=0
export FORGE_OFFLINE=1
export FORGE_NO_LLVM_FALLBACK=1
opt_disable="$(forge_opt_disable "${FORGE_OPT_DISABLE:-}")" ||
  host_fail "FORGE_OPT_DISABLE holds a character other than a-z, 0-9, _ and the comma"
export FORGE_OPT_DISABLE="$opt_disable"
plugin_hash="$(forge_pinned_plugin_hash)" ||
  host_fail "scripts/forge/pin.txt has no plugin_sha256 of 64 lowercase hexadecimal digits"

log="$(mktemp "${TMPDIR:-/tmp}/forge-test-host.XXXXXX")"
trap 'rm -f "$log"' EXIT

# Runs one step, prints its exit code and forge's lines, and exits with that code on a failure.
step() {
  local name="$1"
  shift
  printf '\n== step %s: %s\n' "$name" "$*"
  local status=0
  "$@" 2>&1 | tee "$log" || status=$?
  printf '== step %s: exit %d\n' "$name" "$status"
  grep -E 'forge: (warning|error):' "$log" | sed "s/^/== step $name: /" || true
  if [ "$status" -ne 0 ]; then
    exit "$status"
  fi
}

forge_test() {
  "$forge_bin" +1.101.0 test "$@"
}

step pin scripts/forge-pin.sh check
mkdir -p "$CARGO_TARGET_DIR"
tied=0
flags="FORGE_OPT_DISABLE=$opt_disable plugin_sha256=$plugin_hash"
forge_flags_tie "$framebind_dir/$CARGO_TARGET_DIR" "$flags" forge_folder_has_files || tied=$?
case "$tied" in
  0) ;;
  2) host_fail "$CARGO_TARGET_DIR holds a build without the flags marker: delete it, run again" ;;
  3) host_fail "the flags marker in $CARGO_TARGET_DIR cannot be written" ;;
  4) host_fail "the flags marker in $CARGO_TARGET_DIR cannot be read" ;;
  *)
    difference="$(forge_marker_difference "$framebind_dir/$CARGO_TARGET_DIR" "$opt_disable")"
    if [ "$difference" = plugin ]; then
      host_fail "$CARGO_TARGET_DIR was built with another forge plugin: delete it, run again"
    fi
    other="other flags than FORGE_OPT_DISABLE=$opt_disable"
    host_fail "$CARGO_TARGET_DIR was built with $other: delete it, run again"
    ;;
esac
step heap-guard forge_test --release -p framebind-test --test boxed_secret_freed
step workspace forge_test --workspace
step render-heap forge_test --release -p framebind-render a_steady_frame_allocates_nothing
step zero-on-free forge_test --release -p framebind-host zero_on_free
# Includes every *_heap.rs test and the tests that a boxed secret is wiped before it is freed.
step framebind-test forge_test --release -p framebind-test
step secret-collapse forge_test --release -p framebind-widgets --test secret_collapse
case "$forge_machine" in
  "Linux "*) ;;
  *) step metal-bound forge_test -p framebind-gallery every_frame_stays_within_the_metal_bound -- --ignored ;;
esac
printf '\n== every step passed\n'
