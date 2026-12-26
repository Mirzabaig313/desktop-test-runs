#!/usr/bin/env bash
# Tests that build-apple.sh keeps the folder paths of whoever builds out of the app, on the stub tools
# of build-apple-test-support.sh: the flags that give the folders neutral names, their place among the
# caller's own rustflags, and the check of the finished bundle.
# Usage: scripts/build-apple-paths-test.sh (exits non-zero when a case fails)
set -euo pipefail

# shellcheck source=build-apple-test-support.sh
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/build-apple-test-support.sh"

# A builder whose home folder has a space in its name. The tree is outside it.
unset CARGO_HOME RUSTUP_HOME
export HOME="$work/Some Body"
mkdir -p "$HOME"
us=$'\037'
routes="catalyst mac ipa sim"

# The arguments of each cargo call, one call a line.
cargo_lines() { printf '%s\n' "$all_calls" | awk -F'|' '$1 == "cargo"' | cut -d'|' -f5-; }
# The CARGO_ENCODED_RUSTFLAGS that the cargo call for target $1 saw.
encoded_for() {
  printf '%s\n' "$rustflags" | awk -F'|' -v t="$1" '$1 == "cargo" && index(" " $7 " ", " --target " t " ") { print $3 }'
}

# --- the flags of each cargo call ---------------------------------------------------------------------
for codegen_arg in llvm forge; do
  for route in $routes; do
    use_route "$route"
    label="flags, $route on $codegen_arg"
    run "$route" --release --codegen "$codegen_arg"
    expect_status "$label" 0
    while IFS= read -r line; do
      for want in "$HOME/.cargo=/cargo" "$HOME/.rustup=/rustup" "$fb=/src" "$HOME=/home"; do
        if [[ "$line" != *"--config build.rustflags=["*"\"--remap-path-prefix=$want\""* ]]; then fail "$label: a cargo call has no '$want' ($line)"; fi
      done
      # rustc takes the last of the prefixes that fit, so the home folder comes before those in it.
      if [[ "$line" != *"$HOME=/home"*"$HOME/.rustup=/rustup"*"$HOME/.cargo=/cargo"* ]]; then fail "$label: the home folder is not first ($line)"; fi
    done < <(cargo_lines)
  done
done

# Folders of the caller's own: cargo's, rustup's and the target folder.
use_route ipa
export CARGO_HOME="$work/a \"b\\c" RUSTUP_HOME="$work/ru" CARGO_TARGET_DIR="$work/elsewhere"
run ipa
unset CARGO_HOME RUSTUP_HOME CARGO_TARGET_DIR
expect_status "own folders" 0
for want in "$work/a \\\"b\\\\c=/cargo" "$work/ru=/rustup" "$work/elsewhere=/target"; do
  if [[ "$(cargo_lines)" != *"\"--remap-path-prefix=$want\""* ]]; then fail "own folders: no '$want' ($(cargo_lines))"; fi
done
rm -rf "$work/elsewhere"
use_route ipa
export CARGO_HOME="$work/a"$'\n'"b"
run ipa
unset CARGO_HOME
expect_status "a newline in a folder" 2
expect_err "a newline in a folder" "a folder of this build has a control character in its name"
expect_one_line "a newline in a folder"

# --- beside the caller's flags --------------------------------------------------------------------------
# Cargo takes one source of rustflags: CARGO_ENCODED_RUSTFLAGS, else RUSTFLAGS, else the target's, else
# the build's, of the last two the variable and the config files joined. The flags go where the
# caller's are, so both hold.
path_flag="--remap-path-prefix=$HOME/.cargo=/cargo"
target=aarch64-apple-ios
use_route ipa
export RUSTFLAGS=" -Cone  -Ctwo=a "
run ipa
expect_status "RUSTFLAGS" 0
if [[ "$(encoded_for $target)" != "-Cone$us-Ctwo=a$us"*"$path_flag"* ]]; then fail "RUSTFLAGS: cargo saw '$(encoded_for $target)'"; fi
export CARGO_ENCODED_RUSTFLAGS="--cfg${us}a b"
run ipa
expect_status "CARGO_ENCODED_RUSTFLAGS" 0
if [[ "$(encoded_for $target)" != "--cfg${us}a b$us"*"$path_flag"* ]]; then fail "CARGO_ENCODED_RUSTFLAGS: cargo saw '$(encoded_for $target)'"; fi
# Set and empty, they still hide the other sources.
export CARGO_ENCODED_RUSTFLAGS=""
run ipa
expect_status "an empty CARGO_ENCODED_RUSTFLAGS" 0
if [[ "$(encoded_for $target)" != --remap-path-prefix=*"$path_flag"* || "$(encoded_for $target)" == *-Cone* ]]; then fail "an empty CARGO_ENCODED_RUSTFLAGS: cargo saw '$(encoded_for $target)'"; fi
unset CARGO_ENCODED_RUSTFLAGS
# A forge call gets none of the caller's variables, so its flags come by --config.
run ipa --codegen forge
expect_status "RUSTFLAGS on forge" 0
if [ "$(encoded_for $target)" != unset ] || [[ "$(cargo_lines)" != *"--config build.rustflags=["*"$path_flag"* ]]; then fail "RUSTFLAGS on forge: '$(encoded_for $target)', $(cargo_lines)"; fi
# A measure build's flag is beside them too.
printf 'pem\n' >"$work/lab.pem"
run ipa --lab-https-ca "$work/lab.pem"
expect_status "RUSTFLAGS in a measure build" 0
if [[ "$(encoded_for $target)" != "-Cone$us"*"$us--cfg${us}framebind_lab"* ]]; then fail "RUSTFLAGS in a measure build: cargo saw '$(encoded_for $target)'"; fi
unset RUSTFLAGS

