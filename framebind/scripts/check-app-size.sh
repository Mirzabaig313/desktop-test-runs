#!/usr/bin/env bash
# Checks what an app built with the framework weighs: builds three arm64 Android libraries, the
# gallery, a small app (a text and a button) and a mid app (a text field and a list as well), and
# compares their sizes with the ones recorded in scripts/app-size-baseline.txt. An app that grew by
# more than 50,000 bytes or 1%, whichever is more, fails, with the crates that grew most.
#
# Usage:
#   scripts/check-app-size.sh                    check; exit 1 when an app grew past the limit
#   scripts/check-app-size.sh --record <commit>  print a new record on standard output, <commit> being
#                                                the one the measured tree starts from; redirect it to
#                                                the file
#
# It needs no NDK, no phone and no Mac: rustc's target aarch64-linux-android, the rust-lld of the
# toolchain (scripts/app-size/link.sh) and `nm`. About four minutes from an empty target folder. The
# apps are built with LLVM, as an app outside this repository is; the arm64 libraries of our own two
# apps are built with forge and differ (docs/status.md, "Size of an app").
# Exit codes: 0 passed, 1 an app grew too much or has no record, 2 a build or a tool failed, 64 bad arguments.
set -euo pipefail

SLACK_BYTES=50000
SLACK_PERCENT=1
APPS="gallery small mid"
TARGET=aarch64-linux-android

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
baseline="${APP_SIZE_BASELINE:-$root/scripts/app-size-baseline.txt}"
work="${APP_SIZE_WORK:-$root/target/app-size}"
cargo="${CARGO:-cargo}"
nm="${NM:-nm}"

usage() {
  echo "usage: $0 [--record <commit>]" >&2
  exit 64
}
record=""
case "${1:-}" in
  "") [ $# -eq 0 ] || usage ;;
  --record)
    [ $# -eq 2 ] || usage
    record="$2"
    [[ "$record" =~ ^[0-9a-f]{7,40}$ ]] || usage
    ;;
  *) usage ;;
esac

library_of() {
  case "$1" in
    gallery) echo libframebind_gallery_android ;;
    *) echo "libsize_$1" ;;
  esac
}

# The two small apps as a Cargo workspace of their own below target/, with this workspace's lock, so
# they take the same versions. Files that did not change keep their time, or Cargo builds again.
lay_out_apps() {
  local app folder
  mkdir -p "$work/apps" "$work/symbols"
  {
    echo '[workspace]'
    echo 'resolver = "3"'
    echo 'members = ["small", "mid"]'
    # The release profile of this workspace, its settings for single crates included: Cargo takes a
    # profile from the workspace it builds only.
    awk '/^\[/ { inside = /^\[profile\.release[].]/ } inside' "$root/Cargo.toml"
  } >"$work/apps/Cargo.toml.new"
  replace_when_different "$work/apps/Cargo.toml.new" "$work/apps/Cargo.toml"
  cp "$root/Cargo.lock" "$work/apps/Cargo.lock"
  for app in small mid; do
    folder="$work/apps/$app"
    mkdir -p "$folder"
    {
      printf '[package]\nname = "size-%s"\nversion = "0.0.0"\nedition = "2024"\npublish = false\n\n' "$app"
      printf '[lib]\npath = "lib.rs"\ncrate-type = ["cdylib"]\n\n[dependencies]\n'
      printf 'framebind-%s = { path = "%s/crates/framebind-%s" }\n' android "$root" android core "$root" core \
        widgets "$root" widgets
    } >"$folder/Cargo.toml.new"
    replace_when_different "$folder/Cargo.toml.new" "$folder/Cargo.toml"
    cp "$root/scripts/app-size/$app.rs" "$folder/lib.rs.new"
    replace_when_different "$folder/lib.rs.new" "$folder/lib.rs"
  done
}

replace_when_different() {
  if cmp -s "$1" "$2"; then rm "$1"; else mv "$1" "$2"; fi
}

rust_lld() {
  local sysroot host
  sysroot="$(cd "$root" && rustc --print sysroot)"
  host="$(cd "$root" && rustc -vV | sed -n 's/^host: //p')"
  echo "$sysroot/lib/rustlib/$host/bin/rust-lld"
}

give_up() {
  echo "check-app-size: $1" >&2
  exit 2
}

# Everything Cargo prints goes to standard error: standard output is the record.
build() {
  local folder="$1"
  shift
  (
    cd "$folder"
    # A caller's own flags would change the sizes.
    unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_RUSTFLAGS RUSTC_WRAPPER RUSTC_WORKSPACE_WRAPPER
    unset "${!CARGO_PROFILE_RELEASE_@}"
    export RUST_LLD="${RUST_LLD:-$(rust_lld)}" APP_SIZE_SYMBOLS="$work/symbols" CARGO_INCREMENTAL=0
    export CARGO_TARGET_DIR="$work/build" CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$root/scripts/app-size/link.sh"
    export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-Clinker-flavor=ld.lld"
    "$cargo" build --quiet --release --target "$TARGET" "$@" >&2
  ) || give_up "a build in $folder failed"
}

