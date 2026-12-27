#!/usr/bin/env bash
# Tests check-target-deps.sh with a stub `cargo`: the stub prints the fixture in
# scripts/fixtures/check-target-deps/ chosen for the requested --target, or exits 101, and records
# the arguments it got. Needs no device and no build. The script finds the stub through CARGO.
# CHECK_TARGET_DEPS_SCRIPT points the test at another copy of the script (to break a line of it
# and see its case fail).
# Usage: scripts/check-target-deps-test.sh (exits non-zero when a case fails)
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fixtures="$here/fixtures/check-target-deps"
script="${CHECK_TARGET_DEPS_SCRIPT:-$here/check-target-deps.sh}"
# The system bash on macOS is 3.2, the oldest the script has to run under.
shell=/bin/bash
if [ ! -x "$shell" ]; then shell=bash; fi
work="$(mktemp -d "${TMPDIR:-/tmp}/check-target-deps-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
failed=0
cases=0

arm=aarch64-linux-android
x86=x86_64-linux-android
ios=aarch64-apple-ios
mac=aarch64-apple-ios-macabi
sim=aarch64-apple-ios-sim
xios=x86_64-apple-ios
winx=x86_64-pc-windows-msvc
wina=aarch64-pc-windows-msvc
linx=x86_64-unknown-linux-gnu
lina=aarch64-unknown-linux-gnu

# The stub: for the target after `--target`, prints the fixture named by STUB_FIXTURE_<arch> (arch
# is "arm", "x86", "ios", "mac", "sim", "xios", "winx", "wina", "linx" or "lina") or exits with STUB_EXIT_<arch> when that is set; appends its
# arguments, one line per call, to STUB_LOG. The tree of a desktop app without its default features
# is the fixture STUB_FIXTURE_lean, and with them STUB_FIXTURE_app, for every target.
cat >"$work/cargo" <<'STUB'
#!/usr/bin/env bash
set -eu
echo "$*" >>"$STUB_LOG"
if [[ " $* " == *" --no-default-features "* ]]; then cat "$STUB_FIXTURE_lean"; exit 0; fi
if [[ " $* " == *" -p framebind-desktop "* ]]; then cat "$STUB_FIXTURE_app"; exit 0; fi
target=""
while [ $# -gt 0 ]; do
  if [ "$1" = "--target" ]; then target="$2"; fi
  shift
done
case "$target" in
  aarch64-linux-android) arch=arm ;;
  x86_64-linux-android) arch=x86 ;;
  aarch64-apple-ios) arch=ios ;;
  aarch64-apple-ios-macabi) arch=mac ;;
  aarch64-apple-ios-sim) arch=sim ;;
  x86_64-apple-ios) arch=xios ;;
  x86_64-pc-windows-msvc) arch=winx ;;
  aarch64-pc-windows-msvc) arch=wina ;;
  x86_64-unknown-linux-gnu) arch=linx ;;
  aarch64-unknown-linux-gnu) arch=lina ;;
  *) echo "stub: unexpected target" >&2; exit 64 ;;
esac
exit_var="STUB_EXIT_$arch"
fixture_var="STUB_FIXTURE_$arch"
if [ -n "${!exit_var:-}" ]; then echo "stub: cargo output that must not be shown" >&2; exit "${!exit_var}"; fi
cat "${!fixture_var}"
STUB
chmod +x "$work/cargo"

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

