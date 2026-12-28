#!/usr/bin/env bash
# Builds and checks the gallery for a desktop system.
# Usage: build-desktop.sh linux [debug|release] [--target <triple>] [--check] [--allow-screenshots]
#                               [--codegen forge|llvm] [--exec <path>]
#        build-desktop.sh windows [debug|release] [--target <triple>] [--allow-screenshots]
#        build-desktop.sh shaders
#
# linux    Builds the gallery and checks with readelf that it links only allowed_libraries: the host
#          loads the others with dlopen. Needs Linux with binutils (scripts/desktop/run-container.sh
#          has it). Writes the folder share/ beside the binary: the .desktop file, without which
#          GNOME Shell drops the app's notifications, the .service file by which the session bus
#          starts the app for a tap on one, and the icon. To install them for the current user:
#          cp -R <the folder>/. ~/.local/share/
#   --check    also runs the gallery on the display of the environment and passes once it has shown
#              a frame, rests without drawing or using the CPU, and ends by itself with exit 0.
#              BUILD_DESKTOP_TIMEOUT_S (20) and BUILD_DESKTOP_EXIT_TIMEOUT_S (5) are the limits.
#   --exec     the program the .desktop file starts, an absolute path. Default: the binary just
#              built. GLib ignores a file whose program does not exist.
#   --codegen  default: the codegen line of the machine's forge pin
# windows  Type-checks the Windows crates with clippy, for x64 and arm64 or the --target given.
#          Builds and runs nothing.
# shaders  On Windows only (Git Bash): writes the Direct3D 11 shaders in
#          crates/framebind-render/shaders/d3d/, the HLSL with naga and the bytecode with FXC (the
#          FXC variable, else the newest in the Windows SDK), and their manifest.
#
# --allow-screenshots is accepted for a debug build and changes nothing, as neither system has a
# flag to leave out. READELF names another readelf. The tools' logs are in target/desktop/<route>/.
# Exit codes: 0 passed, 1 a check failed, 2 a tool failed, 64 bad arguments.
set -euo pipefail

usage() {
  echo "usage: $0 linux|windows [debug|release] [--target <triple>] [--check] [--allow-screenshots] [--codegen forge|llvm] [--exec <path>]" >&2
  echo "       $0 shaders" >&2
  exit 64
}

# glibc's C and maths libraries, the unwinder that Rust's standard library links, and the dynamic
# loaders. libdl, libpthread and librt are part of libc.so.6 since glibc 2.34.
allowed_libraries=(libc.so.6 libm.so.6 libgcc_s.so.1 ld-linux-aarch64.so.1 ld-linux-x86-64.so.2)

windows_crates=(-p framebind-render -p framebind-text -p framebind-core -p framebind-layout
  -p framebind-widgets -p framebind-host -p framebind-desktop -p framebind-windows
  -p framebind-gallery-desktop -p framebind-plugin-https-desktop
  -p framebind-plugin-connectivity-desktop -p framebind-plugin-file-picker-desktop
  -p framebind-plugin-demo-desktop -p framebind-plugin-live-update-desktop
  -p framebind-plugin-notifications-desktop -p framebind-plugin-secure-store-desktop)

# The test that writes, lists and checks the shaders.
shader_dir=crates/framebind-render/shaders/d3d
shader_test=every_hlsl_source_matches_its_manifest_hash
# Optimised, strict, without debug, private or reflection data.
fxc_flags=(-nologo -O3 -Ges -Qstrip_debug -Qstrip_priv -Qstrip_reflect)

# Whether $1 can be the program of an Exec key: an absolute path of printable ASCII, without = (the
# specification forbids it) and % (GLib looks the program up before it turns %% into %).
is_exec_path() {
  local LC_ALL=C
  [[ "$1" =~ ^/[\ -~]*[\ -.0-~]$ && "$1" != *[=%]* ]]
}

if [ $# -lt 1 ]; then usage; fi
route="$1"
case "$route" in linux | windows | shaders) ;; *) usage ;; esac
shift
if [ "$route" = shaders ] && [ $# -gt 0 ]; then usage; fi
profile=debug
if [ $# -gt 0 ] && [ "${1#--}" = "$1" ]; then
  case "$1" in debug | release) profile="$1" ;; *) usage ;; esac
  shift
