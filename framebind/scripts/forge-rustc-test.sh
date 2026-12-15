#!/usr/bin/env bash
# Tests forge-rustc.sh, the RUSTC_WRAPPER of forge builds, on the rustc calls cargo 1.100.1 made
# for the gallery's Android and Catalyst libraries (scripts/fixtures/forge-rustc/, one argument a
# line; the handmade-* files are written by hand from those). A stub rustc prints RUSTC_BOOTSTRAP
# and its arguments, one a line, so each case compares what rustc would get. The wrapper and
# forge-pin.sh are copied into a temporary scripts/ folder with a pin.txt of the case, since the
# wrapper reads llvm_units only from the pin beside it. Needs no device, no build and no forge.
# Usage: scripts/forge-rustc-test.sh (exits non-zero when a case fails)
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fixtures="$here/fixtures/forge-rustc"
# The system bash on macOS is 3.2, the oldest the scripts have to run under.
shell=/bin/bash
if [ ! -x "$shell" ]; then shell=bash; fi
work="$(mktemp -d "${TMPDIR:-/tmp}/forge-rustc-test.XXXXXX")"
trap 'chmod -R u+w "$work" 2>/dev/null; rm -rf "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
failed=0
cases=0

# Two copies of the scripts: "plain" with the repository's pin, "listed" with framebind_core in
# llvm_units.
for layout in plain listed; do
  mkdir -p "$work/$layout/scripts/forge"
  cp "$here/forge-rustc.sh" "$here/forge-pin.sh" "$work/$layout/scripts/"
  cp "$here/forge/pin.txt" "$work/$layout/scripts/forge/pin.txt"
done
sed 's/^llvm_units=.*/llvm_units=zerocopy, framebind_core/' "$here/forge/pin.txt" \
  >"$work/listed/scripts/forge/pin.txt"

mkdir -p "$work/bin" "$work/plugin" "$work/target"
plugin="$work/plugin/librustc_codegen_forge.dylib"
printf 'stand-in plugin\n' >"$plugin"
ran="$work/rustc-ran"
cat >"$work/bin/rustc" <<'STUB'
#!/usr/bin/env bash
set -eu
printf 'FORGE_OPT_DISABLE=%s\n' "${FORGE_OPT_DISABLE-<unset>}" >"$STUB_RAN"
echo "RUSTC_BOOTSTRAP=${RUSTC_BOOTSTRAP-<unset>}"
for a in "$@"; do printf '%s\n' "$a"; done
STUB
chmod +x "$work/bin/rustc"
log="$work/target/framebind-forge-units.log"

check() {
  cases=$((cases + 1))
  if [ "$2" = "$3" ]; then
    echo "ok   $1"
  else
    echo "FAIL $1: got '$2', want '$3'"
    failed=1
  fi
}

# The fixture's arguments, one a line.
fixture_lines() { cat "$fixtures/$1.args"; }

# Value of argument "-C metadata=" (or "-Cmetadata=") in fixture $1.
fixture_metadata() {
  awk '/^-Cmetadata=/ { sub(/^-Cmetadata=/, ""); print; exit }
       prev == "-C" && /^metadata=/ { sub(/^metadata=/, ""); print; exit }
       { prev = $0 }' "$fixtures/$1.args"
}