# Runs the script with the stub, the fixture $1 for the arm target and $2 for the x86 target
# (fixture names without .txt), and the exit status $3 for the arm target and $4 for the x86
# target when given: sets $out, $err, $status and $log (the stub's recorded arguments). The two
# iOS targets get the fixtures $5 (iOS) and $6 (Mac Catalyst), `ios-clean` when not given, and
# the exit statuses $7 and $8 when given. The two simulator targets (iOS Simulator on Apple Silicon
# and on Intel) read the fixtures SIM_FIXTURE and XIOS_FIXTURE (`ios-clean` when unset) and the
# exit statuses SIM_EXIT and XIOS_EXIT. The four desktop targets read the fixtures WINX_FIXTURE,
# WINA_FIXTURE (`windows-clean` when unset), LINX_FIXTURE and LINA_FIXTURE (`linux-clean` when
# unset) and the exit statuses WINX_EXIT, WINA_EXIT, LINX_EXIT and LINA_EXIT. The desktop app
# without its default features reads the fixture LEAN_FIXTURE (`clean` when unset), and with them
# APP_FIXTURE (`desktop-app` when unset).
run() {
  status=0
  : >"$work/log"
  unset STUB_EXIT_arm STUB_EXIT_x86 STUB_EXIT_ios STUB_EXIT_mac STUB_EXIT_sim STUB_EXIT_xios
  unset STUB_EXIT_winx STUB_EXIT_wina STUB_EXIT_linx STUB_EXIT_lina
  if [ -n "${WINX_EXIT:-}" ]; then export STUB_EXIT_winx="$WINX_EXIT"; fi
  if [ -n "${WINA_EXIT:-}" ]; then export STUB_EXIT_wina="$WINA_EXIT"; fi
  if [ -n "${LINX_EXIT:-}" ]; then export STUB_EXIT_linx="$LINX_EXIT"; fi
  if [ -n "${LINA_EXIT:-}" ]; then export STUB_EXIT_lina="$LINA_EXIT"; fi
  if [ -n "${SIM_EXIT:-}" ]; then export STUB_EXIT_sim="$SIM_EXIT"; fi
  if [ -n "${XIOS_EXIT:-}" ]; then export STUB_EXIT_xios="$XIOS_EXIT"; fi
  if [ -n "${3:-}" ]; then export STUB_EXIT_arm="$3"; fi
  if [ -n "${4:-}" ]; then export STUB_EXIT_x86="$4"; fi
  if [ -n "${7:-}" ]; then export STUB_EXIT_ios="$7"; fi
  if [ -n "${8:-}" ]; then export STUB_EXIT_mac="$8"; fi
  STUB_LOG="$work/log" STUB_FIXTURE_arm="$fixtures/$1.txt" STUB_FIXTURE_x86="$fixtures/$2.txt" \
    STUB_FIXTURE_ios="$fixtures/${5:-ios-clean}.txt" STUB_FIXTURE_mac="$fixtures/${6:-ios-clean}.txt" \
    STUB_FIXTURE_sim="$fixtures/${SIM_FIXTURE:-ios-clean}.txt" STUB_FIXTURE_xios="$fixtures/${XIOS_FIXTURE:-ios-clean}.txt" \
    STUB_FIXTURE_winx="$fixtures/${WINX_FIXTURE:-windows-clean}.txt" \
    STUB_FIXTURE_wina="$fixtures/${WINA_FIXTURE:-windows-clean}.txt" \
    STUB_FIXTURE_linx="$fixtures/${LINX_FIXTURE:-linux-clean}.txt" \
    STUB_FIXTURE_lina="$fixtures/${LINA_FIXTURE:-linux-clean}.txt" \
    STUB_FIXTURE_lean="$fixtures/${LEAN_FIXTURE:-clean}.txt" \
    STUB_FIXTURE_app="$fixtures/${APP_FIXTURE:-desktop-app}.txt" \
    CARGO="$work/cargo" "$shell" "$script" >"$work/out" 2>"$work/err" || status=$?
  out="$(command cat "$work/out")"
  err="$(command cat "$work/err")"
  log="$(command cat "$work/log")"
}

# --- Both targets clean ------------------------------------------------------------------------
run clean clean
check clean-status "$status" 0
check clean-says-both-targets "$(has "$out" "$arm")$(has "$out" "$x86")" yesyes
check clean-says-the-ios-targets "$(has "$out" "$ios,")$(has "$out" "$mac,")$(has "$out" "$sim or $xios")" yesyesyes
check clean-is-one-line "$(printf '%s\n' "$out" | wc -l | tr -d ' ')" 1
check clean-prints-no-error "$err" ""
# the success line names ten targets
check the-success-line-names-ten-targets "$(has "$out" "$winx")$(has "$out" "$wina")$(has "$out" "$linx")$(has "$out" "$lina")" yesyesyesyes

