#!/usr/bin/env bash
# The RUSTC_WRAPPER of forge builds (spec docs/specs/2026-12-14-forge-codegen.md, section 4.1).
# Cargo runs `forge-rustc.sh <rustc> <arguments>...` for every rustc call. Every call runs
# without the inherited variables whose names start with __FORGE_ (forge's internal switches),
# and in a forge build without every FORGE_* one but FORGE_OPT_DISABLE (forge-pin.sh,
# forge_unset_knobs).
# With FRAMEBIND_FORGE_PLUGIN unset or empty, every call runs otherwise unchanged. With it set
# to the plugin's absolute path, a call runs on forge only when it compiles a target unit of a
# forge triple: its arguments hold --target with one of the triples of forge-pin.sh and
# -C metadata= (cargo passes it for each unit, a build script's probe does not), it is no
# proc-macro and no build script, and its crate is not in llvm_units of scripts/forge/pin.txt.
# Such a call gets -Zcodegen-backend=<plugin>, RUSTC_BOOTSTRAP=1 and FORGE_OPT_DISABLE with
# heap2stack added to the caller's value (forge-pin.sh, forge_opt_disable); every other call
# runs without RUSTC_BOOTSTRAP and with the caller's FORGE_OPT_DISABLE, so no build script,
# proc-macro or probe turns on unstable features.
#
# forge's heap2stack pass takes small heap blocks off the heap, out of ZeroOnFree's reach, and
# cargo rebuilds no unit for a changed environment variable that the compiler does not record,
# nor for a plugin whose bytes changed at the same path. So the first forge call writes
# $CARGO_TARGET_DIR/framebind-forge-flags, one line "FORGE_OPT_DISABLE=<value>
# plugin_sha256=<hash>", the hash being the pin's plugin_sha256 (scripts/forge/pin.txt, on Linux
# the machine's pin-linux-<machine>.txt). Before that first write the call hashes the plugin itself
# (about 0.1 s, once a folder) and stops when it is not the pin's: build-android.sh,
# build-apple.sh and build-desktop.sh run forge-pin.sh check before they set
# FRAMEBIND_FORGE_PLUGIN, and a build run by hand runs no check. Later calls read the hash from the pin. A forge call stops when
# that file holds another line: with other flags, or with the same flags and another plugin hash
# or none (a folder marked before the hash was recorded); or when it is missing and the units log
# already holds a forge line (a folder built before the flag): delete the folder and build again.
# A marker that cannot be written or read stops the call too.
#
# Each call with a forge triple and -C metadata= appends one line to
# $CARGO_TARGET_DIR/framebind-forge-units.log: "forge <crate> <target> <metadata> <profile>
# FORGE_OPT_DISABLE=<value> plugin_sha256=<hash>", or "llvm <crate> <target> <metadata>
# <profile> <reason>" with the reason proc-macro, build-script or listed. <profile> is the
# folder after <target>/ in the unit's --out-dir (cargo writes a unit to
# <target dir>/<target>/<profile>/...: release, debug for the dev profile, android-dev), or
# "unknown" when the path has no such folder.
# scripts/forge-units.sh check reads it. CARGO_TARGET_DIR must be an absolute path: cargo runs
# rustc in each crate's own folder. A forge build set up wrong exits 2 before rustc runs.
set -euo pipefail

