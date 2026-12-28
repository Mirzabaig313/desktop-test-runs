#!/usr/bin/env bash
# Checks which crates each target's dependency graph holds, feature edges included:
# - Android: no `objc2`, `objc2-*` or `block2`
# - iOS, Mac Catalyst and the simulators: no `ash`
# - Windows: none of the Apple crates, no `wayland-*`, `x11rb` or `zbus`
# - Linux: none of the Apple crates, no `windows` or `windows-*` except `windows-sys` and
#   `windows-link`, which cross-platform crates may list
# - Android and iOS: no package of the desktop picture decoder (`png`, `zune-jpeg`, `image-webp`,
#   `gif`); a desktop app has it only with `framebind-desktop`'s default feature `pictures`
#
# Usage: scripts/check-target-deps.sh
# Exit codes: 0 clean, 1 a crate was found (one line each), 2 `cargo tree` failed for a target. It
# prints target and crate names only, never cargo's own output. CARGO names another cargo.
set -euo pipefail

android_targets=(aarch64-linux-android x86_64-linux-android)
ios_targets=(aarch64-apple-ios aarch64-apple-ios-macabi aarch64-apple-ios-sim x86_64-apple-ios)
windows_targets=(x86_64-pc-windows-msvc aarch64-pc-windows-msvc)
linux_targets=(x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu)

framebind_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$framebind_dir"

# The Apple crates in a `cargo tree` listing on stdin, one per line. A line is tree glyphs, then the
# crate name; a feature edge reads `<crate> feature "<name>"`.
apple_crates() {
  awk '
    { sub(/^[^[:alnum:]_]+/, "") }
    $1 ~ /^(objc2(-[[:alnum:]_]+)*|block2)$/ { print $1 }
  ' | sort -u
}

# `ash` itself, not a crate whose name starts with it.
ash_crates() {
  awk '
    { sub(/^[^[:alnum:]_]+/, "") }
    $1 == "ash" { print $1 }
  ' | sort -u
}

# The Linux host's crates.
linux_host_crates() {
  awk '
    { sub(/^[^[:alnum:]_]+/, "") }
    $1 ~ /^wayland-[[:alnum:]_-]+$/ || $1 == "x11rb" || $1 == "zbus" { print $1 }
  ' | sort -u
}

# `windows` and `windows-*`, except the two that cross-platform crates may list.
windows_crates() {
  awk '
    { sub(/^[^[:alnum:]_]+/, "") }
    $1 == "windows-sys" || $1 == "windows-link" { next }
    $1 == "windows" || $1 ~ /^windows-[[:alnum:]_-]+$/ { print $1 }
  ' | sort -u
}

# The packages of the desktop picture decoder.
picture_crates() {
  awk '
    { sub(/^[^[:alnum:]_]+/, "") }
    $1 == "png" || $1 == "zune-jpeg" || $1 == "image-webp" || $1 == "gif" { print $1 }
  ' | sort -u
}

found=0
failed=0
tree_args=(-e all)
# check_target <target> [<finder> <why>]...: reads the target's tree once and reports each crate a
# finder lists, with the reason. Sets `found` and `failed`.
check_target() {
  local target="$1" status=0 listing finder why crates crate
  shift
  # cargo's stderr can quote paths and environment text.
  listing="$("${CARGO:-cargo}" tree --locked --target "$target" "${tree_args[@]}" 2>/dev/null)" || status=$?
  if [ "$status" -ne 0 ]; then
    echo "error: $target: cargo tree failed; run it by hand: cargo tree --locked --target $target ${tree_args[*]}" >&2
    failed=1
    return 0
  fi
  while [ "$#" -ge 2 ]; do
    finder="$1"
    why="$2"
    shift 2
    crates="$(printf '%s\n' "$listing" | "$finder")"
    if [ -n "$crates" ]; then
      while IFS= read -r crate; do
        echo "error: $target: depends on $crate; $why" >&2
      done <<<"$crates"
      found=1
    fi
  done
}

# Fails unless a desktop app with default features holds the picture decoder on target `$1`.
require_decoder() {
  local target="$1" status=0 listing
  listing="$("${CARGO:-cargo}" tree --locked --target "$target" -e normal -p framebind-desktop 2>/dev/null)" || status=$?
  if [ "$status" -ne 0 ]; then
    echo "error: $target: cargo tree failed; run it by hand: cargo tree --locked --target $target -e normal -p framebind-desktop" >&2
    failed=1
  elif ! grep -q 'framebind-image-decoder v' <<<"$listing"; then
    echo "error: $target: no framebind-image-decoder; a desktop app decodes pictures by default" >&2
    found=1
  fi
}

apple_why='Apple-only crates stay under cfg(target_vendor = "apple")'
picture_why='only framebind-image-decoder uses the picture packages, on Linux and Windows'
no_pictures_why='a desktop app without the feature pictures links no decoder'

tree_args=(-e all --workspace --exclude framebind-image-decoder)
for target in "${android_targets[@]}"; do
  check_target "$target" apple_crates "$apple_why" picture_crates "$picture_why"
done
for target in "${ios_targets[@]}"; do
  check_target "$target" ash_crates 'the Vulkan backend stays under cfg(not(target_os = "ios"))' \
    picture_crates "$picture_why"
done
tree_args=(-e all)
for target in "${windows_targets[@]}"; do
  check_target "$target" apple_crates "$apple_why" \
    linux_host_crates 'the Linux host'"'"'s crates stay under cfg(target_os = "linux")'
done
for target in "${linux_targets[@]}"; do
  check_target "$target" apple_crates "$apple_why" \
    windows_crates 'Windows crates other than windows-sys and windows-link stay under cfg(target_os = "windows")'
done
for target in "${windows_targets[@]}" "${linux_targets[@]}"; do
  require_decoder "$target"
done
# An app built with `default-features = false` on `framebind-desktop` has no decoder.
tree_args=(-e normal -p framebind-desktop --no-default-features)
for target in "${windows_targets[@]}" "${linux_targets[@]}"; do
  check_target "$target" picture_crates "$no_pictures_why"
done

if [ "$failed" -ne 0 ]; then exit 2; fi
if [ "$found" -ne 0 ]; then exit 1; fi
echo "target deps: no objc2 or block2 crate for ${android_targets[0]}, ${android_targets[1]}, ${windows_targets[0]}, ${windows_targets[1]}, ${linux_targets[0]} or ${linux_targets[1]}, no ash crate for ${ios_targets[0]}, ${ios_targets[1]}, ${ios_targets[2]} or ${ios_targets[3]}, no wayland, x11rb or zbus crate for ${windows_targets[0]} or ${windows_targets[1]}, no windows crate but windows-sys and windows-link for ${linux_targets[0]} or ${linux_targets[1]}, no picture package for an Android or iOS target or in a desktop app without the feature pictures, and the decoder in one with it"
