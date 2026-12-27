#!/usr/bin/env bash
# Checks the per-target dependency split. For each Android target, the whole
# workspace's dependency graph, with feature edges, holds no `objc2`, `objc2-*` or `block2` crate
# or feature: `framebind-render` declares those crates under `cfg(target_vendor = "apple")`, and
# this check is what keeps a change from widening that to other targets. For each iOS target
# (`aarch64-apple-ios`, `aarch64-apple-ios-macabi` for Mac Catalyst, and `aarch64-apple-ios-sim`
# and `x86_64-apple-ios` for the iOS Simulator on Apple Silicon and on Intel, all with
# `target_os = "ios"`) the graph holds no `ash` crate or feature: the Vulkan backend is declared
# under `cfg(not(target_os = "ios"))`. For each desktop target (`x86_64-pc-windows-msvc`,
# `aarch64-pc-windows-msvc`, `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`) the graph
# holds no `objc2`, `objc2-*` or `block2` crate or feature either; a Windows graph holds no
# `wayland-*`, `x11rb`, `zbus`, `accesskit_unix` or `atspi*` crate (the Linux host's), and a Linux graph no `windows` or
# `windows-*` crate except `windows-sys` and `windows-link`, which cross-platform crates may list.
# No Android or iOS graph holds a package of the desktop picture decoder (`png`, `zune-jpeg`,
# `image-webp`, `gif`): those systems decode with their own. The decoder's own crate,
# `framebind-image-decoder`, builds on every target, so these graphs are read without it. A desktop
# app without `framebind-desktop`'s default feature `pictures` has none of the four either, and one with
# it holds the decoder's crate.
#
# Usage: scripts/check-target-deps.sh
#   exit 0  no such crate for any of the ten targets
#   exit 1  a crate was found; each line names the target and the crate
#   exit 2  `cargo tree` failed for a target; the line names it, and the command to run by hand
# `--locked` keeps the check from writing Cargo.lock. The script prints fixed words, target names
# and crate names only, never cargo's own output. CARGO names another cargo (the test's stub).
set -euo pipefail

android_targets=(aarch64-linux-android x86_64-linux-android)
ios_targets=(aarch64-apple-ios aarch64-apple-ios-macabi aarch64-apple-ios-sim x86_64-apple-ios)
windows_targets=(x86_64-pc-windows-msvc aarch64-pc-windows-msvc)
linux_targets=(x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu)

framebind_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$framebind_dir"

# The crate names in a `cargo tree` listing on stdin that are Apple-only, one per line. A line is
# tree glyphs, then the crate name; a feature edge reads `<crate> feature "<name>"`.
apple_crates() {
  awk '
    { sub(/^[^[:alnum:]_]+/, "") }
    $1 ~ /^(objc2(-[[:alnum:]_]+)*|block2)$/ { print $1 }
  ' | sort -u
}

# The crate names in a `cargo tree` listing on stdin that are `ash`, one per line (same line
# format as above; `ash` itself, not a crate whose name starts with it).
ash_crates() {
  awk '
    { sub(/^[^[:alnum:]_]+/, "") }
    $1 == "ash" { print $1 }
  ' | sort -u
}

# The crate names in a `cargo tree` listing on stdin that belong to the Linux host (`wayland-*`,
# `x11rb`, `zbus`, `accesskit_unix`, `atspi*`), one per line (same line format as above).
linux_host_crates() {
  awk '
    { sub(/^[^[:alnum:]_]+/, "") }
    $1 ~ /^wayland-[[:alnum:]_-]+$/ || $1 == "x11rb" || $1 == "zbus" { print $1 }
    $1 == "accesskit_unix" || $1 ~ /^atspi(-[[:alnum:]_-]+)?$/ { print $1 }
  ' | sort -u
}

# The crate names in a `cargo tree` listing on stdin that are `windows` or `windows-*`, except
# `windows-sys` and `windows-link`, one per line (same line format as above).
windows_crates() {
  awk '
    { sub(/^[^[:alnum:]_]+/, "") }
    $1 == "windows-sys" || $1 == "windows-link" { next }
    $1 == "windows" || $1 ~ /^windows-[[:alnum:]_-]+$/ { print $1 }
  ' | sort -u
}

# The crate names in a `cargo tree` listing on stdin that are a package of the desktop picture
# decoder, one per line (same line format as above).
picture_crates() {
  awk '
    { sub(/^[^[:alnum:]_]+/, "") }
    $1 == "png" || $1 == "zune-jpeg" || $1 == "image-webp" || $1 == "gif" { print $1 }
  ' | sort -u
}

found=0
failed=0
# What `cargo tree` is asked beside the target; the phones' trees leave the decoder's crate out.
tree_args=(-e all)
# Reads the tree of target `$1` once, then for each pair of arguments after it lists the crates
# the function named first finds in that tree, and says why each is refused with the text named
# second. Sets `found` and `failed`.
check_target() {
  local target="$1" status=0 listing finder why crates crate
  shift
  # cargo's stderr is dropped on purpose: it can quote paths and environment text.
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

# Reads the tree of a desktop app with its default features for target `$1`, which has to hold the
# picture decoder. Sets `found` and `failed`.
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
# As it is by default it has one, on each desktop system.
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
echo "target deps: no objc2 or block2 crate for ${android_targets[0]}, ${android_targets[1]}, ${windows_targets[0]}, ${windows_targets[1]}, ${linux_targets[0]} or ${linux_targets[1]}, no ash crate for ${ios_targets[0]}, ${ios_targets[1]}, ${ios_targets[2]} or ${ios_targets[3]}, no wayland, x11rb, zbus, accesskit_unix or atspi crate for ${windows_targets[0]} or ${windows_targets[1]}, no windows crate but windows-sys and windows-link for ${linux_targets[0]} or ${linux_targets[1]}"