# --- A crate on one target ---------------------------------------------------------------------
run objc2 clean
check objc2-on-arm-status "$status" 1
check objc2-on-arm-names-target "$(has "$err" "$arm")" yes
check objc2-on-arm-names-crate "$(has "$err" "objc2")" yes
check objc2-on-arm-spares-the-other-target "$(has "$err" "$x86")" no

run clean block2
check block2-on-x86-status "$status" 1
check block2-on-x86-names-target "$(has "$err" "$x86")" yes
check block2-on-x86-names-crate "$(has "$err" "block2")" yes
check block2-on-x86-names-only-block2 "$(has "$err" "objc2")" no

run feature clean
check feature-edge-status "$status" 1
check feature-edge-names-crate "$(has "$err" "objc2-metal")" yes
check feature-edge-says-no-feature-text "$(has "$err" "MTLDevice")" no

# Both targets bad: both are reported, not only the first.
run objc2 block2
check both-bad-status "$status" 1
check both-bad-names-both "$(has "$err" "$arm")$(has "$err" "$x86")" yesyes

# --- ash on an iOS target ------------------------------------------------------------------------
run clean clean "" "" ios-ash
check ash-on-ios-status "$status" 1
check ash-on-ios-names-target "$(has "$err" "$ios:")" yes
check ash-on-ios-names-ash "$(has "$err" "ash")" yes
check ash-on-ios-spares-catalyst "$(has "$err" "$mac")" no
check ash-on-ios-says-no-version "$(has "$err" "0.38.0")" no
check ash-on-ios-is-one-line "$(printf '%s\n' "$err" | wc -l | tr -d ' ')" 1

run clean clean "" "" ios-clean ios-ash
check ash-on-catalyst-status "$status" 1
check ash-on-catalyst-names-target "$(has "$err" "$mac")" yes
check ash-on-catalyst-spares-ios "$(has "$err" "$ios:")" no

run clean clean "" "" ios-ash ios-ash
check ash-on-both-ios-status "$status" 1
check ash-on-both-ios-names-both "$(has "$err" "$ios:")$(has "$err" "$mac:")" yesyes

# The two simulator targets have target_os = "ios" too, so ash is refused there.
SIM_FIXTURE=ios-ash run clean clean
check ash-on-sim-status "$status" 1
check ash-on-sim-names-target "$(has "$err" "$sim:")" yes
check ash-on-sim-spares-the-others "$(has "$err" "$xios:")$(has "$err" "$ios:")$(has "$err" "$mac")" nonono
check ash-on-sim-is-one-line "$(printf '%s\n' "$err" | wc -l | tr -d ' ')" 1
unset SIM_FIXTURE

XIOS_FIXTURE=ios-ash run clean clean
check ash-on-x86-ios-status "$status" 1
check ash-on-x86-ios-names-target "$(has "$err" "$xios:")" yes
check ash-on-x86-ios-spares-the-others "$(has "$err" "$sim:")$(has "$err" "$ios:")$(has "$err" "$mac")" nonono
unset XIOS_FIXTURE

SIM_FIXTURE=ios-ash XIOS_FIXTURE=ios-ash run clean clean "" "" ios-ash ios-ash
check ash-on-all-four-ios-status "$status" 1
check ash-on-all-four-ios-names-all "$(has "$err" "$ios:")$(has "$err" "$mac:")$(has "$err" "$sim:")$(has "$err" "$xios:")" yesyesyesyes
unset SIM_FIXTURE XIOS_FIXTURE

