#!/usr/bin/env bash
# Checks that every crate linked into a forge library was compiled by forge (spec
# docs/specs/2026-12-14-forge-codegen.md, section 4.1, "The units log").
#
#   scripts/forge-units.sh check <log> <target> <package> <profile> [<workspace>]
#
# <workspace> is the folder of <package>'s Cargo workspace, this repository's framebind/ without it.
# <log> is $CARGO_TARGET_DIR/framebind-forge-units.log, written by forge-rustc.sh. <profile> is the
# folder cargo writes the build to (release, debug for the dev profile, android-dev); only lines of
# that target and that profile count, so the lines another profile's build wrote into the same
# target folder do not stand in for this build's units. The crates
# linked into <package>'s library for <target> come from
# `cargo tree --target <target> -e normal,no-proc-macro --prefix none --format "{lib} {p}"`:
# proc-macros and their host dependencies run on the build machine and are not linked. Each crate
# needs a "forge <crate> <target> <metadata> <profile>" line for each version of it that is linked
# (one -C metadata a version; a binary package, which has no {lib}, counts under its own name with
# underscores, as rustc names its crate), or an "llvm <crate> <target> <metadata> <profile> listed" line and
# an entry in llvm_units of scripts/forge/pin.txt. A forge line counts only when its sixth field,
# the FORGE_OPT_DISABLE=<value> its unit was compiled with, holds heap2stack as one of its names:
# the wrapper's flags marker refuses such a folder only when cargo compiles a unit in it, and a
# warm build of a folder from before the flag compiles none. For the same reason a forge line
# counts only when its seventh field is plugin_sha256=<plugin_sha256 of pin.txt>: cargo compiles
# no unit again when only the plugin changes, so a warm folder another plugin built (or one
# built before the field) fails here.
#
# Exit codes: 0 passed (one line: the count and the llvm_units in the library), 1 a crate is not
# covered (one line each, then what to do), 2 cargo tree failed, 64 bad arguments.
set -euo pipefail

# shellcheck source=forge-pin.sh
. "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/forge-pin.sh"

units_usage() {
  echo "usage: scripts/forge-units.sh check <log> <target> <package> <profile> [<workspace>]" >&2
  echo "  <target> is one of: $forge_triples" >&2
  exit 64
}

units_fail() {
  echo "forge-units: $1" >&2
  exit 1
}

if [ $# -lt 5 ] || [ $# -gt 6 ] || [ "$1" != check ] || [ -z "$5" ]; then
  units_usage
fi
log="$2"
target="$3"
package="$4"
profile="$5"
workspace="${6:-$forge_framebind_dir}"
is_forge_triple "$target" || units_usage
[ -f "$log" ] || units_fail "no units log at $log: build with the forge wrapper first"
[ -s "$log" ] || units_fail "the units log is empty: delete target/forge and build again"
listed="$(llvm_units)" || units_fail "scripts/forge/pin.txt has no llvm_units line"
plugin_hash="$(pin_value plugin_sha256)" ||
  units_fail "scripts/forge/pin.txt has no plugin_sha256 line"
tree_file="$(mktemp "${TMPDIR:-/tmp}/forge-units.XXXXXX")"
trap 'rm -f "$tree_file"' EXIT
if ! (cd "$workspace" && cargo tree --locked --offline --target "$target" \
  -e normal,no-proc-macro --prefix none --format '{lib} {p}' -p "$package") >"$tree_file" 2>/dev/null; then
  echo "forge-units: cargo tree failed for $package and $target" >&2
  exit 2
fi
[ -s "$tree_file" ] || units_fail "cargo tree lists no crate of $package for $target"

# One line a crate of the tree: "ok <name> <versions>", "listed <name>", "missing <name>",
# "unflagged <name>" (a forge line without heap2stack off, also beside a flagged version),
# "otherplugin <name>" (a forge line of another plugin than the pin's, or of none) or
# "short <name> <forge lines> <versions>".
verdicts="$(awk -v target="$target" -v profile="$profile" -v listed=",$listed," \
  -v plugin="plugin_sha256=$plugin_hash" '
  FNR == NR {
    flagged = $6 ~ /^FORGE_OPT_DISABLE=/ && index("," substr($6, 19) ",", ",heap2stack,")
    plugged = $7 == plugin
    ours = $1 == "forge" && $3 == target && $5 == profile
    if (ours && !flagged) unflagged[$2] = 1
    if (ours && flagged && !plugged) otherplugin[$2] = 1
    if (ours && flagged && plugged && !seen[$2 SUBSEP $4]++) forge[$2]++
    if ($1 == "llvm" && $3 == target && $5 == profile && $6 == "listed") llvm[$2] = 1
    next
  }
  {
    sub(/ \(\*\)$/, "")
    if ($0 == "" || package[$0]++) next
    name = $1
    if ($0 ~ /^ /) gsub(/-/, "_", name)
    versions[name]++
  }
  END {
    for (name in versions) {
      if (forge[name] >= versions[name]) print "ok", name, versions[name]
      else if (llvm[name] && index(listed, "," name ",")) print "listed", name
      else if (unflagged[name]) print "unflagged", name
      else if (otherplugin[name]) print "otherplugin", name
      else if (forge[name] > 0) print "short", name, forge[name], versions[name]
      else print "missing", name
    }
  }' "$log" "$tree_file" | sort -k2)"

problems=0
while read -r verdict name have want; do
  case "$verdict" in
    missing)
      echo "forge-units: $name has no forge line for $target $profile" >&2
      problems=1
      ;;
    short)
      echo "forge-units: $name has $have forge line for $target $profile, and $want versions are linked" >&2
      problems=1
      ;;
    unflagged)
      echo "forge-units: $name was compiled for $target $profile without FORGE_OPT_DISABLE=heap2stack" >&2
      problems=1
      ;;
    otherplugin)
      echo "forge-units: $name was compiled for $target $profile by another forge plugin" >&2
      problems=1
      ;;
  esac
done <<EOF
$verdicts
EOF
if [ "$problems" -ne 0 ]; then
  units_fail "a crate of $package was not compiled by forge in this log: delete target/forge and build again"
fi
on_forge="$(printf '%s\n' "$verdicts" | awk '$1 == "ok" { n += $3 } END { print n + 0 }')"
on_llvm="$(printf '%s\n' "$verdicts" | awk '$1 == "listed" { printf "%s%s", sep, $2; sep = "," }')"
echo "forge-units: $on_forge units of $package for $target $profile on forge; llvm_units: ${on_llvm:-none}"