fi
target=""
codegen=""
exec_path=""
check=0
allow_screenshots=0
while [ $# -gt 0 ]; do
  case "$1" in
    --target)
      if [ $# -lt 2 ] || [ -n "$target" ]; then usage; fi
      target="$2"
      shift
      ;;
    --codegen)
      if [ $# -lt 2 ] || [ -n "$codegen" ] || [ "$route" != linux ]; then usage; fi
      case "$2" in forge | llvm) codegen="$2" ;; *) usage ;; esac
      shift
      ;;
    --exec)
      if [ $# -lt 2 ] || [ -n "$exec_path" ] || [ "$route" != linux ]; then usage; fi
      if ! is_exec_path "$2"; then
        echo "error: the program's path is no absolute path of printable ASCII without = and %" >&2
        usage
      fi
      exec_path="$2"
      shift
      ;;
    --check)
      if [ "$check" = 1 ] || [ "$route" != linux ]; then usage; fi
      check=1
      ;;
    --allow-screenshots)
      if [ "$allow_screenshots" = 1 ]; then usage; fi
      allow_screenshots=1
      ;;
    *) usage ;;
  esac
  shift
done
case "$route:$target" in
  shaders:) ;;
  linux: | linux:x86_64-unknown-linux-gnu | linux:aarch64-unknown-linux-gnu) ;;
  windows: | windows:x86_64-pc-windows-msvc | windows:aarch64-pc-windows-msvc) ;;
  *) usage ;;
esac
if [ "$profile" = release ] && [ "$allow_screenshots" = 1 ]; then
  echo "error: a release build refuses --allow-screenshots (local test builds only)" >&2
  usage
fi
timeout_s="${BUILD_DESKTOP_TIMEOUT_S:-20}"
if [[ ! "$timeout_s" =~ ^[0-9]+$ ]] || [ "$timeout_s" = 0 ]; then usage; fi
exit_timeout_s="${BUILD_DESKTOP_EXIT_TIMEOUT_S:-5}"
if [[ ! "$exit_timeout_s" =~ ^[0-9]+$ ]] || [ "$exit_timeout_s" = 0 ]; then usage; fi

