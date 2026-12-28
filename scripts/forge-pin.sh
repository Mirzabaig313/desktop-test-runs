#!/usr/bin/env bash
# Checks or installs the pinned release of forge, the rustc codegen backend of the arm64 Android,
# Apple and Linux builds. The pins are scripts/forge/pin.txt and, on Linux, pin-linux-<machine>.txt.
#
#   scripts/forge-pin.sh check     the installed plugin is the pinned one
#   scripts/forge-pin.sh install   downloads, verifies and installs the pinned release; runs no
#                                  rustup and changes no PATH or profile
#
# forge is in $FORGE_HOME, else ~/.forge. A command named forge on PATH can be another program, so
# none is run. Other scripts source this file for the pin's values and the forge triples.
# Exit codes: 0 passed, 2 a check failed (one line names it), 64 bad arguments.
set -euo pipefail

forge_scripts_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
forge_framebind_dir="$(cd "$forge_scripts_dir/.." && pwd)"
forge_pin_file="$forge_scripts_dir/forge/pin.txt"
forge_signers_file="$forge_scripts_dir/forge/allowed_signers"
forge_release_url=https://github.com/0xtlt/forge/releases/download
# The targets forge compiles. Every other target is built with LLVM.
forge_triples="aarch64-linux-android aarch64-apple-ios aarch64-apple-ios-sim aarch64-apple-ios-macabi aarch64-apple-darwin aarch64-unknown-linux-gnu x86_64-unknown-linux-gnu"
# "Darwin arm64", "Linux aarch64" or "Linux x86_64".
forge_machine="$(uname -sm)"

# The file that holds key $1. On Linux the values that differ between machines, codegen among them,
# are in the machine's own file. A Linux machine without one has no value for them, never the Mac's.
machine_pin_file() {
  case "$forge_machine:$1" in
    "Linux "*:asset | "Linux "*:asset_sha256 | "Linux "*:plugin | "Linux "*:plugin_sha256 | "Linux "*:rustc_driver | \
      "Linux "*:codegen)
      printf '%s' "$forge_scripts_dir/forge/pin-linux-${forge_machine#Linux }.txt"
      ;;
    *) printf '%s' "$forge_pin_file" ;;
  esac
}

# The value of key $2 in pin file $1. Fails when no line holds the key.
pin_value_in() {
  [ -f "$1" ] || return 1
  awk -v k="$2" '
    /^#/ { next }
    index($0, k "=") == 1 { print substr($0, length(k) + 2); found = 1; exit }
    END { exit !found }' "$1"
}

# The pin's value of key $1 on this machine. Fails when no line holds the key.
pin_value() { pin_value_in "$(machine_pin_file "$1")" "$1"; }

is_forge_triple() {
  case " $forge_triples " in
    *" $1 "*) [ -n "$1" ] ;;
    *) return 1 ;;
  esac
}

# forge's heap2stack pass moves small heap blocks to the stack and deletes their free, so a secret
# in one would never be wiped. Every forge build turns the pass off through FORGE_OPT_DISABLE, a
# comma-separated list of pass names.
forge_flags_file=framebind-forge-flags

# Prints the FORGE_OPT_DISABLE value $1 with heap2stack in it. Fails on a character other than a-z,
# 0-9, _ and the comma, since the value goes into the units log and the flags marker.
forge_opt_disable() {
  # bash 3.2 lets capitals through [a-z] in a UTF-8 locale.
  local LC_ALL=C
  case "$1" in
    *[!a-z0-9_,]*) return 1 ;;
  esac
  case ",$1," in
    *,heap2stack,*) printf '%s' "$1" ;;
    ,,) printf heap2stack ;;
    *) printf '%s,heap2stack' "${1%,}" ;;
  esac
}

# Unsets every exported variable whose name starts with $1, except the other arguments. Prints
# nothing and fails on a name that is no shell identifier (__FORGE_A.B): bash 3.2 lists it, cannot
# unset it and passes it on. The caller then stops without naming the variable.
forge_unset_inherited() {
  local prefix="$1" name failed=0
  shift
  for name in $(compgen -e); do
    case "$name" in
      "$prefix"*)
        case " $* " in
          *" $name "*) ;;
          *) unset "$name" 2>/dev/null || failed=1 ;;
        esac
        ;;
    esac
  done
  return "$failed"
}

# Variables that start with __FORGE_ are forge's internal switches. __FORGE_LLVM_CODEGEN=1 silently
# hands the whole crate to LLVM while the units log still says forge.
forge_unset_internal() { forge_unset_inherited __FORGE_; }

