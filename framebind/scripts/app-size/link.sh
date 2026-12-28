#!/usr/bin/env bash
# The linker of scripts/check-app-size.sh: links an arm64 Android library with the Rust toolchain's
# rust-lld, on a machine without an NDK. rustc calls it with the arguments of `ld.lld`.
#
# It leaves out the system libraries and allows undefined symbols, so the library does not run and
# serves only to measure its size. The NDK's unwinder (about 13 KB) is missing. The other options
# are those of an NDK build.
#
# Links twice: the library as asked, and a copy with its symbols, $APP_SIZE_SYMBOLS/<name>.symbols.
# RUST_LLD names the rust-lld to run.
set -euo pipefail

arguments=("$@")
# rustc puts a long command line into a file.
if [ $# -eq 1 ] && [ "${1#@}" != "$1" ]; then
  arguments=()
  while IFS= read -r line; do arguments+=("$line"); done < <(tr -d '"' <"${1#@}")
fi

output=""
kept=()
next=""
for argument in "${arguments[@]}"; do
  case "$next" in
    output) output="$argument"; next=""; continue ;;
    drop) next=""; continue ;;
  esac
  case "$argument" in
    -o) next=output ;;
    -flavor | -L | -l | -m) next=drop ;;
    # The strip flags are added below, for one of the two links. An app crate's build.rs asks for
    # --no-undefined, in the form a C compiler takes.
    -L* | -l* | -s | -S | --strip-all | --strip-debug | --no-undefined | -Wl,--no-undefined) ;;
    *) kept+=("$argument") ;;
  esac
done
if [ -z "$output" ]; then
  echo "link.sh: rustc named no output" >&2
  exit 2
fi

link() {
  "$RUST_LLD" -flavor gnu -m aarch64linux --gc-sections --unresolved-symbols=ignore-all --eh-frame-hdr \
    -z max-page-size=16384 --pack-dyn-relocs=relr --hash-style=gnu "${kept[@]}" "$@"
}
link --strip-all -o "$output"
link -o "$APP_SIZE_SYMBOLS/$(basename "$output" .so).symbols"