framebind_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$framebind_dir"
# shellcheck source=forge-pin.sh
. "$framebind_dir/scripts/forge-pin.sh"
export CARGO_INCREMENTAL=0
rel_out="target/desktop/$route"
out_dir="$framebind_dir/$rel_out"
if ! { mkdir -p "$out_dir" && rm -f "$out_dir"/*.log; } 2>/dev/null; then
  echo "error: mkdir failed ($rel_out)" >&2
  exit 2
fi
release_flag=()
if [ "$profile" = release ]; then release_flag=(--release); fi

tool_failed() {
  echo "error: ${1%%-*} failed (see $rel_out/$1.log)" >&2
  exit 2
}

check_failed() {
  echo "check failed: $1" >&2
  exit 1
}

# The verdict of a check log so far: "pass <presented>", "wait" or "fail <reason>". Only whole lines
# count. The Linux host prints with --check:
#   presented=<n>                       frames presented since start
#   rest_frames=<n> rest_cpu_ticks=<n>  frames drawn and CPU time used (clock ticks) while at rest
# Such a line in any other form fails, so an absent counter never reads as zero.
read_check_verdict() {
  local line presented=0 frames ticks
  while IFS= read -r line; do
    case "$line" in
      presented=*)
        if [[ ! "$line" =~ ^presented=([0-9]{1,18})$ ]]; then echo "fail a malformed presented line"; return; fi
        presented=$((10#${BASH_REMATCH[1]}))
        ;;
      rest_*)
        if [[ ! "$line" =~ ^rest_frames=([0-9]{1,18})\ rest_cpu_ticks=([0-9]{1,18})$ ]]; then
          echo "fail a malformed rest line"
          return
        fi
        frames=$((10#${BASH_REMATCH[1]}))
        ticks=$((10#${BASH_REMATCH[2]}))
        if [ "$presented" = 0 ]; then echo "fail a rest line before any presented frame"; return; fi
        if [ "$frames" != 0 ]; then echo "fail $frames frames at rest"; return; fi
        if [ "$ticks" != 0 ]; then echo "fail $ticks cpu ticks at rest"; return; fi
        echo "pass $presented"
        return
        ;;
    esac
  done <"$1"
  echo "wait"
}

# Whether the process $1 ends within $2 tenths of a second.
ends_within() {
  local tick=0
  while kill -0 "$1" 2>/dev/null; do
    if [ "$tick" -ge "$2" ]; then return 1; fi
    sleep 0.1
    tick=$((tick + 1))
  done
}

# Asks the process to end and kills it 2 s later.
stop_run() {
  kill "$1" 2>/dev/null || true
  if ! ends_within "$1" 20; then kill -KILL "$1" 2>/dev/null || true; fi
  wait "$1" 2>/dev/null || true
}

# Exit 0 after a pass proves that the close path ran to its end.
require_clean_exit() {
  local run_status=0
  if ! ends_within "$1" $((exit_timeout_s * 10)); then
    stop_run "$1"
    check_failed "the run passed, then did not end in $exit_timeout_s s (see $rel_out/check.log)"
  fi
  wait "$1" || run_status=$?
  if [ "$run_status" != 0 ]; then
    check_failed "the run passed, then exited $run_status instead of 0 (see $rel_out/check.log)"
  fi
}

# The gallery has an app id, so a log that says it got no folders or lost the id is a fault of the
# host.
refuse_start_faults() {
  local line
  while IFS= read -r line; do
    case "$line" in
      limit=folders | warning=AppId) check_failed "the host logged $line (see $rel_out/check.log)" ;;
    esac
  done <"$1"
}

# Runs the binary with --check and reads its log every 0.1 s until a verdict, the run's end or the
# timeout.
run_check() {
  local log="$out_dir/check.log" pid tick verdict run_status
  "$binary" --check >"$log" 2>&1 </dev/null &
  pid=$!
  tick=0
  while [ "$tick" -lt $((timeout_s * 10)) ]; do
    verdict="$(read_check_verdict "$log")"
    if [ "$verdict" != wait ]; then break; fi
    if ! kill -0 "$pid" 2>/dev/null; then
      verdict="$(read_check_verdict "$log")"
      if [ "$verdict" = wait ]; then
        run_status=0
        wait "$pid" || run_status=$?
        check_failed "the run exited $run_status with no verdict (see $rel_out/check.log)"
      fi
      break
    fi
    sleep 0.1
    tick=$((tick + 1))
  done
  case "$verdict" in
    pass\ *) require_clean_exit "$pid" ;;
    fail\ *)
      stop_run "$pid"
      check_failed "${verdict#fail } (see $rel_out/check.log)"
      ;;
    *)
      stop_run "$pid"
      check_failed "no verdict in $timeout_s s (see $rel_out/check.log)"
      ;;
  esac
  refuse_start_faults "$log"
  echo "presented=${verdict#pass }"
  echo "rest_frames=0 rest_cpu_ticks=0"
  echo "ok check"
}

# Every Rust binary of these targets needs libc.so.6, so a list without it was not read whole.
check_libraries() {
  local needed=() name allowed ok has_libc=0
  "$readelf" -d "$binary" >"$out_dir/readelf.log" 2>&1 || tool_failed readelf
  if ! command grep -q '^Dynamic section at offset ' "$out_dir/readelf.log"; then
    echo "error: readelf printed no dynamic section (see $rel_out/readelf.log)" >&2
    exit 2
  fi
  while IFS= read -r name; do needed+=("$name"); done < <(
    sed -n 's/^ *0x[0-9a-f]* (NEEDED) *Shared library: \[\(.*\)\]$/\1/p' "$out_dir/readelf.log"
  )
  for name in ${needed[@]+"${needed[@]}"}; do
    if [[ ! "$name" =~ ^[A-Za-z0-9._+-]+$ ]]; then check_failed "the binary needs a library whose name is not a plain file name"; fi
    ok=0
    for allowed in "${allowed_libraries[@]}"; do
      if [ "$name" = "$allowed" ]; then ok=1; fi
    done
    if [ "$ok" = 0 ]; then check_failed "the binary needs $name, which is not on the allowed list"; fi
    if [ "$name" = libc.so.6 ]; then has_libc=1; fi
  done
  if [ "$has_libc" = 0 ]; then
    check_failed "readelf's NEEDED list (${#needed[@]} entries) lacks libc.so.6 (see $rel_out/readelf.log)"
  fi
  echo "needs: ${needed[*]}"
  echo "ok readelf"
}

cargo_build() {
  local target_flag=()
  if [ -n "$target" ]; then target_flag=(--target "$target"); fi
  cargo build --locked -p framebind-gallery-desktop ${release_flag[@]+"${release_flag[@]}"} ${target_flag[@]+"${target_flag[@]}"}
}

# A subshell with forge's wrapper and plugin $1, without the inherited variables that would silently
# change the code forge writes.
forge_cargo_build() (
  # shellcheck disable=SC2119 # no FORGE_* name is kept, so there is none to pass
  if ! forge_unset_internal || ! forge_unset_knobs; then
    forge_unset_refusal "FORGE_ or __FORGE_"
    exit 2
  fi
  unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_RUSTFLAGS RUSTC_WORKSPACE_WRAPPER \
    CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS
  export RUSTC_WRAPPER="$framebind_dir/scripts/forge-rustc.sh" FRAMEBIND_FORGE_PLUGIN="$1" \
    CARGO_PROFILE_RELEASE_LTO=false CARGO_TARGET_DIR="$target_dir"
  cargo_build
)

# Sets target, since the wrapper picks forge by --target, and a target_dir of its own.
build_on_forge() {
  local home plugin status=0
  target="${target:-$(uname -m)-unknown-linux-gnu}"
  if ! is_forge_triple "$target"; then
    echo "error: no forge build for $target (--codegen llvm builds without forge)" >&2
    exit 2
  fi
  case "$target_dir" in /*) ;; *) target_dir="$framebind_dir/$target_dir" ;; esac
  target_dir="$target_dir/forge"
  scripts/forge-pin.sh check >"$out_dir/forge-pin.log" 2>&1 || tool_failed forge-pin
  echo "ok forge-pin"
  home="$(forge_home)"
  plugin="$(pin_required plugin)"
  forge_cargo_build "$home/$plugin" >"$out_dir/cargo.log" 2>&1 || tool_failed cargo
  scripts/forge-units.sh check "$target_dir/framebind-forge-units.log" "$target" framebind-gallery-desktop \
    "$profile" >"$out_dir/forge-units.log" 2>&1 || status=$?
  case "$status" in
    0) tail -n 1 "$out_dir/forge-units.log" ;;
    1) check_failed "a crate of the binary was not compiled by forge (see $rel_out/forge-units.log)" ;;
    *) tool_failed forge-units ;;
  esac
}

# The gallery's one-line constant $1. A constant given twice gives two lines, which no check below
# takes.
gallery_const() { sed -n "s/^const $1: &str = \"\(.*\)\";\$/\1/p" "$gallery_source"; }

# Sets title and app_id by the rules of WindowIdentity::is_title and is_app_id (framebind-host): the
# id is a file name and the title needs no escape. With .desktop an id of 247 bytes makes a file
# name of 255.
read_identity() {
  local LC_ALL=C
  title="$(gallery_const TITLE)"
  app_id="$(gallery_const APP_ID)"
  if [[ ! "$title" =~ ^[\ -~]{1,50}$ || "$title" == [@?\ ]* || "$title" == *\  || "$title" == *[\<\>\&\"\'\\]* ]]; then
    check_failed "TITLE in $gallery_source is not one line with a window title"
  fi
  if [[ ! "$app_id" =~ ^[A-Za-z][A-Za-z0-9_]*(\.[A-Za-z][A-Za-z0-9_]*)+$ || ${#app_id} -gt 247 ]]; then
    check_failed "APP_ID in $gallery_source is not one line with an app id of 247 bytes at most"
  fi
}

# $1 as the program of an Exec key: in double quotes with a backslash before each " ` $ and \, then
# each backslash doubled, as in every string of a desktop entry.
exec_value() {
  if [[ "$1" =~ ^[A-Za-z0-9/._+-]+$ ]]; then
    printf '%s\n' "$1"
  else
    printf '"%s"\n' "$(printf '%s\n' "$1" | sed -e 's/["`$\\]/\\&/g' -e 's/\\/\\\\/g')"
  fi
}

# Prints the entry of the program at $1.
desktop_entry() {
  printf '%s\n' "[Desktop Entry]" "Type=Application" "Name=$title" "Exec=$(exec_value "$1")" \
    "Icon=$app_id" "StartupWMClass=$app_id" "Terminal=false" "Categories=Development;"
}

# The file by which the session bus starts the program at $1. Fails on a path that needs an escape,
# which dbus-daemon and dbus-broker read differently.
bus_service() {
  case "$1" in *[\"\\\`\$]*) return 1 ;; esac
  printf '%s\n' "[D-BUS Service]" "Name=$app_id" "Exec=$(exec_value "$1")"
}

# Writes the share folder $1 with the entry and the bus's file of the program at $2, readable by
# every user.
write_share() {
  local entry="$1/applications/$app_id.desktop" icons="$1/icons/hicolor/scalable/apps"
  local services="$1/dbus-1/services" service
  if ! service="$(bus_service "$2")"; then
    service=
    echo "no .service file: the session bus cannot be told a path with a \", \\, \` or \$, so no tap starts the app"
  fi
  if ! { rm -rf "$1" && mkdir -p "$1/applications" "$icons" && desktop_entry "$2" >"$entry" &&
    { [ -z "$service" ] || { mkdir -p "$services" && printf '%s\n' "$service" >"$services/$app_id.service"; }; } &&
    cp crates/framebind-gallery-desktop/icon.svg "$icons/$app_id.svg" && chmod -R u=rwX,go=rX "$1"; } 2>/dev/null; then
    echo "error: cannot write the share folder $1" >&2
    exit 2
  fi
  echo "ok share"
  if command -v desktop-file-validate >/dev/null 2>&1; then
    desktop-file-validate "$entry" >"$out_dir/desktop-file-validate.log" 2>&1 ||
      check_failed "desktop-file-validate refuses the entry (see $rel_out/desktop-file-validate.log)"
    echo "ok desktop-file-validate"
  else
    echo "desktop-file-validate: not installed, not run"
  fi
}

build_linux() {
  local target_dir="${CARGO_TARGET_DIR:-$framebind_dir/target}"
  readelf="${READELF:-readelf}"
  if ! command -v "$readelf" >/dev/null 2>&1; then
    echo "error: readelf not found: the linux route runs on Linux with binutils (scripts/desktop/run-container.sh)" >&2
    exit 2
  fi
  local gallery_source=crates/framebind-gallery-desktop/src/main.rs title app_id share
  read_identity
  # Without a forge pin for this machine it builds with LLVM.
  case "${codegen:=$(pin_value codegen || echo llvm)}" in
    forge) build_on_forge ;;
    llvm) cargo_build >"$out_dir/cargo.log" 2>&1 || tool_failed cargo ;;
    *)
      echo "error: scripts/forge/pin.txt: codegen is neither forge nor llvm" >&2
      exit 2
      ;;
  esac
  echo "ok cargo"
  binary="$target_dir/${target:+$target/}$profile/framebind-gallery-desktop"
  if [ ! -f "$binary" ]; then check_failed "cargo made no binary at $binary"; fi
  check_libraries
  if [ -z "$exec_path" ]; then
    case "$binary" in /*) exec_path="$binary" ;; *) exec_path="$framebind_dir/$binary" ;; esac
    if ! is_exec_path "$exec_path"; then
      check_failed "the built program's path has a character that Exec cannot hold (--exec names another)"
    fi
  fi
  share="$(dirname "$binary")/share"
  write_share "$share" "$exec_path"
  if [ "$allow_screenshots" = 1 ]; then echo "screenshots: nothing to set on Linux"; fi
  if [ "$check" = 1 ]; then run_check; fi
  echo "share: $share"
  echo "binary: $binary"
}

check_windows() {
  local targets=(x86_64-pc-windows-msvc aarch64-pc-windows-msvc) t
  if [ -n "$target" ]; then targets=("$target"); fi
  for t in "${targets[@]}"; do
    cargo clippy --target "$t" ${release_flag[@]+"${release_flag[@]}"} "${windows_crates[@]}" --all-targets -- -D warnings \
      >"$out_dir/clippy-$t.log" 2>&1 || check_failed "clippy on $t (see $rel_out/clippy-$t.log)"
    echo "ok clippy $t"
    CLIPPY_CONF_DIR=lints cargo clippy --target "$t" ${release_flag[@]+"${release_flag[@]}"} --no-deps "${windows_crates[@]}" -- \
      -D clippy::too_many_lines -D clippy::excessive_nesting -D clippy::cognitive_complexity \
      >"$out_dir/limits-$t.log" 2>&1 || check_failed "function limits on $t (see $rel_out/limits-$t.log)"
    echo "ok limits $t"
    # The gallery turns the feature `lab` on. An app has none, so code that needs it fails only
    # here.
    cargo clippy --target "$t" ${release_flag[@]+"${release_flag[@]}"} -p framebind-desktop -- -D warnings \
      >"$out_dir/app-$t.log" 2>&1 || check_failed "an app's crates on $t (see $rel_out/app-$t.log)"
    echo "ok app $t"
  done
  if [ "$allow_screenshots" = 1 ]; then echo "screenshots: nothing to set (the windows route only type-checks)"; fi
}

# The FXC variable's path, else the newest fxc.exe of the Windows SDK for this processor, else
# nothing. The SDK's version folders sort by build.
find_fxc() {
  local arch=x64 kits dir found=""
  if [ -n "${FXC:-}" ]; then
    printf '%s\n' "$FXC"
    return
  fi
  case "$(uname -m)" in aarch64 | arm64) arch=arm64 ;; esac
  kits="${WINDOWS_KITS_BIN:-/c/Program Files (x86)/Windows Kits/10/bin}"
  for dir in "$kits"/10.*/"$arch"; do
    if [ -f "$dir/fxc.exe" ]; then found="$dir/fxc.exe"; fi
  done
  printf '%s\n' "$found"
}

