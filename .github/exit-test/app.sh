#!/usr/bin/env bash
# What a developer outside does with the published parts: installs the tool with the README's commands,
# makes an app, builds it, adds the plugins and builds it again. No framework source is on the machine:
# the crates come from the stand-in for crates.io and the Kotlin parts from the one for Maven Central.
#
#   app.sh place <downloads>      puts the stand-ins outside the checkout, in cargo's and Gradle's settings
#   app.sh tool                   the README's first two commands
#   app.sh create [<options>]     `framebind create`, with more options of `create`
#   app.sh doctor                 `framebind doctor --fix`, answered with yes
#   app.sh test                   the app's tests
#   app.sh android|linux|windows|mac    builds the app, and starts it on Linux and Windows
#   app.sh reads-files            an iPhone app that reads a file: refused, then declared and built
#   app.sh plugins android|desktop|apple    adds the published plugins that have a half there
#   app.sh metadata               the unit test the Gradle plugin generates for the plugins
#   app.sh finish                 what no file may name, and what the builds warned about
#
# EXIT_TEST_OUTSIDE is the folder it works in, `outside` in the home folder without it.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
out="${EXIT_TEST_OUTSIDE:-$HOME/outside}"
app="$out/notes"
logs="$out/logs"
python() { if [ "${OS:-}" = Windows_NT ]; then command python "$@"; else python3 "$@"; fi; }
fail() { echo "error: $*" >&2; exit 1; }

# A path as a program of the system reads it: with a drive and `/` on Windows.
plain() { if [ "${OS:-}" = Windows_NT ]; then cygpath -m "$1"; else printf '%s\n' "$1"; fi; }

# Line `$1` of the README's commands, with more words after it.
readme() {
  local line="$1"
  shift
  local command
  command="$(sed -n "${line}p" "$here/readme-commands.txt")"
  echo "\$ $command $*"
  # shellcheck disable=SC2294 # the line is the README's text, for a shell
  eval "$command" "$@"
}

# `framebind` in the app's folder, its output kept for `finish`.
framebind_in_app() {
  mkdir -p "$logs"
  local log status=0
  log="$logs/$(find "$logs" -type f | wc -l | tr -d ' ')-$1-${2:-}.log"
  echo "\$ framebind $*"
  # The status is kept by hand: in `a || b` a failed line ends no function.
  (cd "$app" && framebind "$@") 2>&1 | tee "$log" || status=$?
  last_log="$log"
  return "$status"
}

# The path on the last run's line `$1: <path>`.
printed() { sed -n "s/^$1: //p" "$last_log" | tr -d '\r' | tail -n 1; }

made() { # the line of the path; it must be a file or an app folder
  local path
  path="$(printed "$1")"
  [ -n "$path" ] || fail "framebind printed no $1: line"
  [ -e "$path" ] || fail "framebind names a file that is not there: $path"
  du -sh "$path"
}

# A run that ends by itself: a frame was drawn, and nothing moves at rest.
check_run() {
  # On a machine that others share the system can book one tick of CPU time to a program that did
  # nothing. A second failure is the program's own (crates/framebind-host/src/driver/check).
  framebind_in_app run "$@" --check || framebind_in_app run "$@" --check
  grep -Eq 'presented=[1-9]' "$last_log" || fail "run $*: no frame was presented"
  grep -q 'rest_frames=0' "$last_log" || fail "run $*: the app drew frames at rest"
}