export CARGO_TARGET_AARCH64_APPLE_IOS_RUSTFLAGS=-Cthree
run ipa
expect_status "the target's variable" 0
if [[ "$(cargo_lines)" != *"--config target.$target.rustflags=["*"$path_flag"* || "$(cargo_lines)" == *"build.rustflags"* ]]; then fail "the target's variable: $(cargo_lines)"; fi
run ipa --codegen forge
expect_status "the target's variable on forge" 0
if [[ "$(cargo_lines)" != *"--config build.rustflags=["*"$path_flag"* ]]; then fail "the target's variable on forge: $(cargo_lines)"; fi
unset CARGO_TARGET_AARCH64_APPLE_IOS_RUSTFLAGS

# The config files: this folder's, those above it, and the one in cargo's home.
try_config() {
  local label="$1" file="$2" text="$3" want="$4"
  mkdir -p "$(dirname "$file")"
  printf '%b\n' "$text" >"$file"
  run ipa
  expect_status "$label" 0
  if [[ "$(cargo_lines)" != *"--config $want.rustflags=["*"$path_flag"* ]]; then fail "$label: not beside $want.rustflags ($(cargo_lines))"; fi
  rm "$file"
}
try_config "a [target] in the tree" "$fb/.cargo/config.toml" "[target.$target]\nrustflags = [\"-Cx\"]" "target.$target"
try_config "a [target.cfg] above the tree" "$work/.cargo/config.toml" "[target.'cfg(unix)']\nrustflags = \"-Cx\"" "target.$target"
try_config "a dotted target in cargo's home" "$HOME/.cargo/config" "target.$target.rustflags = [\"-Cx\"]" "target.$target"
try_config "a [build]" "$fb/.cargo/config.toml" "[build]\nrustflags = [\"-Cx\"]" build
try_config "a target with no rustflags" "$fb/.cargo/config.toml" "[target.$target]\nlinker = \"x\" # rustflags\n[profile.dev]\ndebug = 1" build
# With both, which of them cargo takes depends on the target: refused, so none is lost unseen.
printf '[build]\nrustflags = ["-Cx"]\n[target.%s]\nrustflags = ["-Cy"]\n' "cfg(windows)" >"$fb/.cargo/config.toml"
run ipa
expect_status "both in the config files" 2
expect_one_line "both in the config files"
expect_err "both in the config files" "cargo's config files set rustflags for a target and for every build"
rm "$fb/.cargo/config.toml"

# --- swiftc and the linker --------------------------------------------------------------------------------
for route in $routes twin twin-mac twin-ipa twin-sim; do
  use_route "$route"
  case "$route" in
    twin-mac) export OTOOL_FIXTURE="$fixtures/otool-macos-pass.txt" ;;
    twin-ipa) export OTOOL_FIXTURE="$ios_otool" ;;
    twin-sim) export OTOOL_FIXTURE="$sim_otool" ;;
  esac
  run "$route"
  expect_status "swiftc, $route" 0
  if ! printf '%s\n' "$out" | command grep -qx "ok paths"; then fail "swiftc, $route: no 'ok paths' ($out)"; fi
  for file in "$STUB_LOG"/swiftc-args.*; do
    for want in -enable-upcoming-feature ConciseMagicFile -file-prefix-map "$fb=/src"; do
      if ! has_line "$file" "$want"; then fail "swiftc, $route: $(basename "$file") has no '$want'"; fi
    done
    # A debug build writes a source's path as it was given into some code, whatever the flags say.
    if command grep -q '^/.*[.]swift$' "$file"; then fail "swiftc, $route: $(basename "$file") has a source with its folder"; fi
    # The linker writes the path of the Rust archive for a debugger, less this folder.
    if [[ "$route" != twin* ]] && { ! has_line "$file" -oso_prefix || ! has_line "$file" "$fb/target/"; }; then fail "swiftc, $route: $(basename "$file") has no -oso_prefix"; fi
  done