build_shaders() {
  local fxc hlsl name stage profile entry
  case "$(uname -s)" in
    MINGW* | MSYS* | CYGWIN*) ;;
    *)
      echo "error: the shaders route runs on Windows, where the Windows SDK has FXC" >&2
      exit 2
      ;;
  esac
  fxc="$(find_fxc)"
  if [ -z "$fxc" ] || [ ! -f "$fxc" ]; then
    echo "error: fxc.exe not found (the Windows SDK's, or the FXC variable's)" >&2
    exit 2
  fi
  UPDATE_D3D_SHADERS=1 cargo test --locked -p framebind-render --test d3d_shaders -- --exact "$shader_test" \
    >"$out_dir/naga.log" 2>&1 || tool_failed naga
  rm -f "$shader_dir"/*.cso
  for hlsl in "$shader_dir"/*.hlsl; do
    if [ ! -f "$hlsl" ]; then check_failed "naga wrote no HLSL into $shader_dir"; fi
    name="$(basename "$hlsl" .hlsl)"
    for stage in vs ps; do
      profile="${stage}_4_0"
      entry=vs_main
      if [ "$stage" = ps ]; then entry=fs_main; fi
      (cd "$shader_dir" && "$fxc" "${fxc_flags[@]}" -T "$profile" -E "$entry" -Fo "$name.$stage.cso" "$name.hlsl") \
        >"$out_dir/fxc-$name-$stage.log" 2>&1 || tool_failed "fxc-$name-$stage"
    done
    echo "ok fxc $name"
  done
  UPDATE_D3D_BYTECODE=1 cargo test --locked -p framebind-render --test d3d_shaders -- --exact "$shader_test" \
    >"$out_dir/bytecode.log" 2>&1 || tool_failed bytecode
  cargo test --locked -p framebind-render --test d3d_shaders -- --exact "$shader_test" \
    >"$out_dir/manifest.log" 2>&1 || check_failed "the manifest test (see $rel_out/manifest.log)"
  echo "ok manifest"
  echo "written: $shader_dir/*.hlsl, *.vs.cso, *.ps.cso, manifest.txt"
}

case "$route" in
  linux) build_linux ;;
  windows) check_windows ;;
  shaders) build_shaders ;;
esac