case "${1:-}" in
  place)
    [ ! -e "$out" ] || fail "$out exists"
    mkdir -p "$out"
    down="$2"
    # GNU tar takes `D:` for the name of another machine.
    if [ "${OS:-}" = Windows_NT ]; then down="$(cygpath -u "$2")"; fi
    for archive in "$down"/*.tar.gz; do tar -xzf "$archive" -C "$out"; done
    [ -d "$out/crates" ] || fail "no stand-in for crates.io in $2"
    # The machine's settings: `cargo install` does not read those of the folder it runs in.
    home="${CARGO_HOME:-$HOME/.cargo}"
    mkdir -p "$home"
    if [ -e "$home/config" ]; then fail "$home/config exists, and cargo would not read ours"; fi
    if [ -e "$home/config.toml" ] && grep -q '^\[source' "$home/config.toml"; then
      fail "cargo's settings of this machine name a source already"
    fi
    cat >>"$home/config.toml" <<EOF

[source.crates-io]
replace-with = "exit-test"

[source.exit-test]
directory = "$(plain "$out/crates")"
EOF
    if [ -d "$out/maven" ]; then
      mkdir -p "$HOME/.gradle/init.d"
      sed "s|@MAVEN@|$(plain "$out/maven")|" "$here/maven-stand-in.init.gradle.kts" \
        >"$HOME/.gradle/init.d/exit-test.init.gradle.kts"
    fi
    ;;
  tool)
    cd "$out"
    readme 1
    readme 2
    framebind --version
    ;;
  create)
    shift
    cd "$out"
    readme 3 "$@"
    python "$here/checks.py" make-picture "$app"
    python "$here/checks.py" lock "$app/Cargo.lock"
    ;;
  doctor)
    cd "$app"
    printf 'y\n' | readme 5 | tee "$out/doctor.txt"
    # The portal answers a request for a plugin it has not with a redirect to Maven Central, so only the
    # end of the redirects says whether the plugin is there.
    marker=dev.framebind.app.gradle.plugin
    url="https://plugins.gradle.org/m2/dev/framebind/app/$marker/0.1.0/$marker-0.1.0.pom"
    # Without --retry: curl 8.14 then ends with 0 after a 404.
    code=0
    curl --proto '=https' --proto-redir '=https' --location --max-time 30 -sf --head "$url" >"$out/portal.txt" || code=$?
    # 22: the server answered, and has no such file.
    if [ "$code" = 22 ] && grep -q '^ok   Gradle Plugin Portal' "$out/doctor.txt"; then
      fail "doctor says the Gradle Plugin Portal has this version of the plugin, and it has not"
    fi
    ;;
  test)
    cd "$app"
    cargo test --locked
    ;;
  android)
    shift
    for profile in debug release; do
      # The README's shortest form is the debug build.
      if [ "$profile" = debug ]; then framebind_in_app build; else framebind_in_app build release; fi
      made APK
      # R8 may rename or join a plugin's class in a release, so the debug APK answers for the classes.
      if [ "$profile" = debug ]; then classes=("$@"); else classes=(); fi
      python "$here/checks.py" apk "$(printed APK)" libnotes_android.so ${classes[@]+"${classes[@]}"}
      python "$here/checks.py" picture "$(printed APK)"
      # The last one built stays, for a try on a phone.
      cp "$(printed APK)" "$RUNNER_TEMP/notes.apk"
    done
    ;;
  linux | windows)
    for profile in debug release; do
      framebind_in_app build "$1" "$profile"
      check_run "$1" "$profile"
    done
    framebind_in_app build "$1" release
    made ARCHIVE
    python "$here/checks.py" picture "$(printed ARCHIVE)"
    if grep -q 'holds a path' "$last_log"; then fail "the release names a folder of this machine"; fi
    ;;
  mac)
    framebind_in_app build mac
    made APP
    framebind_in_app build mac release
    made APP
    python "$here/checks.py" picture "$(printed APP)"
    framebind_in_app build ios-sim
    made ZIP
    python "$here/checks.py" picture "$(printed ZIP)"
    # Signed ad hoc: it shows that the app links for an iPhone, not that one takes it.
    framebind_in_app build ios release
    made IPA
    python "$here/checks.py" picture "$(printed IPA)"
    ;;
  reads-files)
    # An iPhone app that reads a file of its own names Apple's reason for it, or the build refuses it.
    python "$here/checks.py" replace "$app/crates/notes/src/lib.rs" 'signal(0_u32)' \
      'signal(std::fs::read("kept").map_or(0_u32, |bytes| bytes.len() as u32))'
    if framebind_in_app build ios release; then fail "an iPhone app reads files and says no reason"; fi
    grep -q 'C617.1' "$last_log" || fail "the refusal does not name the reason that fits"
    python "$here/checks.py" replace "$app/apple/App/PrivacyInfo.xcprivacy" 'NSPrivacyCollectedDataTypes above. -->' \
      'NSPrivacyCollectedDataTypes above. -->
		<dict>
			<key>NSPrivacyAccessedAPIType</key>
			<string>NSPrivacyAccessedAPICategoryFileTimestamp</string>
			<key>NSPrivacyAccessedAPITypeReasons</key>
			<array>
				<string>C617.1</string>
			</array>
		</dict>'
    framebind_in_app build ios release
    made IPA
    ;;
  plugins)
    half="$2"
    lines="$out/$half-halves.txt"
    : >"$lines"
    for plugin in connectivity file-picker https notifications secure-store; do
      framebind_in_app add "framebind-plugin-$plugin"
      [ "$half" != android ] || continue
      framebind_in_app add "framebind-plugin-$plugin-$half"
      tr -d '\r' <"$last_log" | sed -n 's/^ *\(\.platform_half(.*)\)$/\1/p' >>"$lines"
    done
    framebind_in_app add framebind-settings
    if [ "$half" = android ]; then
      python "$here/register.py" android "$app"
    else
      python "$here/register.py" "$half" "$app" "$lines"
    fi
    python "$here/checks.py" lock "$app/Cargo.lock"
    ;;
  metadata)
    # The test the Gradle plugin generates: each Kotlin plugin and its crate declare the same values.
    cd "$app/android"
    ./gradlew --console=plain :app:testDebugUnitTest
    ;;
  finish)
    status=0
    # In a file: Git's bash on Windows rewrites an argument that looks like a path.
    { cat "$out/checkout.txt" && printf '%s\n' "${GITHUB_WORKSPACE:-}"; } >"$out/names.txt"
    python "$here/checks.py" no-path "$app" -- "$out/names.txt" || status=1
    # A new app's build has nothing to say about the app's own files, which its developer did not write.
    if grep -hE '^warning: .*(profile|manifest key|config key)' "$logs"/*.log | sort -u | grep .; then
      echo "error: cargo warns about the files framebind create wrote (above)" >&2
      status=1
    fi
    exit "$status"
    ;;
  *) sed -n '2,19p' "$0" >&2; exit 2 ;;
esac
