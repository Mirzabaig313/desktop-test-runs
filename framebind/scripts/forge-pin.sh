#!/usr/bin/env bash
# Checks, or installs, the forge release our arm64 Android, Apple and Linux builds load as their
# rustc codegen backend, against scripts/forge/pin.txt and, on Linux, the machine's
# pin-linux-<machine>.txt beside it (spec docs/specs/2026-12-14-forge-codegen.md, section 3.3).
# The forge home is $FORGE_HOME, else ~/.forge. A command named forge on PATH can be another
# program, so this script runs none.
#
#   scripts/forge-pin.sh check     the installed plugin is the pinned one, before every forge build
#   scripts/forge-pin.sh install   downloads, verifies and installs the pinned release, on a machine
#                                  without forge; it runs no rustup and changes no PATH or profile
#
# Exit codes: 0 passed, 2 a check failed (one line names it), 64 bad arguments.
# forge-rustc.sh and forge-units.sh source this file for the pin's values and the forge triples.
set -euo pipefail

forge_scripts_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
forge_framebind_dir="$(cd "$forge_scripts_dir/.." && pwd)"
forge_pin_file="$forge_scripts_dir/forge/pin.txt"
forge_signers_file="$forge_scripts_dir/forge/allowed_signers"
forge_release_url=https://github.com/0xtlt/forge/releases/download
# The triples whose target units forge compiles; every other target stays on LLVM.
forge_triples="aarch64-linux-android aarch64-apple-ios aarch64-apple-ios-sim aarch64-apple-ios-macabi aarch64-apple-darwin aarch64-unknown-linux-gnu x86_64-unknown-linux-gnu"
# The build machine, "<system> <machine>": "Darwin arm64", "Linux aarch64", "Linux x86_64".
forge_machine="$(uname -sm)"

# Prints the file that holds key $1: the machine's own on Linux for the values that differ between
# build machines, codegen among them, pin.txt for every other key and on a Mac. A Linux machine
# without a file has no value for those, never the Mac's.
machine_pin_file() {
  case "$forge_machine:$1" in
    "Linux "*:asset | "Linux "*:asset_sha256 | "Linux "*:plugin | "Linux "*:plugin_sha256 | "Linux "*:rustc_driver | \
      "Linux "*:codegen)
      printf '%s' "$forge_scripts_dir/forge/pin-linux-${forge_machine#Linux }.txt"
      ;;
    *) printf '%s' "$forge_pin_file" ;;
  esac
}

# Prints the value of key $2 in pin file $1; fails when no line holds the key.
pin_value_in() {
  [ -f "$1" ] || return 1
  awk -v k="$2" '
    /^#/ { next }
    index($0, k "=") == 1 { print substr($0, length(k) + 2); found = 1; exit }
    END { exit !found }' "$1"
}

# Prints the pin's value of key $1 on this machine; fails when no line holds the key.
pin_value() { pin_value_in "$(machine_pin_file "$1")" "$1"; }

# Succeeds when $1 is one of the forge triples.
is_forge_triple() {
  case " $forge_triples " in
    *" $1 "*) [ -n "$1" ] ;;
    *) return 1 ;;
  esac
}

# forge's heap2stack pass (0.2.0 to 0.2.2) moves a small, fixed-size heap block that does not
# escape to the stack and deletes its free, so ZeroOnFree never wipes it. Every forge build turns
# it off through forge's FORGE_OPT_DISABLE, a comma-separated list of pass names.
forge_flags_file=framebind-forge-flags

# Prints FORGE_OPT_DISABLE value $1 (the caller's, or empty) with heap2stack in it, appended
# unless it is already one of the list's names. Fails on a value with a character other than
# a-z, 0-9, _ and the comma: the value goes into the units log and the flags marker.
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

# Unsets every variable this shell inherited whose name starts with $1, except the names in the
# rest of the arguments, and prints nothing. Fails, still printing nothing, when such a name is
# not a shell identifier: bash 3.2 lists it (__FORGE_A.B) among the exported ones, cannot unset
# it and passes it on, so the caller stops with a fixed line of its own that names no variable.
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

# forge reads the variables whose names start with __FORGE_ as its internal switches: with
# __FORGE_LLVM_CODEGEN=1, its plugin (0.2.1, 0.2.2) hands the whole crate to LLVM without a word,
# and the units log still says forge. The forge command sets them only for the rustc it starts;
# no build of ours passes one.
forge_unset_internal() { forge_unset_inherited __FORGE_; }

# Nor does a build of ours pass forge's other settings, all named FORGE_*: many change the code
# forge writes with no error (FORGE_OPT, FORGE_LTO, 0.2.2's FORGE_NO_FAST_O0), and no marker or
# log of ours records them. $@ names the ones the caller of this function reads itself.
forge_unset_knobs() { forge_unset_inherited FORGE_ "$@"; }

# The lines the callers of forge_unset_internal and forge_unset_knobs stop with.
forge_unset_refusal() {
  printf 'an inherited variable whose name starts with %s cannot be unset: remove it' "$1"
}

