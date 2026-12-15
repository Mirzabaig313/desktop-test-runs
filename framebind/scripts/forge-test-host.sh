#!/usr/bin/env bash
# The forge confidence run on the host (plan docs/plans/2026-12-14-forge-codegen.md, task 5):
# the workspace tests, the release-mode heap and secret tests and the Metal scene-set bound,
# compiled by forge in place of LLVM. It runs the steps in order and stops at the first failure;
# it decides nothing else. After each step it prints the exit code and every `forge: warning:`
# or `forge: error:` line the step printed.
#
#   scripts/forge-test-host.sh
#
# Run from any folder; it works in framebind/. The build goes to target/forge-host, never to
# target/'s LLVM folders. forge runs only by its absolute path in $FORGE_HOME (else ~/.forge):
# a command named forge on PATH is another program on this Mac.
#
# Every step runs with forge's heap2stack pass off: FORGE_OPT_DISABLE gets heap2stack added to
# the caller's value (forge-pin.sh, forge_opt_disable), as the wrapper of the shipped libraries
# does. target/forge-host keeps the flags marker the wrapper keeps (framebind-forge-flags); a
# folder whose marker holds other flags, or that holds files and no marker (a run made before
# the flag), stops the script before any step: delete target/forge-host and run again. The
# guard step runs first: its test fails when a build moves a boxed secret off the heap.
set -euo pipefail

framebind_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
forge_bin="${FORGE_HOME:-$HOME/.forge}/bin/forge"
cd "$framebind_dir"
# shellcheck source=forge-pin.sh
. "$framebind_dir/scripts/forge-pin.sh"

host_fail() {
  echo "forge-test-host: $1" >&2
  exit 2
}

export CARGO_TARGET_DIR=target/forge-host
export CARGO_INCREMENTAL=0
export FORGE_OFFLINE=1
export FORGE_NO_LLVM_FALLBACK=1
opt_disable="$(forge_opt_disable "${FORGE_OPT_DISABLE:-}")" ||
  host_fail "FORGE_OPT_DISABLE holds a character other than a-z, 0-9, _ and the comma"
export FORGE_OPT_DISABLE="$opt_disable"
mkdir -p "$CARGO_TARGET_DIR"
tied=0
flags="FORGE_OPT_DISABLE=$opt_disable"
forge_flags_tie "$framebind_dir/$CARGO_TARGET_DIR" "$flags" forge_folder_has_files || tied=$?
case "$tied" in
  0) ;;
  2) host_fail "$CARGO_TARGET_DIR holds a build without the flags marker: delete it, run again" ;;
  3) host_fail "the flags marker in $CARGO_TARGET_DIR cannot be written" ;;
  *) host_fail "$CARGO_TARGET_DIR was built with other flags than $flags: delete it, run again" ;;
esac

log="$(mktemp -t forge-test-host)"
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
  "$forge_bin" +1.100.1 test "$@"
}

step pin scripts/forge-pin.sh check
step heap-guard forge_test --release -p framebind-test --test boxed_secret_freed
step workspace forge_test --workspace
step render-heap forge_test --release -p framebind-render a_steady_frame_allocates_nothing
step zero-on-free forge_test --release -p framebind-host zero_on_free
# The whole package: free_spy (its lib tests), secret_order.rs, boxed_secret_freed.rs and every
# *_heap.rs pin.
step framebind-test forge_test --release -p framebind-test
step secret-collapse forge_test --release -p framebind-widgets --test secret_collapse
step metal-bound forge_test -p framebind-gallery every_frame_stays_within_the_metal_bound -- --ignored
printf '\n== every step passed\n'