# `ash` is allowed on Android and `objc2` on iOS: each rule binds its own targets. The clean
# fixtures hold the crate the other platform refuses, so the clean cases above test this.
check android-fixture-holds-ash "$(has "$(command cat "$fixtures/clean.txt")" "ash v")" yes
check ios-fixture-holds-objc2 "$(has "$(command cat "$fixtures/ios-clean.txt")" "objc2 v")" yes

# --- The picture decoders' packages on a phone -----------------------------------------------------
# Android and Apple decode with the system, so none of the four packages is in their trees.
run pictures clean
check pictures-on-arm-status "$status" 1
check pictures-on-arm-names-all-four "$(has "$err" "$arm: depends on gif;")$(has "$err" "$arm: depends on image-webp;")$(has "$err" "$arm: depends on png;")$(has "$err" "$arm: depends on zune-jpeg;")" yesyesyesyes
check pictures-on-arm-is-four-lines "$(printf '%s\n' "$err" | wc -l | tr -d ' ')" 4
check pictures-on-arm-spares-the-other-target "$(has "$err" "$x86")" no

run clean pictures
check pictures-on-x86-status "$status" 1
check pictures-on-x86-names-target "$(has "$err" "$x86: depends on png;")" yes

run clean clean "" "" ios-pictures
check pictures-on-ios-status "$status" 1
check pictures-on-ios-names-target "$(has "$err" "$ios: depends on png;")" yes
check pictures-on-ios-is-one-line "$(printf '%s\n' "$err" | wc -l | tr -d ' ')" 1

run clean clean "" "" ios-clean ios-pictures
check pictures-on-catalyst-names-target "$status$(has "$err" "$mac: depends on png;")" 1yes

SIM_FIXTURE=ios-pictures XIOS_FIXTURE=ios-pictures run clean clean
check pictures-on-both-sims-names-both "$status$(has "$err" "$sim: depends on png;")$(has "$err" "$xios: depends on png;")" 1yesyes
unset SIM_FIXTURE XIOS_FIXTURE

# The desktop hosts carry the decoder: the clean desktop trees hold the four and pass above.
check linux-fixture-holds-png "$(has "$(command cat "$fixtures/linux-clean.txt")" "png v")" yes
check windows-fixture-holds-zune-jpeg "$(has "$(command cat "$fixtures/windows-clean.txt")" "zune-jpeg v")" yes

# A desktop app that turned the feature `pictures` off has none of them.
LEAN_FIXTURE=pictures run clean clean
check pictures-without-the-feature-status "$status" 1
check pictures-without-the-feature-name-both-systems "$(has "$err" "$winx: depends on png;")$(has "$err" "$linx: depends on png;")" yesyes
check pictures-without-the-feature-say-why "$(has "$err" "without the feature pictures")" yes
unset LEAN_FIXTURE

# A desktop app as it is by default has the decoder: a tree without it fails on every one of the four.
APP_FIXTURE=clean run clean clean
check no-decoder-in-the-app-status "$status" 1
check no-decoder-in-the-app-names-all-four "$(has "$err" "$winx: no framebind-image-decoder;")$(has "$err" "$wina: no framebind-image-decoder;")$(has "$err" "$linx: no framebind-image-decoder;")$(has "$err" "$lina: no framebind-image-decoder;")" yesyesyesyes
check no-decoder-in-the-app-is-four-lines "$(printf '%s\n' "$err" | wc -l | tr -d ' ')" 4
unset APP_FIXTURE

# --- The four desktop targets -------------------------------------------------------------------
# a wayland crate in a windows tree fails
WINX_FIXTURE=windows-wayland run clean clean
check wayland-on-windows-status "$status" 1
check wayland-on-windows-names-target "$(has "$err" "$winx:")" yes
check wayland-on-windows-names-both-crates "$(has "$err" "wayland-client")$(has "$err" "wayland-protocols")" yesyes
check wayland-on-windows-spares-the-others "$(has "$err" "$wina:")$(has "$err" "$linx:")$(has "$err" "$lina:")" nonono
check wayland-on-windows-says-no-feature-text "$(has "$err" "staging")" no
unset WINX_FIXTURE