# "<crate> <bytes>" for each crate with 1,000 bytes of code or more, the biggest first. A symbol
# counts for the first crate its mangled name holds: the one that defines the function.
crates_of() {
  "$nm" --print-size --defined-only "$1" | awk '
    function value(hex,   i, n) {
      for (i = 1; i <= length(hex); i++) n = n * 16 + index("0123456789abcdef", substr(hex, i, 1)) - 1
      return n
    }
    NF == 4 && $3 ~ /^[tT]$/ {
      crate = "other"
      if ($4 ~ /^_R/ && match($4, /Cs[0-9A-Za-z]*_[0-9]+/)) {
        head = substr($4, RSTART, RLENGTH)
        digits = head
        sub(/^.*_/, "", digits)
        crate = substr($4, RSTART + RLENGTH, digits + 0)
      }
      bytes[crate] += value($2)
    }
    END { for (crate in bytes) if (bytes[crate] >= 1000) print crate, bytes[crate] }
  ' | sort -k2,2nr -k1,1
}

# The whole measurement in the record's own format. It runs in a command substitution, where bash
# turns `set -e` off, so each step that can fail says so itself.
measure() {
  local app library symbols crates
  [ -x "$root/scripts/app-size/link.sh" ] || give_up "scripts/app-size/link.sh cannot be run (chmod +x)"
  lay_out_apps || give_up "the two small apps could not be written to $work"
  build "$root" --locked -p framebind-gallery-android
  build "$work/apps"
  for app in $APPS; do
    library="$work/build/$TARGET/release/$(library_of "$app").so"
    symbols="$work/symbols/$(library_of "$app").symbols"
    [ -s "$library" ] && [ -s "$symbols" ] || give_up "the build left no library of $app (delete $work and run again)"
    crates="$(crates_of "$symbols")" || give_up "nm could not read the symbols of $app"
    # Every app holds core: a library without it was not linked as an app is, and its size says nothing.
    [[ $'\n'"$crates" == *$'\n'"framebind_core "* ]] || give_up "the library of $app holds no code of framebind_core"
    echo "app $app $(wc -c <"$library" | tr -d ' ')"
    printf '%s\n' "$crates" | sed "s/^/crate $app /"
  done
}

compare() {
  awk -v slack="$SLACK_BYTES" -v percent="$SLACK_PERCENT" '
    function kb(n) { return sprintf("%+.1f KB", n / 1000) }
    FNR == 1 { file++ }
    /^#/ { next }
    file == 1 && $1 == "measured" { measured = $2 " of " $3 }
    file == 1 && $1 == "app" { before[$2] = $3 }
    file == 1 && $1 == "crate" { was[$2 " " $3] = $4 }
    file == 2 && $1 == "app" { apps[++count] = $2; now[$2] = $3 }
    file == 2 && $1 == "crate" { is[$2 " " $3] = $4 }
    END {
      for (i = 1; i <= count; i++) {
        app = apps[i]
        if (!(app in before)) { print app ": no recorded size"; failed = 1; continue }
        grown = now[app] - before[app]
        limit = before[app] * percent / 100
        if (limit < slack) limit = slack
        line = sprintf("%s: %d bytes, %s against %s", app, now[app], kb(grown), measured)
        if (grown > limit) {
          print line ", over the limit of " kb(limit)
          worst(app)
          failed = 1
        } else if (-grown > limit) print line ": record the new size"
        else print line
      }
      if (failed) print "Make it smaller, or record the new sizes (--record) and say why in the commit."
      exit failed
    }
    # The five crates that grew most.
    function worst(app,   key, n, name, best, most) {
      for (n = 1; n <= 5; n++) {
        best = ""; most = 999
        for (key in is) if (index(key, app " ") == 1 && !(key in shown) && is[key] - was[key] > most) {
          best = key; most = is[key] - was[key]
        }
        if (best == "") return
        shown[best] = 1
        name = best; sub(/^[^ ]* /, "", name)
        printf "  %s: %s of code\n", name, kb(most)
      }
    }
  ' "$baseline" -
}

if [ -z "$record" ]; then
  grep -q '^measured ' "$baseline" 2>/dev/null || {
    echo "check-app-size: no record in $baseline (write one with --record)" >&2
    exit 1
  }
fi
measured="$(measure)"
if [ -n "$record" ]; then
  echo "# What an app built with the framework weighs, in bytes, written by"
  echo "# scripts/check-app-size.sh --record <commit>: the stripped arm64 Android library (LLVM) of each app,"
  echo "# and the code of each crate in it. Measured on the commit named here with the changes of the commit"
  echo "# that holds this file. Change it only in the commit that changes the size, and say why."
  echo "measured $record $(date -u +%Y-%m-%d)"
  printf '%s\n' "$measured"
else
  printf '%s\n' "$measured" | compare
fi