done

# --- the finished bundle ------------------------------------------------------------------------------------
# A folder of the builder's in any file fails the route before the app's signature. One line names the
# file, and nothing the script prints names the folder.
expect_leak() {
  local label="$1" route="$2" want="$3" app="$4"
  expect_status "$label" 1
  expect_one_line "$label"
  expect_err "$label" "check failed: $route: $want holds a folder path of whoever built it"
  if [[ "$out$err" == *"$LEAK"* || "$out$err" == *"$work"* ]]; then fail "$label: the output names a folder ($out$err)"; fi
  if printf '%s\n' "$calls" | command grep -qE -- "^codesign\|.*--sign .*/$app\$"; then fail "$label: the app was signed"; fi
  if [ -e "$ipa_file" ] || [ -e "$sim_zip" ]; then fail "$label: the app was packed"; fi
}
app="Framebind Gallery.app"
# Each folder, in the executable of each route (the slices of sim in turn).
for entry in "catalyst|FramebindGallery|Contents/MacOS/FramebindGallery" "mac|FramebindGallery|Contents/MacOS/FramebindGallery" \
  "ipa|FramebindGallery|FramebindGallery" "sim|FramebindGallery-arm64|FramebindGallery" "sim|FramebindGallery-x86_64|FramebindGallery"; do
  route="${entry%%|*}" rest="${entry#*|}"
  for folder in "$HOME" "$HOME/.cargo/registry" "$fb/crates"; do
    use_route "$route"
    export LEAK="$folder/x.rs" LEAK_IN="${rest%%|*}"
    run "$route"
    expect_leak "leak of ${folder#"$work"/}, ${entry%|*}" "$route" "${rest#*|}" "$app"
  done
done
# Folders outside the home folder, a home folder as a file URL writes it, and the folder itself.
use_route ipa
for entry in "CARGO_HOME|$work/ch|$work/ch/registry/x.rs" "RUSTUP_HOME|$work/ru|$work/ru/toolchains/x.rs" \
  "CARGO_TARGET_DIR|$work/elsewhere|$work/elsewhere/debug/x.o" "HOME|$HOME|file://${HOME// /%20}/x.swift" "HOME|$HOME|$HOME"; do
  rest="${entry#*|}"
  export LEAK="${rest#*|}" LEAK_IN=FramebindGallery
  kept_home="$HOME"
  export "${entry%%|*}=${rest%%|*}"
  run ipa
  expect_leak "leak of ${entry%%|*}, ${LEAK#"$work"/}" ipa FramebindGallery "$app"
  export HOME="$kept_home"
  unset CARGO_HOME RUSTUP_HOME CARGO_TARGET_DIR
done
rm -rf "$work/elsewhere"
# The other files: the extension, the compiled catalog and an asset.
for route in ipa sim; do
  use_route "$route"
  export LEAK="$HOME/x.swift" LEAK_IN=FramebindLiveUpdate-arm64
  run "$route"
  expect_leak "leak in the extension, $route" "$route" PlugIns/FramebindLiveUpdate.appex/FramebindLiveUpdate "$app"
done
export LEAK="$HOME/x.swift" LEAK_IN=FramebindLiveUpdate-x86_64
run sim
expect_leak "leak in the extension's x86_64 slice" sim PlugIns/FramebindLiveUpdate.appex/FramebindLiveUpdate "$app"
use_route mac
export LEAK="$HOME/x.png" LEAK_IN=Assets.car
run mac
expect_leak "leak in the catalog" mac Contents/Resources/Assets.car "$app"
use_route catalyst
export LEAK="$HOME/x"
mkdir -p "$work/notes/a b"
printf 'see %s\n' "$LEAK" >"$work/notes/a b/n.txt"
run catalyst --assets "$work/notes"
expect_leak "leak in an asset" catalyst "Contents/Resources/assets/a b/n.txt" "$app"
use_route twin-ipa
export OTOOL_FIXTURE="$ios_otool" LEAK="$fb/benchmarks/x.swift" LEAK_IN=FramebindSwiftUITwin
run twin-ipa
expect_leak "leak in the twin" twin-ipa FramebindSwiftUITwin "Framebind SwiftUI Twin.app"
# A home folder with a short name is looked for as a folder: another word that begins with it passes.
use_route ipa
kept_home="$HOME"
export HOME=/root LEAK=/rootless/x LEAK_IN=FramebindGallery
run ipa
expect_status "a word that begins as the home folder" 0
export LEAK=/root/x
run ipa
expect_leak "leak of a short home folder" ipa FramebindGallery "$app"
export HOME="$kept_home"
reset_stubs

if [ "$failures" -ne 0 ]; then
  echo "$failures case(s) failed" >&2
  exit 1
fi
echo "build-apple-paths-test.sh: all cases pass"