WINA_FIXTURE=windows-x11-zbus run clean clean
check x11-zbus-on-arm-windows-status "$status" 1
check x11-zbus-on-arm-windows-names-target "$(has "$err" "$wina:")" yes
check x11-zbus-on-arm-windows-names-both "$(has "$err" "on x11rb;")$(has "$err" "on zbus;")" yesyes
check x11-zbus-on-arm-windows-spares-x11rb-protocol "$(has "$err" "x11rb-protocol")" no
check x11-zbus-on-arm-windows-spares-x86-windows "$(has "$err" "$winx:")" no
unset WINA_FIXTURE

WINX_FIXTURE=windows-atspi run clean clean
check atspi-on-windows-status "$status" 1
check atspi-on-windows-names-the-adapter "$(has "$err" "on accesskit_unix;")" yes
check atspi-on-windows-names-atspi "$(has "$err" "on atspi;")$(has "$err" "on atspi-proxies;")" yesyes
check atspi-on-windows-spares-the-shared-crates "$(has "$err" "on accesskit;")$(has "$err" "on accesskit_atspi_common;")$(has "$err" "on accesskit_windows;")" nonono
unset WINX_FIXTURE

# a windows crate in a linux tree fails
LINX_FIXTURE=linux-windows run clean clean
check windows-on-linux-status "$status" 1
check windows-on-linux-names-target "$(has "$err" "$linx:")" yes
check windows-on-linux-names-both-crates "$(has "$err" "on windows;")$(has "$err" "on windows-core;")" yesyes
check windows-on-linux-spares-windows-sys "$(has "$err" "on windows-sys;")" no
check windows-on-linux-spares-the-others "$(has "$err" "$lina:")$(has "$err" "$winx:")" nono
unset LINX_FIXTURE

LINA_FIXTURE=linux-windows run clean clean
check windows-on-arm-linux-status "$status" 1
check windows-on-arm-linux-names-target "$(has "$err" "$lina:")" yes
unset LINA_FIXTURE

# windows-sys in a linux tree passes
LINX_FIXTURE=linux-windows-sys LINA_FIXTURE=linux-windows-sys run clean clean
check windows-sys-on-linux-status "$status" 0
check windows-sys-on-linux-prints-no-error "$err" ""

# objc2 in a desktop tree fails, on every one of the four
for desktop in WINX WINA LINX LINA; do
  export "${desktop}_FIXTURE=desktop-objc2"
  run clean clean
  unset "${desktop}_FIXTURE"
  check "objc2-on-$desktop-status" "$status" 1
  check "objc2-on-$desktop-names-all-three" "$(has "$err" "on objc2;")$(has "$err" "on objc2-encode;")$(has "$err" "on block2;")" yesyesyes
  check "objc2-on-$desktop-is-three-lines" "$(printf '%s\n' "$err" | wc -l | tr -d ' ')" 3
done

# Each desktop rule binds its own targets: the clean fixtures hold the crates the other desktop
# refuses, so the clean cases above test this.
check windows-fixture-holds-windows "$(has "$(command cat "$fixtures/windows-clean.txt")" "windows v")" yes
check linux-fixture-holds-wayland "$(has "$(command cat "$fixtures/linux-clean.txt")" "wayland-client v")" yes

WINA_EXIT=101 run clean clean
check cargo-failure-on-arm-windows-status "$status" 2
check cargo-failure-on-arm-windows-names-target "$(has "$err" "$wina:")" yes
check cargo-failure-on-arm-windows-hides-cargo-output "$(has "$err$out" "must not be shown")" no
check cargo-failure-on-arm-windows-is-one-line "$(printf '%s\n' "$err" | wc -l | tr -d ' ')" 1
unset WINA_EXIT

LINX_EXIT=101 run clean clean
check cargo-failure-on-linux-status "$status" 2
check cargo-failure-on-linux-names-target "$(has "$err" "$linx:")" yes
unset LINX_EXIT

