#!/usr/bin/env bash
# Tests check-app-size.sh and its linker, app-size/link.sh, with stubs: a `cargo` that writes each
# library at a chosen size and its symbols as `nm` prints them, an `nm` that prints that file, and
# a `rust-lld` that records its arguments. Needs no device, no NDK and no build.
# CHECK_APP_SIZE_SCRIPT points the test at another copy of the script (to break a line of it and
# see its case fail; the copy needs the same folder layout).
# Usage: scripts/check-app-size-test.sh (exits non-zero when a case fails)
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
script="${CHECK_APP_SIZE_SCRIPT:-$here/check-app-size.sh}"
# The system bash on macOS is 3.2, the oldest the script has to run under.
shell=/bin/bash
if [ ! -x "$shell" ]; then shell=bash; fi
work="$(mktemp -d "${TMPDIR:-/tmp}/check-app-size-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
failed=0
cases=0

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

# The stub builds the gallery in one call and the two small apps in the other, told apart by `-p`.
# STUB_GALLERY, STUB_SMALL and STUB_MID are the sizes of the libraries, STUB_CORE the bytes of
# core's code in each. It exits 101 when STUB_FAIL is set and writes no symbols with STUB_NO_SYMBOLS.
cat >"$work/cargo" <<'STUB'
#!/usr/bin/env bash
set -eu
echo "$PWD: $* flags=${RUSTFLAGS:-none} lto=${CARGO_PROFILE_RELEASE_LTO:-none}" >>"$STUB_LOG"
echo "stub: cargo output"
if [ -n "${STUB_FAIL:-}" ]; then exit 101; fi
out="$CARGO_TARGET_DIR/aarch64-linux-android/release"
mkdir -p "$out"
library() {
  dd if=/dev/zero of="$out/$1.so" bs=1 count=0 seek="$2" 2>/dev/null
  if [ -n "${STUB_NO_SYMBOLS:-}" ]; then return; fi
  {
    printf '0000000000001000 %016x t _RNvMs_NtCs1aB2_14framebind_core4view7rebind\n' "$STUB_CORE"
    printf '0000000000002000 %016x T _RINvNtCs9zZ_4core3ptr9drop_glueNtCs1aB2_14framebind_core4ViewE\n' 5000
    printf '0000000000003000 %016x t _RNvCs3c_17framebind_widgets4text\n' 999
    printf '0000000000004000 %016x r _RNvCs3c_17framebind_widgets5TABLE\n' 90000
    printf '0000000000005000 %016x T memcpy\n' 1500
    printf '0000000000006000 T no_size\n'
  } >"$APP_SIZE_SYMBOLS/$1.symbols"
}
case "$*" in
  *framebind-gallery-android*) library libframebind_gallery_android "$STUB_GALLERY" ;;
  *) library libsize_small "$STUB_SMALL"; library libsize_mid "$STUB_MID" ;;
