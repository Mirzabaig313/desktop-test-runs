#!/usr/bin/env bash
# The RUSTC_WRAPPER of forge builds. Cargo runs `forge-rustc.sh <rustc> <arguments>...`.
#
# FRAMEBIND_FORGE_PLUGIN is the plugin's absolute path. Without it every call goes to rustc
# unchanged, less the __FORGE_* variables. With it, a call runs on forge when it compiles a unit (it
# has -C metadata=) for a triple of forge-pin.sh, and is no proc-macro, no build script and not in
# llvm_units of scripts/forge/pin.txt. Only such a call gets -Zcodegen-backend, RUSTC_BOOTSTRAP=1
# and a FORGE_OPT_DISABLE with heap2stack (see forge-pin.sh).
#
# Two files in CARGO_TARGET_DIR, which must be an absolute path since cargo runs rustc in each
# crate's folder:
#   framebind-forge-flags      "FORGE_OPT_DISABLE=<value> plugin_sha256=<hash>". Cargo rebuilds
#                              nothing when only the flags or the plugin's bytes change, so a forge
#                              call stops when the line differs, or is missing beside forge output:
#                              delete the folder and build again.
#   framebind-forge-units.log  one line per unit of a forge triple, read by forge-units.sh:
#                              "forge <crate> <target> <metadata> <profile> <the flags line>" or
#                              "llvm <crate> <target> <metadata> <profile> <reason>", where the
#                              reason is proc-macro, build-script or listed. <profile> is the
#                              folder after <target>/ in --out-dir, or "unknown".
# Exit code: rustc's own; 2 for a forge build that is set up wrong, before rustc runs.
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
# One printf of one short line, so parallel rustc calls do not interleave.
if [ -n "$reason" ]; then
  printf '%s\n' "llvm $crate $target $metadata $profile $reason" >>"$log"
  unset RUSTC_BOOTSTRAP
  exec "$rustc" "$@"
fi
# Whether the units log of target folder $1 holds a forge line.
units_log_has_forge() {
  [ -f "$1/framebind-forge-units.log" ] && grep -q '^forge ' "$1/framebind-forge-units.log"
}

flags="FORGE_OPT_DISABLE=$opt_disable plugin_sha256=$plugin_hash"
# Hashed once, when the folder is marked: a build started by hand has not run forge-pin.sh check.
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