# --- cargo tree fails ----------------------------------------------------------------------------
run clean clean 101
check cargo-failure-status "$status" 2
check cargo-failure-names-target "$(has "$err" "$arm")" yes
check cargo-failure-is-one-line "$(printf '%s\n' "$err" | wc -l | tr -d ' ')" 1
check cargo-failure-hides-cargo-output "$(has "$err$out" "must not be shown")" no

run clean clean "" "" ios-clean ios-clean 101
check cargo-failure-on-ios-status "$status" 2
check cargo-failure-on-ios-names-target "$(has "$err" "$ios:")" yes

run clean clean "" "" ios-clean ios-clean "" 101
check cargo-failure-on-catalyst-status "$status" 2
check cargo-failure-on-catalyst-names-target "$(has "$err" "$mac")" yes

run clean clean "" 101
check cargo-failure-on-x86-status "$status" 2
check cargo-failure-on-x86-names-target "$(has "$err" "$x86")" yes

SIM_EXIT=101 run clean clean
check cargo-failure-on-sim-status "$status" 2
check cargo-failure-on-sim-names-target "$(has "$err" "$sim:")" yes
check cargo-failure-on-sim-hides-cargo-output "$(has "$err$out" "must not be shown")" no
unset SIM_EXIT

XIOS_EXIT=101 run clean clean
check cargo-failure-on-x86-ios-status "$status" 2
check cargo-failure-on-x86-ios-names-target "$(has "$err" "$xios:")" yes
unset XIOS_EXIT

# A tree that cannot be read must not pass for a clean one, even when the other target holds a crate.
run objc2 clean 101
check cargo-failure-beats-a-finding-status "$status" 2

# --- What the script asks cargo ------------------------------------------------------------------
run clean clean
check asks-for-arm "$(has "$log" "tree --locked --target $arm -e all")" yes
check asks-for-x86 "$(has "$log" "tree --locked --target $x86 -e all")" yes
check asks-for-ios "$(has "$log" "tree --locked --target $ios -e all")" yes
check asks-for-catalyst "$(has "$log" "tree --locked --target $mac -e all")" yes
check asks-for-sim "$(has "$log" "tree --locked --target $sim -e all")" yes
check asks-for-x86-ios "$(has "$log" "tree --locked --target $xios -e all")" yes
check asks-for-windows "$(has "$log" "tree --locked --target $winx -e all")$(has "$log" "tree --locked --target $wina -e all")" yesyes
check asks-for-linux "$(has "$log" "tree --locked --target $linx -e all")$(has "$log" "tree --locked --target $lina -e all")" yesyes
# The decoder's own crate is a workspace member and builds everywhere, so a phone's tree is read
# without it and holds its packages only when a crate of the phone's own pulls them in.
without="-e all --workspace --exclude framebind-image-decoder"
for target in "$arm" "$x86" "$ios" "$mac" "$sim" "$xios"; do
  check "leaves-the-decoder-out-for-$target" "$(has "$log" "--target $target $without")" yes
done
for target in "$winx" "$wina" "$linx" "$lina"; do
  check "keeps-the-decoder-in-for-$target" "$(has "$log" "--target $target $without")" no
done
for target in "$winx" "$wina" "$linx" "$lina"; do
  check "asks-for-an-app-without-pictures-on-$target" "$(has "$log" "--target $target -e normal -p framebind-desktop --no-default-features")" yes
done
for target in "$winx" "$wina" "$linx" "$lina"; do
  check "asks-for-an-app-as-it-is-on-$target" "$(printf '%s\n' "$log" | grep -cx "tree --locked --target $target -e normal -p framebind-desktop")" 1
done
check asks-eighteen-times "$(printf '%s\n' "$log" | wc -l | tr -d ' ')" 18

if [ "$failed" -ne 0 ]; then
  echo "check-target-deps-test: FAILED"
  exit 1
fi
echo "check-target-deps-test: $cases checks passed"