# Prints the pin's plugin_sha256 when it is 64 lowercase hexadecimal digits, the form shasum
# prints; fails otherwise. The value goes into the flags marker and the units log.
forge_pinned_plugin_hash() {
  local hash LC_ALL=C
  hash="$(pin_value plugin_sha256)" || return 1
  case "$hash" in
    *[!0-9a-f]*) return 1 ;;
  esac
  [ "${#hash}" -eq 64 ] || return 1
  printf '%s' "$hash"
}

# Prints "same" when target folder $1's flags marker holds line $2, "other" when it holds
# anything else, "none" when it has none, "unreadable" when it cannot be read.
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

# Prints why target folder $1's readable flags marker differs from the line
# "FORGE_OPT_DISABLE=$2 plugin_sha256=<hash>": "plugin" when it holds the same flags with another
# plugin hash or none (a folder marked before the hash was recorded), "flags" otherwise.
forge_marker_difference() {
  local got
  got="$(<"$1/$forge_flags_file")"
  if [ "${got%% *}" = "FORGE_OPT_DISABLE=$2" ]; then echo plugin; else echo flags; fi
}

# Ties target folder $1 to the flags line $2 through its marker: cargo rebuilds no unit for a
# changed environment variable that the compiler does not record. Returns 0 when the marker
# holds $2, or when the folder has no marker and command "$3 $1" finds no forge output in it, in
# which case the marker is made. Returns 1 when the marker holds other flags, 2 when the folder
# holds forge output and no marker, 3 when the marker cannot be written (a folder that is not
# writable, a full disk, a file system without hard links), 4 when it cannot be read. Parallel
# first calls are safe: the marker appears whole or not at all (a hard link of a written file), a
# call that loses the race reads the winner's, and a caller writes forge output only after this
# returns 0, so output seen with no marker is re-read once before 2.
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

# Succeeds when folder $1 holds any file: forge-test-host.sh's target folder is written by
# forge alone.
forge_folder_has_files() {
  [ -d "$1" ] && [ -n "$(ls -A "$1")" ]
}

# Prints llvm_units of pin.txt without spaces: crate names separated by commas, or nothing.
llvm_units() {
  local units
  units="$(pin_value llvm_units)" || return 1
  printf '%s' "${units// /}"
}

pin_fail() {
  echo "forge-pin: $1" >&2
  exit 2
}

# Prints the value of key $1, refusing an absent or empty one.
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

# Prints file $1's SHA-256, with sha256sum where there is no shasum (Debian's slim image).
sha256_of() {
  if command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{ print $1 }'
  else
    sha256sum "$1" | awk '{ print $1 }'
  fi
}

# Prints the string value of key $1 in the one-key-a-line JSON file $2.
json_string() {
  sed -n "s/^[[:space:]]*\"$1\"[[:space:]]*:[[:space:]]*\"\\([^\"]*\\)\".*/\\1/p" "$2" | head -1
}

# Refuses path $1 ($2 names it) unless the user or root owns it and neither its group nor others
# can write it: the rule forge applies before it loads its plugin (forge's docs/security.md),
# which a plugin loaded straight into rustc does not get.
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

# The plugin file $1 and every folder from it up to / pass check_safe.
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
  # forge setup writes the plugin's rustc -vV beside it; forge reads it to match the toolchain.
  marker="${plugin%.*}.rustc-version"
  [ -f "$marker" ] || pin_fail "no marker of the plugin's rustc beside the plugin"
  if ! grep -qx "release: $(pin_required rustc)" "$marker" ||
    ! grep -qx "commit-hash: $(pin_required rustc_commit)" "$marker"; then
    pin_fail "the marker beside the plugin does not name the pin's rustc and rustc_commit"
  fi
  check_rustc
  echo "forge-pin: forge $(pin_required version) checked: $plugin"
}

# Downloads file $2 of release $1 into folder $3: HTTPS only, redirects included, an HTTP error
# fails. forge-update.sh calls it for a version the pin does not name yet.
download_version() {
  curl --fail --proto =https --proto-redir =https --location --silent --show-error \
    -o "$3/$2" "$forge_release_url/v$1/$2" 2>/dev/null ||
    pin_fail "the download of $2 failed"
}

# Downloads release file $1 of the pinned version into folder $2.
download() { download_version "$(pin_required version)" "$1" "$2"; }

# File $2 in folder $1 is signed by the pinned key: $2.sig beside it verifies with the key of
# allowed_signers whose fingerprint is the pin's signer_fingerprint, and with no other.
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
  # Only the key whose fingerprint was just checked may sign: a second line for the same signer
  # in allowed_signers, with another key, must not verify.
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

# Prints the folder of the extracted release in $1 that holds manifest.json: $1 itself, or its one
# top folder.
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

# Copies the extracted release in folder $1 into forge home $2 (the installer's layout) and
# writes the marker forge setup writes: the plugin's toolchain as rustc -vV prints it.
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
