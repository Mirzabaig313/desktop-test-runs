#!/usr/bin/env bash
# Packages the framework as it will be published. It publishes nothing and asks for no publishing
# command of cargo or Gradle: `cargo package` and `publishToMavenLocal` write files on this machine.
#
#   package.sh verify [<suffix>..]   packages the published crates in one call and builds each from its
#                                    package; with a suffix, those whose name ends so and what they need
#   package.sh crates <folder>       writes the stand-in for crates.io, <folder>/crates
#   package.sh maven <folder>        writes the stand-in for Maven Central, <folder>/maven
#   package.sh readme                the README still tells the commands the exit test runs
#
# It works on the framework in the current folder.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# On Windows `python3` may be the Store's placeholder.
python() { if [ "${OS:-}" = Windows_NT ]; then command python "$@"; else python3 "$@"; fi; }

package() { # cargo package's options, then `--`, then the crates
  local options=() crates=() crate
  while [ "$1" != -- ]; do
    options+=("$1")
    shift
  done
  shift
  for crate in "$@"; do crates+=(-p "$crate"); done
  cargo package --locked "${options[@]}" "${crates[@]}"
}

names() { # the published crates, or those that end so and what they need
  if [ $# = 0 ]; then python "$here/stand_in.py" published .; else python "$here/stand_in.py" closure . "$@"; fi | tr -d '\r'
}

case "${1:-}" in
  verify)
    shift
    list="$(names "$@")"
    echo "$list"
    # shellcheck disable=SC2086 # one word for each crate
    package --color=never -- $list
    ;;
  crates)
    list="$(names)"
    packed="$(python "$here/stand_in.py" packages .)"
    for crate in $list; do
      compgen -G "$packed/$crate-[0-9]*.crate" >/dev/null && continue
      # The step before this one failed at a crate. The other jobs still have something to say.
      echo "packages without a check, since $crate has no package"
      # shellcheck disable=SC2086 # one word for each crate
      package --color=never --no-verify -- $list
      break
    done
    mkdir -p "$2"
    python "$here/checks.py" no-path "$packed"/*.crate -- "$PWD"
    python "$here/stand_in.py" make . "$2/crates"
    # What no file of a new app may name.
    echo "$PWD" >"$2/checkout.txt"
    ;;
  maven)
    mkdir -p "$2"
    folder="$(cd "$2" && pwd)/maven"
    # shellcheck disable=SC2016 # the backticks are the table's own
    list="$(sed -n 's/^| `dev\.framebind:\([a-z-]*\)` |.*/\1/p' PACKAGES.md)"
    tasks=(:build-logic:publishToMavenLocal)
    for name in $list; do tasks+=(":$name:publishToMavenLocal"); done
    if [ "${#tasks[@]}" -lt 2 ]; then echo "error: PACKAGES.md lists no Android library" >&2; exit 1; fi
    (cd android && ./gradlew --console=plain "${tasks[@]}" "-Dmaven.repo.local=$folder")
    version="$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml)"
    group="$folder/dev/framebind"
    missing=()
    for name in $list; do
      for file in ".aar" ".pom" "-sources.jar" "-javadoc.jar"; do
        [ -s "$group/$name/$version/$name-$version$file" ] || missing+=("$name-$version$file")
      done
    done
    # The plugin, and the marker by which Gradle finds it in any Maven repository.
    marker=dev.framebind.app.gradle.plugin
    for file in "framebind-gradle-plugin/$version/framebind-gradle-plugin-$version.jar" \
      "framebind-gradle-plugin/$version/framebind-gradle-plugin-$version.pom" \
      "app/$marker/$version/$marker-$version.pom"; do
      [ -s "$group/$file" ] || missing+=("$file")
    done
    (cd "$folder" && find . -type f | sort)
    if [ "${#missing[@]}" != 0 ]; then echo "error: not published: ${missing[*]}" >&2; exit 1; fi
    python "$here/checks.py" no-path "$folder" -- "$PWD"
    ;;
  readme)
    # shellcheck disable=SC2016 # the backticks are the README's own
    # The first block of commands under "Your first app".
    sed -n '/^## Your first app/,$p' README.md | sed -n '/^```sh$/,/^```$/p' | sed '1d;/^```$/,$d' |
      diff "$here/readme-commands.txt" - || { echo "error: README.md tells other commands (>)" >&2; exit 1; }
    ;;
  *) sed -n '2,13p' "$0" >&2; exit 2 ;;
esac