# Many of forge's own settings (FORGE_OPT, FORGE_LTO) silently change the code it writes, and no log
# records them. $@ names the ones the caller reads itself.
forge_unset_knobs() { forge_unset_inherited FORGE_ "$@"; }

# The message for a variable that cannot be unset.
forge_unset_refusal() {
  printf 'an inherited variable whose name starts with %s cannot be unset: remove it' "$1"
}

# The pin's plugin_sha256, or a failure when it is not 64 lowercase hexadecimal digits.
forge_pinned_plugin_hash() {
  local hash LC_ALL=C
  hash="$(pin_value plugin_sha256)" || return 1
  case "$hash" in
    *[!0-9a-f]*) return 1 ;;
  esac
  [ "${#hash}" -eq 64 ] || return 1
  printf '%s' "$hash"
}

# Compares the flags marker of target folder $1 with line $2: "same", "other", "none" (no marker) or
# "unreadable".
forge_flags_state() {
  local marker="$1/$forge_flags_file" got
  if [ ! -f "$marker" ]; then
    echo none
    return
  fi
  if [ ! -r "$marker" ] || ! got="$(<"$marker")" 2>/dev/null; then
    echo unreadable
    return
  fi
  if [ "$got" = "$2" ]; then echo same; else echo other; fi
}

# Why the marker of target folder $1 differs from "FORGE_OPT_DISABLE=$2 plugin_sha256=<hash>":
# "plugin" for the same flags with another hash or none, else "flags".
forge_marker_difference() {
  local got
  got="$(<"$1/$forge_flags_file")"
  if [ "${got%% *}" = "FORGE_OPT_DISABLE=$2" ]; then echo plugin; else echo flags; fi
}

# Ties target folder $1 to the flags line $2 through a marker file, since cargo rebuilds nothing
# when only an environment variable changes. The command "$3 $1" tells whether the folder holds
# forge output. Returns
#   0  the marker holds $2, or the folder had neither marker nor forge output and is now marked
#   1  the marker holds other flags
#   2  forge output and no marker
#   3  the marker cannot be written
#   4  the marker cannot be read
# Parallel first calls are safe: the marker is a hard link of a finished file, so it appears whole
# or not at all, and the loser reads the winner's. A caller writes forge output only after a 0, so
# output without a marker is looked at once more before 2.
forge_flags_tie() {
  local dir="$1" line="$2" held="$3" state part
  state="$(forge_flags_state "$dir" "$line")"
  [ "$state" != unreadable ] || return 4
  if [ "$state" = none ]; then
    if "$held" "$dir"; then
      state="$(forge_flags_state "$dir" "$line")"
      [ "$state" != none ] || return 2
    else
      part="$dir/$forge_flags_file.$$"
      if ! { printf '%s\n' "$line" >"$part"; } 2>/dev/null; then
        rm -f "$part" 2>/dev/null || true
        return 3
      fi
      ln "$part" "$dir/$forge_flags_file" 2>/dev/null || true
      rm -f "$part"
      state="$(forge_flags_state "$dir" "$line")"
      [ "$state" != none ] || return 3
    fi
  fi
  [ "$state" != unreadable ] || return 4
  [ "$state" = same ] || return 1
}

# Whether folder $1 holds any file. Only forge writes to forge-test-host.sh's target folder.
forge_folder_has_files() {
  [ -d "$1" ] && [ -n "$(ls -A "$1")" ]
}

# The crates of llvm_units in pin.txt, separated by commas.
llvm_units() {
  local units
  units="$(pin_value llvm_units)" || return 1
  printf '%s' "${units// /}"
}

pin_fail() {
  echo "forge-pin: $1" >&2
  exit 2
}

# The value of key $1. Stops the script when it is absent or empty.
pin_required() {
  local value file
  file="$(machine_pin_file "$1")"
  file="${file##*/}"
  value="$(pin_value "$1")" || pin_fail "$file has no $1 line"
  [ -n "$value" ] || pin_fail "$file has no value for $1"
  printf '%s' "$value"
}

forge_home() {
  local home="${FORGE_HOME:-${HOME:-}/.forge}"
  case "$home" in
    /?*) printf '%s' "$home" ;;
    *) pin_fail "FORGE_HOME is not an absolute path" ;;
  esac
}

# The SHA-256 of file $1. Debian's slim image has no shasum.
sha256_of() {
  if command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{ print $1 }'
  else
    sha256sum "$1" | awk '{ print $1 }'
  fi
}

# The string value of key $1 in the JSON file $2, which has one key a line.
json_string() {
  sed -n "s/^[[:space:]]*\"$1\"[[:space:]]*:[[:space:]]*\"\\([^\"]*\\)\".*/\\1/p" "$2" | head -1
}

