#!/usr/bin/env bash
# Runs a command in the Linux container of the desktop checks (Podman; desktop spec section 19.3,
# D-TEST-14): it builds the image from scripts/desktop/Containerfile (Podman's cache makes a
# repeat quick), then runs the command in /work, which is framebind/ mounted read-only, under a
# headless weston (WAYLAND_DISPLAY=wayland-1) and Xvfb (DISPLAY=:99), with Vulkan on Mesa's
# lavapipe. Two places are writable: /work/target, which is framebind/target, and the Podman
# volume of Cargo's downloads. So nothing in the container changes a source file: cargo runs with
# --locked, and what a test or a script rewrites on request (UPDATE_SCENE_SET=1,
# UPDATE_PUBLIC_API=1, check-size.sh --baseline) fails there.
# Usage: scripts/desktop/run-container.sh <command> [<argument>...]
#   for example scripts/desktop/run-container.sh scripts/build-desktop.sh linux --check
#   or scripts/desktop/run-container.sh cargo test --locked --workspace
# The image's Rust toolchain, components and targets are read from rust-toolchain.toml, so the
# container builds with the same compiler as this machine. forge's version and the SHA-256 of its
# two Linux assets are read from scripts/forge/. Inside, CARGO_TARGET_DIR is
# /work/target/container (a Linux build never shares target/debug with a macOS build) and
# CARGO_INCREMENTAL=0; the crates Cargo downloads stay in the Podman volume framebind-desktop-cargo.
# TMPDIR, the tests' scratch, is /work/target/container/tmp, emptied before and after the command.
# The tests' fixture font is outside framebind/: its folder is mounted read-only where their
# relative paths lead (/website/public/pdf-fonts), when it exists.
# FRAMEBIND_RENDERER, when set, is passed in. PODMAN names another podman.
# Exit codes: the command's own; 2 a pin this script cannot read, Podman missing, framebind/target
# cannot be made, the image build failed, or weston did not start;
# 64 bad arguments.
set -euo pipefail

usage() {
  echo "usage: $0 <command> [<argument>...]" >&2
  exit 64
}

if [ $# -lt 1 ]; then usage; fi
framebind_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
toolchain_file="$framebind_dir/rust-toolchain.toml"

# The quoted words of the TOML array named $1 in the toolchain file, one array on one or more
# lines, space-separated.
toolchain_array() {
  awk -v key="$1" '
    $0 ~ "^" key " *= *\\[" { inside = 1 }
    inside {
      line = $0
      while (match(line, /"[^"]*"/)) {
        words = words (words == "" ? "" : " ") substr(line, RSTART + 1, RLENGTH - 2)
        line = substr(line, RSTART + RLENGTH)
      }
      if ($0 ~ /\]/) { inside = 0 }
    }
    END { print words }
  ' "$toolchain_file"
}

channel="$(sed -n 's/^channel = "\([0-9][0-9.]*\)"$/\1/p' "$toolchain_file")"
components="$(toolchain_array components)"
targets="$(toolchain_array targets)"
if [[ ! "$channel" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || [ -z "$targets" ] ||
  [[ ! "$components $targets" =~ ^[a-z0-9_.\ -]+$ ]]; then
  echo "error: $toolchain_file has no channel, components or targets this script reads" >&2
  exit 2
fi

# shellcheck source=../forge-pin.sh
. "$framebind_dir/scripts/forge-pin.sh"
pins="$framebind_dir/scripts/forge"
if ! forge_version="$(pin_value version)" ||
  ! forge_sha_aarch64="$(pin_value_in "$pins/pin-linux-aarch64.txt" asset_sha256)" ||
  ! forge_sha_x86_64="$(pin_value_in "$pins/pin-linux-x86_64.txt" asset_sha256)"; then
  echo "error: scripts/forge/ has no version or Linux asset_sha256" >&2
  exit 2
fi

podman="${PODMAN:-podman}"
if ! command -v "$podman" >/dev/null 2>&1; then
  echo "error: podman not found: install Podman first (desktop spec question 39)" >&2
  exit 2
fi
if ! mkdir -p "$framebind_dir/target" 2>/dev/null; then
  echo "error: mkdir failed (target)" >&2
  exit 2
fi
image="framebind-desktop:$channel"
"$podman" build --tag "$image" \
  --build-arg "RUST_TOOLCHAIN=$channel" \
  --build-arg "RUST_COMPONENTS=$components" \
  --build-arg "RUST_TARGETS=$targets" \
  --build-arg "FORGE_VERSION=$forge_version" \
  --build-arg "FORGE_SHA256_AARCH64=$forge_sha_aarch64" \
  --build-arg "FORGE_SHA256_X86_64=$forge_sha_x86_64" \
  --file "$framebind_dir/scripts/desktop/Containerfile" "$framebind_dir/scripts/desktop" >&2 ||
  {
    echo "error: podman build failed" >&2
    exit 2
  }

# Inside the container: weston and Xvfb in the background, stopped when the command ends; the
# command runs with their displays.
# shellcheck disable=SC2016 # expanded inside the container
session='
set -euo pipefail
export XDG_RUNTIME_DIR=/tmp/runtime
mkdir -p -m 0700 "$XDG_RUNTIME_DIR"
rm -rf "$TMPDIR"
mkdir -p "$TMPDIR"
weston --backend=headless --socket=wayland-1 >/tmp/weston.log 2>&1 &
weston_pid=$!
Xvfb :99 -nolisten tcp >/tmp/xvfb.log 2>&1 &
xvfb_pid=$!
trap "kill $weston_pid $xvfb_pid 2>/dev/null || true; rm -rf \"$TMPDIR\"" EXIT
for _ in $(seq 100); do
  if [ -S "$XDG_RUNTIME_DIR/wayland-1" ]; then break; fi
  sleep 0.1
done
if [ ! -S "$XDG_RUNTIME_DIR/wayland-1" ]; then
  echo "error: weston did not start in 10 s" >&2
  exit 2
fi
export WAYLAND_DISPLAY=wayland-1 DISPLAY=:99
"$@"
'
env_args=(--env CARGO_TARGET_DIR=/work/target/container --env CARGO_INCREMENTAL=0
  --env TMPDIR=/work/target/container/tmp)
if [ -n "${FRAMEBIND_RENDERER:-}" ]; then env_args+=(--env "FRAMEBIND_RENDERER=$FRAMEBIND_RENDERER"); fi
volumes=(--volume "$framebind_dir:/work:ro" --volume "$framebind_dir/target:/work/target:rw")
font_folder=website/public/pdf-fonts
if [ -d "$framebind_dir/../$font_folder" ]; then
  volumes+=(--volume "$(cd "$framebind_dir/../$font_folder" && pwd):/$font_folder:ro")
fi
"$podman" run --rm --security-opt label=disable "${volumes[@]}" \
  --volume framebind-desktop-cargo:/usr/local/cargo/registry \
  --workdir /work "${env_args[@]}" \
  "$image" bash -c "$session" bash "$@"