esac
STUB
cat >"$work/nm" <<'STUB'
#!/usr/bin/env bash
if [ -n "${STUB_NM_FAIL:-}" ]; then exit 1; fi
while [ $# -gt 1 ]; do shift; done
exec /bin/cat "$1"
STUB
cat >"$work/rust-lld" <<'STUB'
#!/usr/bin/env bash
set -eu
echo "$*" >>"$STUB_LOG"
if [ -n "${STUB_FAIL:-}" ]; then exit 1; fi
STUB
chmod +x "$work/cargo" "$work/nm" "$work/rust-lld"
export STUB_LOG="$work/log" RUST_LLD="$work/rust-lld"

# Runs the script with the arguments given on libraries of the sizes gallery, small, mid, with core
# bytes of core's code: sets $out, $err, $status and $log.
sizes() {
  export STUB_GALLERY="$1" STUB_SMALL="$2" STUB_MID="$3" STUB_CORE="$4"
}
run() {
  status=0
  : >"$work/log"
  APP_SIZE_BASELINE="$work/baseline" APP_SIZE_WORK="$work/build" CARGO="$work/cargo" NM="$work/nm" \
    "$shell" "$script" "$@" >"$work/out" 2>"$work/err" || status=$?
  out="$(command cat "$work/out")"
  err="$(command cat "$work/err")"
  log="$(command cat "$work/log")"
}

# --- Before there is a record --------------------------------------------------------------------
sizes 8000000 4000000 5000000 100000
run
check no-record-status "$status" 1
check no-record-says-how "$(has "$err" "--record")" yes
check no-record-builds-nothing "$log" ""
: >"$work/baseline"
run
check an-empty-record-status "$status" 1

# --- The record ----------------------------------------------------------------------------------
RUSTFLAGS=-Copt-level=1 CARGO_PROFILE_RELEASE_LTO=off run --record abc1234
check record-status "$status" 0
check record-holds-the-commit-and-a-date "$(printf '%s\n' "$out" | grep -c '^measured abc1234 20[0-9][0-9]-[0-9][0-9]-[0-9][0-9]$')" 1
check record-holds-the-three-apps "$(printf '%s\n' "$out" | grep '^app ' | tr '\n' ';')" \
  "app gallery 8000000;app small 4000000;app mid 5000000;"
check record-counts-the-crate-that-defines-it "$(printf '%s\n' "$out" | grep '^crate small ' | tr '\n' ';')" \
  "crate small framebind_core 100000;crate small core 5000;crate small other 1500;"
check cargo-output-is-no-part-of-it "$(has "$out" "stub:")" no
check builds-twice "$(printf '%s\n' "$log" | wc -l | tr -d ' ')" 2
check builds-for-arm64-android "$(printf '%s\n' "$log" | grep -c -- '--release --target aarch64-linux-android')" 2
check drops-the-callers-flags "$(printf '%s\n' "$log" | grep -c 'flags=none lto=none')" 2
command cp "$work/out" "$work/baseline"

# --- The two small apps ----------------------------------------------------------------------------
check apps-have-the-release-profile "$(grep -c '^lto = true' "$work/build/apps/Cargo.toml")" 1
check apps-have-the-lock "$(cmp "$here/../Cargo.lock" "$work/build/apps/Cargo.lock" && echo same)" same
check mid-names-three-crates "$(grep -c '^framebind-[a-z]* = { path = ' "$work/build/apps/mid/Cargo.toml")" 3
touch -t 200001010000 "$work/build/apps/small/lib.rs" "$work/build/apps/small/Cargo.toml"

# --- Within the limit ------------------------------------------------------------------------------
run
check same-size-status "$status" 0
check same-size-is-three-lines "$(printf '%s\n' "$out" | wc -l | tr -d ' ')" 3
check same-size-names-the-record "$(has "$out" "small: 4000000 bytes, +0.0 KB against abc1234 of 20")" yes
check an-unchanged-app-keeps-its-time "$(find "$work/build/apps/small" -newer "$work/cargo" -type f)" ""

# 1% of the gallery is 80,000 bytes; of the small app 40,000, so its limit is the 50,000.
sizes 8080000 4050000 5050000 100000
run
check at-the-limit-status "$status" 0

# --- Past the limit --------------------------------------------------------------------------------
sizes 8080001 4000000 5000000 150000
run
check gallery-past-one-percent-status "$status" 1
check it-says-by-how-much "$(has "$out" "gallery: 8080001 bytes, +80.0 KB against abc1234")" yes
check it-names-the-crate "$(has "$out" "  framebind_core: +50.0 KB of code")" yes
check it-names-no-crate-that-stayed "$(has "$out" "  core:")" no
check it-spares-the-other-apps "$(printf '%s\n' "$out" | grep -c 'over the limit')" 1
check it-says-what-to-do "$(has "$out" "say why in the commit")" yes

sizes 8000000 4050001 5000000 100000
run
check small-past-50-kb-status "$status" 1
check small-past-50-kb-names-it "$(has "$out" "small: 4050001 bytes, +50.0 KB")" yes

# --- Smaller, and an app with no record --------------------------------------------------------------
sizes 7000000 4000000 5000000 100000
run
check smaller-status "$status" 0
check smaller-asks-for-a-new-record "$(printf '%s\n' "$out" | grep -c 'record the new size')" 1

sizes 8000000 4000000 5000000 100000
grep -v '^app mid' "$work/baseline" >"$work/without-mid"
command mv "$work/without-mid" "$work/baseline"
run
check app-without-record-status "$status" 1
check app-without-record-names-it "$(has "$out" "mid: no recorded size")" yes

# --- A tool fails ------------------------------------------------------------------------------------
STUB_FAIL=1 run
check build-failure-status "$status" 2
check build-failure-prints-no-size "$out" ""
STUB_NM_FAIL=1 run
check nm-failure-status "$status" 2
rm -r "$work/build"
STUB_NO_SYMBOLS=1 run
check no-symbols-status "$status" 2

sizes 6 6 6 0
run
check an-app-without-core-status "$status" 2
check an-app-without-core-says-so "$(has "$err" "gallery holds no code of framebind_core")" yes
sizes 8000000 4000000 5000000 100000

# --- Started as programs: Cargo runs the linker itself, and AGENTS.md the check ------------------------
for program in check-app-size.sh check-app-size-test.sh app-size/link.sh; do
  check "$program-can-be-run" "$([ -x "$here/$program" ] && echo yes)" yes
done

# --- Bad arguments -----------------------------------------------------------------------------------
for arguments in "--record" "--record HEAD" "--record abc1234 more" "--other"; do
  # shellcheck disable=SC2086 # split into words on purpose
  run $arguments
  check "refuses '$arguments'" "$status" 64
done
run ""
check "refuses an empty argument" "$status" 64

# --- The linker ----------------------------------------------------------------------------------------
# Links with the arguments given: sets $status and $log.
link() {
  status=0
  : >"$work/log"
  APP_SIZE_SYMBOLS="$work/symbols" "$shell" "$here/app-size/link.sh" "$@" 2>"$work/err" || status=$?
  log="$(command cat "$work/log")"
}
link -flavor gnu -shared a.o -L /lib -L/usr/lib -lc -l log --strip-all --no-undefined -Wl,--no-undefined -o out/libx.so b.o
check link-status "$status" 0
check links-twice "$(printf '%s\n' "$log" | wc -l | tr -d ' ')" 2
check keeps-the-objects "$(printf '%s\n' "$log" | grep -c -- '-shared a.o b.o')" 2
check drops-the-libraries "$(printf '%s\n' "$log" | grep -c -e '-L' -e ' -l' -e 'no-undefined' -e ' /lib' -e '/usr/lib' || true)" 0
check strips-the-library "$(printf '%s\n' "$log" | sed -n 1p | grep -c -- '--strip-all -o out/libx.so$')" 1
check keeps-the-symbols-of-the-copy "$(printf '%s\n' "$log" | sed -n 2p | grep -c -- "b.o -o $work/symbols/libx.symbols\$")" 1
printf '%s\n' '"-shared"' '"a.o"' '-o' '"out/liby.so"' >"$work/arguments"
link "@$work/arguments"
check reads-an-argument-file "$(printf '%s\n' "$log" | grep -c -- '-shared a.o')$(printf '%s\n' "$log" | grep -c 'liby.s')" 22
link -shared a.o
check link-without-output-status "$status" 2
STUB_FAIL=1 link a.o -o out/libx.so
check a-failed-link-fails "$status" 1

if [ "$failed" -ne 0 ]; then
  echo "check-app-size-test: FAILED"
  exit 1
fi
echo "check-app-size-test: $cases checks passed"