# Runs the wrapper of layout $1 on the stub rustc with the arguments of fixture $2 (or of the file
# at absolute path $2), the environment being the rest of the arguments (NAME=value). Prints the
# stub's output and then "exit=<code>".
run_wrapper() {
  local layout="$1" fixture="$2"
  shift 2
  local args=() a code=0
  local file="$fixtures/$fixture.args"
  case "$fixture" in /*) file="$fixture" ;; esac
  while IFS= read -r a; do args+=("$a"); done <"$file"
  rm -f "$ran"
  # From $work, where plugin/librustc_codegen_forge.dylib names the stand-in plugin.
  (cd "$work" && env -u FRAMEBIND_FORGE_PLUGIN -u RUSTC_BOOTSTRAP -u CARGO_TARGET_DIR -u FORGE_OPT_DISABLE \
    STUB_RAN="$ran" "$@" \
    "$shell" "$work/$layout/scripts/forge-rustc.sh" "$work/bin/rustc" "${args[@]}") \
    2>"$work/stderr" || code=$?
  echo "exit=$code"
}

forge_env=(FRAMEBIND_FORGE_PLUGIN="$plugin" CARGO_TARGET_DIR="$work/target")

# Every recorded call, with FRAMEBIND_FORGE_PLUGIN unset, reaches rustc unchanged, with no
# RUSTC_BOOTSTRAP, and writes no log.
all_fixtures="version print-host print-target probe-proc-macro2 probe-thiserror build-script
  proc-macro host-lib unit-lib-android unit-cdylib-android unit-lib-macabi unit-staticlib-macabi
  handmade-unit-x86_64-android handmade-unit-x86_64-ios handmade-equals-forms
  handmade-proc-macro-target handmade-build-script-target"
for f in $all_fixtures; do
  rm -f "$log"
  out="$(run_wrapper plain "$f" CARGO_TARGET_DIR="$work/target")"
  check "off: $f reaches rustc unchanged" "$out" "$(printf 'RUSTC_BOOTSTRAP=<unset>\n%s\nexit=0' "$(fixture_lines "$f")")"
  check "off: $f writes no log" "$([ -e "$log" ] && echo log || echo none)" none
done

# With the plugin set, the target units of the four forge triples gain the backend and
# RUSTC_BOOTSTRAP=1, and each logs one forge line.
for f in unit-lib-android unit-cdylib-android unit-lib-macabi unit-staticlib-macabi handmade-equals-forms; do
  rm -f "$log"
  out="$(run_wrapper plain "$f" "${forge_env[@]}")"
  check "on: $f runs on forge" "$out" "$(printf 'RUSTC_BOOTSTRAP=1\n%s\n-Zcodegen-backend=%s\nexit=0' "$(fixture_lines "$f")" "$plugin")"
done
rm -f "$log"
run_wrapper plain unit-lib-android "${forge_env[@]}" >/dev/null
run_wrapper plain unit-staticlib-macabi "${forge_env[@]}" >/dev/null
run_wrapper plain handmade-equals-forms "${forge_env[@]}" >/dev/null
check "on: each forge unit logs one forge line, with its profile and flags" "$(cat "$log")" "$(printf 'forge framebind_core aarch64-linux-android %s debug FORGE_OPT_DISABLE=heap2stack\nforge framebind_gallery_apple aarch64-apple-ios-macabi %s debug FORGE_OPT_DISABLE=heap2stack\nforge equals_forms aarch64-apple-ios-sim %s release FORGE_OPT_DISABLE=heap2stack' \
  "$(fixture_metadata unit-lib-android)" "$(fixture_metadata unit-staticlib-macabi)" "$(fixture_metadata handmade-equals-forms)")"

# Every other call passes through unchanged, and an inherited RUSTC_BOOTSTRAP does not reach it.
for f in version print-host print-target probe-proc-macro2 probe-thiserror build-script proc-macro \
  host-lib handmade-unit-x86_64-android handmade-unit-x86_64-ios handmade-proc-macro-target \
  handmade-build-script-target; do
  out="$(run_wrapper plain "$f" "${forge_env[@]}" RUSTC_BOOTSTRAP=1)"
  check "on: $f stays on LLVM without RUSTC_BOOTSTRAP" "$out" "$(printf 'RUSTC_BOOTSTRAP=<unset>\n%s\nexit=0' "$(fixture_lines "$f")")"
done

# Only a call with a forge triple and -C metadata= is logged: the probes, the print calls, the
# host units and the x86_64 units write nothing.
for f in version print-host print-target probe-proc-macro2 probe-thiserror build-script proc-macro \
  host-lib handmade-unit-x86_64-android handmade-unit-x86_64-ios; do
  rm -f "$log"
  run_wrapper plain "$f" "${forge_env[@]}" >/dev/null
  check "on: $f writes no log" "$([ -e "$log" ] && echo log || echo none)" none
done

# A proc-macro or a build script given a forge triple stays on LLVM and logs why.
rm -f "$log"
run_wrapper plain handmade-proc-macro-target "${forge_env[@]}" >/dev/null
run_wrapper plain handmade-build-script-target "${forge_env[@]}" >/dev/null
check "on: proc-macro and build script on a forge triple log llvm" "$(cat "$log")" "$(printf 'llvm target_macro aarch64-linux-android %s debug proc-macro\nllvm build_script_build aarch64-apple-ios %s debug build-script' \
  "$(fixture_metadata handmade-proc-macro-target)" "$(fixture_metadata handmade-build-script-target)")"

# The profile is the folder after <target>/ in --out-dir (both argument forms), the last such
# folder when the target folder's own path holds the triple, and "unknown" without one.
for case in "android-dev|--out-dir|/t/aarch64-linux-android/android-dev/build/p/1/out" \
  "release|--out-dir=/t/aarch64-linux-android/release/deps|" \
  "release|--out-dir|/x/aarch64-linux-android/t/aarch64-linux-android/release/build/p/1/out" \
  "unknown|--out-dir|/t/release/deps" "unknown||"; do
  want="${case%%|*}"
  rest="${case#*|}"
  first="${rest%%|*}"
  second="${rest#*|}"
  {
    printf '%s\n' --crate-name p --crate-type lib -C metadata=00 --target aarch64-linux-android
    [ -z "$first" ] || printf '%s\n' "$first"
    [ -z "$second" ] || printf '%s\n' "$second"
  } >"$work/profile.args"
  rm -f "$log"
  run_wrapper plain "$work/profile.args" "${forge_env[@]}" >/dev/null
  check "on: profile $want from '$first $second'" "$(awk '{ print $5 }' "$log")" "$want"
done

# A crate in llvm_units passes through unchanged and logs "llvm ... listed"; the other units of
# that pin still run on forge.
rm -f "$log"
out="$(run_wrapper listed unit-lib-android "${forge_env[@]}")"
check "listed: framebind_core reaches rustc unchanged" "$out" "$(printf 'RUSTC_BOOTSTRAP=<unset>\n%s\nexit=0' "$(fixture_lines unit-lib-android)")"
check "listed: framebind_core logs llvm listed" "$(cat "$log")" "llvm framebind_core aarch64-linux-android $(fixture_metadata unit-lib-android) debug listed"
out="$(run_wrapper listed unit-cdylib-android "${forge_env[@]}")"
check "listed: an unlisted crate still runs on forge" "$(printf '%s\n' "$out" | head -1)" "RUSTC_BOOTSTRAP=1"

# "zero" for an exit line "exit=0", else "nonzero".
exit_kind() {
  if [ "$1" = exit=0 ]; then echo zero; else echo nonzero; fi
}

# The FORGE_OPT_DISABLE the stub rustc ran with, or "none" when it did not run.
opt_seen() {
  if [ -e "$ran" ]; then cat "$ran"; else echo none; fi
}

# The flags marker of target folder $1, or "none".
marker_of() {
  if [ -f "$1/framebind-forge-flags" ]; then cat "$1/framebind-forge-flags"; else echo none; fi
}

# Every call that runs on forge gets FORGE_OPT_DISABLE with heap2stack in it; no other call
# gets it.
for f in unit-lib-android unit-cdylib-android unit-staticlib-macabi handmade-equals-forms; do
  run_wrapper plain "$f" "${forge_env[@]}" >/dev/null
  check "flags: $f runs with heap2stack off" "$(opt_seen)" FORGE_OPT_DISABLE=heap2stack
done
for f in version print-target probe-thiserror build-script proc-macro host-lib \
  handmade-unit-x86_64-android handmade-proc-macro-target; do
  run_wrapper plain "$f" "${forge_env[@]}" >/dev/null
  check "flags: $f on LLVM gets no FORGE_OPT_DISABLE" "$(opt_seen)" FORGE_OPT_DISABLE='<unset>'
done
run_wrapper listed unit-lib-android "${forge_env[@]}" >/dev/null
check "flags: a listed crate on LLVM gets no FORGE_OPT_DISABLE" "$(opt_seen)" FORGE_OPT_DISABLE='<unset>'

# A caller's own FORGE_OPT_DISABLE is kept and heap2stack added to it, once; an LLVM call
# gets the caller's value unchanged. Each value has its own target folder, as its marker
# differs.
for case in "licm,dse|licm,dse,heap2stack" "dse,heap2stack|dse,heap2stack" \
  "heap2stack,dse|heap2stack,dse" "heap2stackx|heap2stackx,heap2stack" "dse,|dse,heap2stack"; do
  given="${case%%|*}"
  want="${case#*|}"
  dir="$work/caller-$cases"
  run_wrapper plain unit-lib-android FRAMEBIND_FORGE_PLUGIN="$plugin" CARGO_TARGET_DIR="$dir" \
    FORGE_OPT_DISABLE="$given" >/dev/null
  check "flags: caller's '$given' on forge becomes '$want'" "$(opt_seen)" "FORGE_OPT_DISABLE=$want"
  check "flags: caller's '$given' is the marker's" "$(marker_of "$dir")" "FORGE_OPT_DISABLE=$want"
  run_wrapper plain host-lib FRAMEBIND_FORGE_PLUGIN="$plugin" CARGO_TARGET_DIR="$dir" \
    FORGE_OPT_DISABLE="$given" >/dev/null
  check "flags: caller's '$given' on LLVM stays '$given'" "$(opt_seen)" "FORGE_OPT_DISABLE=$given"
done

# With the plugin unset, a caller's value reaches rustc unchanged and no marker is written.
run_wrapper plain unit-lib-android CARGO_TARGET_DIR="$work/off-flags" FORGE_OPT_DISABLE=dse >/dev/null
check "off: a caller's FORGE_OPT_DISABLE reaches rustc unchanged" "$(opt_seen)" FORGE_OPT_DISABLE=dse
check "off: no marker is written" "$(marker_of "$work/off-flags")" none

# The first forge call writes the marker; the calls that stay on LLVM write none.
dir="$work/marker-first"
for f in version host-lib handmade-unit-x86_64-android proc-macro; do
  run_wrapper plain "$f" FRAMEBIND_FORGE_PLUGIN="$plugin" CARGO_TARGET_DIR="$dir" >/dev/null
done
check "marker: LLVM calls write no marker" "$(marker_of "$dir")" none
out="$(run_wrapper plain unit-lib-android FRAMEBIND_FORGE_PLUGIN="$plugin" CARGO_TARGET_DIR="$dir")"
check "marker: the first forge call runs" "$(printf '%s\n' "$out" | tail -1)" exit=0
check "marker: the first forge call writes it" "$(marker_of "$dir")" FORGE_OPT_DISABLE=heap2stack
out="$(run_wrapper plain unit-cdylib-android FRAMEBIND_FORGE_PLUGIN="$plugin" CARGO_TARGET_DIR="$dir")"
check "marker: a later forge call with the same flags runs" "$(printf '%s\n' "$out" | tail -1)" exit=0

# A forge unit in a target folder tied to other flags, or holding forge units with no marker,
# stops before rustc runs, with one line on stderr, and the marker is left as it was.
refused_folder() {
  local name="$1" dir="$2" want_marker="$3" out
  shift 3
  out="$(run_wrapper plain unit-lib-android FRAMEBIND_FORGE_PLUGIN="$plugin" CARGO_TARGET_DIR="$dir" "$@")"
  check "refused: $name: exits non-zero" "$(exit_kind "$(printf '%s\n' "$out" | tail -1)")" nonzero
  check "refused: $name: runs no rustc" "$([ -e "$ran" ] && echo ran || echo none)" none
  check "refused: $name: prints one line" "$(wc -l <"$work/stderr" | tr -d ' ')" 1
  check "refused: $name: keeps the marker" "$(marker_of "$dir")" "$want_marker"
}
dir="$work/marker-other"
mkdir -p "$dir"
printf 'FORGE_OPT_DISABLE=dse,heap2stack\n' >"$dir/framebind-forge-flags"
refused_folder "a marker of other flags" "$dir" FORGE_OPT_DISABLE=dse,heap2stack
dir="$work/marker-none"
mkdir -p "$dir"
printf 'forge framebind_text aarch64-linux-android 0123 release\n' >"$dir/framebind-forge-units.log"
refused_folder "forge units with no marker" "$dir" none
refused_folder "forge units with no marker, a caller's value" "$dir" none FORGE_OPT_DISABLE=dse
dir="$work/marker-empty"
mkdir -p "$dir"
: >"$dir/framebind-forge-flags"
refused_folder "an empty marker" "$dir" ""
# A marker that cannot be written stops the call with its own line, not "other flags".
dir="$work/marker-unwritable"
mkdir -p "$dir/framebind-forge-flags"
out="$(run_wrapper plain unit-lib-android FRAMEBIND_FORGE_PLUGIN="$plugin" CARGO_TARGET_DIR="$dir")"
check "refused: an unwritable marker: exits non-zero" "$(exit_kind "$(printf '%s\n' "$out" | tail -1)")" nonzero
check "refused: an unwritable marker: runs no rustc" "$([ -e "$ran" ] && echo ran || echo none)" none
check "refused: an unwritable marker: says so in one line" "$(wc -l <"$work/stderr" | tr -d ' ') $(grep -c 'cannot be written' "$work/stderr")" "1 1"
# An LLVM call reads no marker: the x86_64 half of a build still runs in such a folder.
out="$(run_wrapper plain handmade-unit-x86_64-android FRAMEBIND_FORGE_PLUGIN="$plugin" CARGO_TARGET_DIR="$work/marker-other")"
check "marker: an LLVM call in a folder of other flags runs" "$(printf '%s\n' "$out" | tail -1)" exit=0
# A units log that holds only llvm lines is no forge output: the first forge call ties it.
dir="$work/marker-llvm-only"
mkdir -p "$dir"
printf 'llvm framebind_core aarch64-linux-android 0123 debug listed\n' >"$dir/framebind-forge-units.log"
out="$(run_wrapper plain unit-lib-android FRAMEBIND_FORGE_PLUGIN="$plugin" CARGO_TARGET_DIR="$dir")"
check "marker: a log of llvm lines only is tied" "$(printf '%s\n' "$out" | tail -1) $(marker_of "$dir")" "exit=0 FORGE_OPT_DISABLE=heap2stack"

# A forge build that is set up wrong stops before rustc runs, with one line on stderr, on a forge
# unit and on a call that writes no log line (rustc -vV).
refused() {
  local name="$1" f out
  shift
  for f in unit-lib-android version; do
    out="$(run_wrapper plain "$f" "$@")"
    check "refused: $name, $f: exits non-zero" "$(exit_kind "$(printf '%s\n' "$out" | tail -1)")" nonzero
    check "refused: $name, $f: runs no rustc" "$([ -e "$ran" ] && echo ran || echo none)" none
    check "refused: $name, $f: prints one line" "$(wc -l <"$work/stderr" | tr -d ' ')" 1
  done
}
refused "a relative plugin path" FRAMEBIND_FORGE_PLUGIN=plugin/librustc_codegen_forge.dylib CARGO_TARGET_DIR="$work/target"
refused "a missing plugin" FRAMEBIND_FORGE_PLUGIN="$work/plugin/none.dylib" CARGO_TARGET_DIR="$work/target"
refused "an unset CARGO_TARGET_DIR" FRAMEBIND_FORGE_PLUGIN="$plugin"
refused "a relative CARGO_TARGET_DIR" FRAMEBIND_FORGE_PLUGIN="$plugin" CARGO_TARGET_DIR=target/forge
mkdir -p "$work/locked"
chmod 555 "$work/locked"
refused "a CARGO_TARGET_DIR that is not writable" FRAMEBIND_FORGE_PLUGIN="$plugin" CARGO_TARGET_DIR="$work/locked"
refused "a CARGO_TARGET_DIR under a folder that is not writable" FRAMEBIND_FORGE_PLUGIN="$plugin" CARGO_TARGET_DIR="$work/locked/forge"
# FORGE_OPT_DISABLE goes into the units log and the marker: only pass names and commas.
refused "a FORGE_OPT_DISABLE with a space" "${forge_env[@]}" FORGE_OPT_DISABLE="dse heap2stack"
refused "a FORGE_OPT_DISABLE with a semicolon" "${forge_env[@]}" FORGE_OPT_DISABLE="dse;x"
refused "a FORGE_OPT_DISABLE in capitals" "${forge_env[@]}" FORGE_OPT_DISABLE=DSE
# The first call of a clean build, rustc -vV, comes before cargo makes the target folder.
out="$(run_wrapper plain version FRAMEBIND_FORGE_PLUGIN="$plugin" CARGO_TARGET_DIR="$work/fresh/forge")"
check "on: a missing target folder is made" "$(printf '%s\n' "$out" | tail -1) $([ -d "$work/fresh/forge" ] && echo made || echo none)" "exit=0 made"

# Called with no rustc at all.
code=0
env -u FRAMEBIND_FORGE_PLUGIN "$shell" "$work/plain/scripts/forge-rustc.sh" 2>/dev/null || code=$?
check "no arguments exits 64" "$code" 64

echo "$cases cases"
if [ "$failed" -ne 0 ]; then
  echo "forge-rustc-test: FAILED"
  exit 1
fi
echo "forge-rustc-test: all passed"