if [ $# -eq 0 ]; then
  echo "usage: forge-rustc.sh <rustc> <arguments>..." >&2
  exit 64
fi
wrapper_fail() {
  echo "forge-rustc: $1" >&2
  exit 2
}

# shellcheck source=forge-pin.sh
. "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/forge-pin.sh"
# No call keeps an inherited forge switch (forge-pin.sh, forge_unset_internal), whatever it
# decides below.
forge_unset_internal || wrapper_fail "$(forge_unset_refusal __FORGE_)"
plugin="${FRAMEBIND_FORGE_PLUGIN:-}"
if [ -z "$plugin" ]; then
  exec "$@"
fi
forge_unset_knobs FORGE_OPT_DISABLE || wrapper_fail "$(forge_unset_refusal FORGE_)"

case "$plugin" in
  /*) ;;
  *) wrapper_fail "FRAMEBIND_FORGE_PLUGIN is not an absolute path" ;;
esac
[ -f "$plugin" ] || wrapper_fail "FRAMEBIND_FORGE_PLUGIN names no file"
target_dir="${CARGO_TARGET_DIR:-}"
case "$target_dir" in
  /*) ;;
  *) wrapper_fail "CARGO_TARGET_DIR is not set to an absolute path" ;;
esac
# The first call of a clean build, rustc -vV, comes before cargo makes the folder.
mkdir -p "$target_dir" 2>/dev/null || wrapper_fail "CARGO_TARGET_DIR cannot be made"
[ -w "$target_dir" ] || wrapper_fail "CARGO_TARGET_DIR is not writable"
units="$(llvm_units)" || wrapper_fail "scripts/forge/pin.txt has no llvm_units line"
plugin_hash="$(forge_pinned_plugin_hash)" ||
  wrapper_fail "scripts/forge/pin.txt has no plugin_sha256 of 64 lowercase hexadecimal digits"
opt_disable="$(forge_opt_disable "${FORGE_OPT_DISABLE:-}")" ||
  wrapper_fail "FORGE_OPT_DISABLE holds a character other than a-z, 0-9, _ and the comma"

rustc="$1"
shift
target=""
metadata=""
crate=""
crate_types=""
out_dir=""
prev=""
for arg in "$@"; do
  case "$prev" in
    --target) target="$arg" ;;
    --crate-name) crate="$arg" ;;
    --crate-type) crate_types="$crate_types,$arg" ;;
    --out-dir) out_dir="$arg" ;;
    -C) case "$arg" in metadata=*) metadata="${arg#metadata=}" ;; esac ;;
  esac
  case "$arg" in
    --target=*) target="${arg#--target=}" ;;
    --crate-name=*) crate="${arg#--crate-name=}" ;;
    --crate-type=*) crate_types="$crate_types,${arg#--crate-type=}" ;;
    --out-dir=*) out_dir="${arg#--out-dir=}" ;;
    -Cmetadata=*) metadata="${arg#-Cmetadata=}" ;;
  esac
  prev="$arg"
done

if ! is_forge_triple "$target" || [ -z "$metadata" ]; then
  unset RUSTC_BOOTSTRAP
  exec "$rustc" "$@"
fi

crate="${crate:-unnamed}"
profile=unknown
case "$out_dir" in
  */"$target"/?*)
    profile="${out_dir##*/"$target"/}"
    profile="${profile%%/*}"
    ;;
esac
reason=""
case ",$crate_types," in
  *,proc-macro,*) reason=proc-macro ;;
esac
case "$crate" in
  build_script_*) reason="${reason:-build-script}" ;;
esac
if [ -z "$reason" ]; then
  case ",$units," in
    *",$crate,"*) reason=listed ;;
  esac
fi
log="$target_dir/framebind-forge-units.log"
# One printf of one short line: an append that parallel rustc calls do not interleave.
if [ -n "$reason" ]; then
  printf '%s\n' "llvm $crate $target $metadata $profile $reason" >>"$log"
  unset RUSTC_BOOTSTRAP
  exec "$rustc" "$@"
fi
# Succeeds when target folder $1's units log holds a forge line.
units_log_has_forge() {
  [ -f "$1/framebind-forge-units.log" ] && grep -q '^forge ' "$1/framebind-forge-units.log"
}

flags="FORGE_OPT_DISABLE=$opt_disable plugin_sha256=$plugin_hash"
# A folder about to be marked is marked only for the plugin the pin names.
if [ "$(forge_flags_state "$target_dir" "$flags")" = none ] &&
  ! units_log_has_forge "$target_dir" && [ "$(sha256_of "$plugin")" != "$plugin_hash" ]; then
  wrapper_fail "FRAMEBIND_FORGE_PLUGIN is not the plugin pin.txt names (its SHA-256 differs)"
fi
tied=0
forge_flags_tie "$target_dir" "$flags" units_log_has_forge || tied=$?
case "$tied" in
  0) ;;
  2) wrapper_fail "CARGO_TARGET_DIR holds forge units and no flags marker: delete it, build again" ;;
  3) wrapper_fail "the flags marker in CARGO_TARGET_DIR cannot be written" ;;
  4) wrapper_fail "the flags marker in CARGO_TARGET_DIR cannot be read" ;;
  *)
    if [ "$(forge_marker_difference "$target_dir" "$opt_disable")" = plugin ]; then
      wrapper_fail "CARGO_TARGET_DIR was built with another forge plugin: delete it, build again"
    fi
    other="other flags than FORGE_OPT_DISABLE=$opt_disable"
    wrapper_fail "CARGO_TARGET_DIR was built with $other: delete it, build again"
    ;;
esac
printf '%s\n' "forge $crate $target $metadata $profile $flags" >>"$log"
FORGE_OPT_DISABLE="$opt_disable" RUSTC_BOOTSTRAP=1 exec "$rustc" "$@" "-Zcodegen-backend=$plugin"