# Refuses path $1 (called $2) unless the user or root owns it and no one else can write it. forge
# applies the same rule before it loads its plugin, but rustc does not.
check_safe() {
  local owner_mode uid mode
  if stat -c '%u' / >/dev/null 2>&1; then
    owner_mode="$(stat -c '%u %a' "$1")"
  else
    owner_mode="$(stat -f '%u %Lp' "$1")"
  fi
  uid="${owner_mode%% *}"
  mode="${owner_mode#* }"
  if [ "$uid" != "$(id -u)" ] && [ "$uid" != 0 ]; then
    pin_fail "$2 is owned by another user"
  fi
  if [ $((8#$mode & 8#022)) -ne 0 ]; then
    pin_fail "$2 is writable by its group or others"
  fi
}

# The plugin file $1 and every folder above it pass check_safe.
check_plugin_path() {
  local dir
  [ ! -L "$1" ] || pin_fail "the plugin is a symbolic link: $1"
  [ -f "$1" ] || pin_fail "no plugin at $1"
  check_safe "$1" "the plugin"
  dir="$(cd "$(dirname "$1")" && pwd -P)"
  while :; do
    check_safe "$dir" "the folder $dir above the plugin"
    [ "$dir" != / ] || break
    dir="$(dirname "$dir")"
  done
}

# manifest.json $1 names the pinned version and commit.
check_manifest() {
  local version
  [ -f "$1" ] || pin_fail "no manifest.json beside the plugin's folder"
  version="$(json_string version "$1")"
  if [ "$version" != "v$(pin_required version)" ] && [ "$version" != "$(pin_required version)" ]; then
    pin_fail "manifest.json's version is not the pin's version"
  fi
  [ "$(json_string git_sha "$1")" = "$(pin_required commit)" ] ||
    pin_fail "manifest.json's git_sha is not the pin's commit"
}

# The workspace's rustc is the pinned one, and its sysroot holds the driver the plugin links.
check_rustc() {
  local vv sysroot driver
  vv="$(cd "$forge_framebind_dir" && rustc -vV 2>/dev/null)" || pin_fail "rustc -vV failed in the workspace"
  grep -qx "commit-hash: $(pin_required rustc_commit)" <<<"$vv" ||
    pin_fail "rustc -vV in the workspace is not the pin's rustc_commit"
  sysroot="$(cd "$forge_framebind_dir" && rustc --print sysroot 2>/dev/null)" ||
    pin_fail "rustc --print sysroot failed in the workspace"
  driver="$(pin_required rustc_driver)"
  [ -f "$sysroot/lib/$driver" ] || pin_fail "the sysroot of the workspace's rustc has no $driver"
}

cmd_check() {
  local home plugin marker
  home="$(forge_home)"
  plugin="$home/$(pin_required plugin)"
  check_plugin_path "$plugin"
  [ "$(sha256_of "$plugin")" = "$(pin_required plugin_sha256)" ] ||
    pin_fail "the plugin's SHA-256 is not the pin's plugin_sha256"
  check_manifest "$home/manifest.json"
  # `forge setup` writes the plugin's rustc -vV here, and forge matches the toolchain by it.
  marker="${plugin%.*}.rustc-version"
  [ -f "$marker" ] || pin_fail "no marker of the plugin's rustc beside the plugin"
  if ! grep -qx "release: $(pin_required rustc)" "$marker" ||
    ! grep -qx "commit-hash: $(pin_required rustc_commit)" "$marker"; then
    pin_fail "the marker beside the plugin does not name the pin's rustc and rustc_commit"
  fi
  check_rustc
  echo "forge-pin: forge $(pin_required version) checked: $plugin"
}

# Downloads file $2 of release $1 into folder $3, over HTTPS only.
download_version() {
  curl --fail --proto =https --proto-redir =https --location --silent --show-error \
    -o "$3/$2" "$forge_release_url/v$1/$2" 2>/dev/null ||
    pin_fail "the download of $2 failed"
}

# Downloads file $1 of the pinned release into folder $2.
download() { download_version "$(pin_required version)" "$1" "$2"; }

# Checks the signature $2.sig of file $2 in folder $1 against the key in allowed_signers whose
# fingerprint is the pin's.
check_signature() {
  local signer key_line
  signer="$(pin_required signer)"
  [ -f "$forge_signers_file" ] || pin_fail "no allowed_signers beside pin.txt"
  key_line="$(awk -v s="$signer" '$1 == s {
      for (i = 2; i < NF; i++) if ($i ~ /^(ssh-|ecdsa-|sk-)/) { print $i, $(i + 1); exit }
    }' "$forge_signers_file")"
  [ -n "$key_line" ] || pin_fail "allowed_signers has no key for the pin's signer"
  printf '%s\n' "$key_line" >"$1/signer.pub"
  [ "$(ssh-keygen -l -f "$1/signer.pub" 2>/dev/null | awk '{ print $2 }')" = "$(pin_required signer_fingerprint)" ] ||
    pin_fail "the signer key's fingerprint is not the pin's signer_fingerprint"
  # Only that key may sign: allowed_signers could hold a second key for the same signer.
  printf '%s namespaces="file" %s\n' "$signer" "$key_line" >"$1/signer.allowed"
  ssh-keygen -Y verify -f "$1/signer.allowed" -I "$signer" -n file \
    -s "$1/$2.sig" <"$1/$2" >/dev/null 2>&1 ||
    pin_fail "the signature of $2 does not verify with the pinned signer key"
}

# SHA256SUMS.txt in folder $1 is the pinned file, signed by the pinned key.
check_sums() {
  [ "$(sha256_of "$1/SHA256SUMS.txt")" = "$(pin_required sums_sha256)" ] ||
    pin_fail "SHA256SUMS.txt is not the pin's sums_sha256"
  check_signature "$1" SHA256SUMS.txt
}

# The folder with manifest.json: $1 itself or its one top folder.
release_root() {
  local entries
  if [ -f "$1/manifest.json" ]; then
    printf '%s' "$1"
    return
  fi
  entries="$(find "$1" -mindepth 1 -maxdepth 1)"
  if [ -n "$entries" ] && [ "$(printf '%s\n' "$entries" | wc -l | tr -d ' ')" = 1 ] &&
    [ -f "$entries/manifest.json" ]; then
    printf '%s' "$entries"
    return
  fi
  pin_fail "the asset holds no manifest.json"
}

# Copies the release in folder $1 into forge home $2 and writes the marker that `forge setup`
# writes.
install_release() {
  local plugin
  plugin="$(pin_required plugin)"
  mkdir -p "$2"
  cp -R "$1/." "$2/"
  {
    (cd "$forge_framebind_dir" && rustc -vV)
    echo "toolchain: $(pin_required rustc)"
  } >"$2/${plugin%.*}.rustc-version"
  chmod 600 "$2/${plugin%.*}.rustc-version"
}

cmd_install() {
  local home plugin asset scratch root
  home="$(forge_home)"
  plugin="$(pin_required plugin)"
  asset="$(pin_required asset)"
  [ ! -e "$home/$plugin" ] || pin_fail "the forge home already holds a plugin; run check instead"
  scratch="$(mktemp -d "${TMPDIR:-/tmp}/forge-install.XXXXXX")"
  # shellcheck disable=SC2064 # the folder is fixed now, so the trap names it now
  trap "rm -rf '$scratch'" EXIT
  download SHA256SUMS.txt "$scratch"
  download SHA256SUMS.txt.sig "$scratch"
  check_sums "$scratch"
  [ "$(awk -v a="$asset" '$2 == a || $2 == "*" a { print $1; exit }' "$scratch/SHA256SUMS.txt")" = "$(pin_required asset_sha256)" ] ||
    pin_fail "SHA256SUMS.txt's line for the asset is not the pin's asset_sha256"
  download "$asset" "$scratch"
  [ "$(sha256_of "$scratch/$asset")" = "$(pin_required asset_sha256)" ] ||
    pin_fail "the asset's SHA-256 is not the pin's asset_sha256"
  mkdir "$scratch/release"
  tar -xzf "$scratch/$asset" -C "$scratch/release" 2>/dev/null || pin_fail "the asset does not extract"
  root="$(release_root "$scratch/release")"
  if [ ! -f "$root/$plugin" ] || [ -L "$root/$plugin" ]; then
    pin_fail "the release has no plugin at the pin's plugin path"
  fi
  [ "$(sha256_of "$root/$plugin")" = "$(pin_required plugin_sha256)" ] ||
    pin_fail "the release's plugin SHA-256 is not the pin's plugin_sha256"
  check_manifest "$root/manifest.json"
  check_rustc
  install_release "$root" "$home"
  cmd_check
}

forge_pin_usage() {
  echo "usage: scripts/forge-pin.sh check|install" >&2
  exit 64
}

forge_pin_main() {
  [ $# -eq 1 ] || forge_pin_usage
  case "$1" in
    check) cmd_check ;;
    install) cmd_install ;;
    *) forge_pin_usage ;;
  esac
}

if [ "${BASH_SOURCE[0]}" = "$0" ]; then
  forge_pin_main "$@"
fi
