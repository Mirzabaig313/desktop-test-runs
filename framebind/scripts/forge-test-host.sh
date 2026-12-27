#!/usr/bin/env bash
# The forge confidence run on the host (plan docs/plans/2026-12-14-forge-codegen.md, task 5):
# the workspace tests, the release-mode heap and secret tests and the Metal scene-set bound,
# compiled by forge in place of LLVM. It runs the steps in order and stops at the first failure;
# it decides nothing else. After each step it prints the exit code and every `forge: warning:`
# or `forge: error:` line the step printed.
#
#   scripts/forge-test-host.sh
#
# Run from any folder; it works in the repository's root. The build goes to target/forge-host, never to
# target/'s LLVM folders. On Linux it goes to target/container/forge-host, since target/
# in the container is the Mac's, and the Metal step is left out: its test exists on Apple targets. forge runs only by its absolute path in $FORGE_HOME (else ~/.forge):
# a command named forge on PATH is another program on this Mac.
#
# Every step runs with forge's heap2stack pass off: FORGE_OPT_DISABLE gets heap2stack added to
# the caller's value (forge-pin.sh, forge_opt_disable), as the wrapper of the shipped libraries
# does. target/forge-host keeps the flags marker the wrapper keeps (framebind-forge-flags), with
# the pin's plugin_sha256 beside the flags. The pin step (forge-pin.sh check, which proves the
# plugin in $FORGE_HOME has that hash) runs before the marker is read or written. A folder whose
# marker holds other flags, another plugin hash or none (a run made before the hash was
# recorded), or that holds files and no marker (a run made before the flag), stops the script
# before any test step: delete target/forge-host and run again. The guard step runs first after
# the pin step: its test fails when a build moves a boxed secret off the heap.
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
# The forge command sets its own internal switches for the rustc it starts; it gets none from
# the caller's shell (forge_unset_internal), and no FORGE_* setting but the forge home and the
# passes to skip, both read by this script (forge_unset_knobs).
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

# Runs one step: prints its name and command, runs it, then its exit code and forge's lines.
# Exits with the step's code when it fails.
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
# The whole package: free_spy (its lib tests), secret_order.rs, boxed_secret_freed.rs and every
# *_heap.rs pin.
step framebind-test forge_test --release -p framebind-test
step secret-collapse forge_test --release -p framebind-widgets --test secret_collapse
case "$forge_machine" in
  "Linux "*) ;;
  *) step metal-bound forge_test -p framebind-gallery every_frame_stays_within_the_metal_bound -- --ignored ;;
esac
printf '\n== every step passed\n'
