#!/usr/bin/env bash
# The start of the Windows host on a real Windows: its tests, the gallery's check run, a small app that
# posts a notification and is clicked, and two breaks in this copy that have to be noticed. Everything
# runs also after a failure, and the last lines have one result each.
#
# Usage: tools/start-tests.sh <folder for the logs>     (from framebind/)
# NO_VULKAN=1: this machine has no Vulkan driver, so the one test that needs it cannot be tried.
set -uo pipefail

logs=$1
python="$(command -v python3 || command -v python)"
summary=()
failed=0
# One build folder for the framework and for the app, which is a workspace of its own.
app=(--manifest-path ../tools/start-app/Cargo.toml --target-dir target)

note() { # result line, and whether it is good
  summary+=("$1")
  if [ "$2" != yes ]; then failed=1; fi
}

# Runs one call into the log $1.
run() {
  local log="$logs/$1.log"
  shift
  echo "::group::$*"
  timeout 1500 "$@" 2>&1 | tr -d '\r' | tee "$log"
  local code=${PIPESTATUS[0]}
  echo "::endgroup::"
  return "$code"
}

# How the test whose name ends in $2 ended in the log $1: ok, FAILED, or nothing.
ended() {
  grep -E "^test ([^ ]*::)?$2 " "$logs/$1.log" | grep -oE '(ok|FAILED)$' | head -n 1
}

# A set of tests that has to pass and to be there.
group() { # name, cargo call
  local name=$1 result=FAILED good=no count
  shift
  if run "$name" "$@"; then result=passed; fi
  count=$(grep '^test result:' "$logs/$name.log" | awk '{ n += $4 } END { print n + 0 }')
  if [ "$result" = passed ] && [ "$count" -gt 0 ]; then good=yes; fi
  note "$name: $result, $count tests ok" "$good"
  while IFS= read -r line; do summary+=("  $line"); done < <(grep -E '^test .* FAILED$' "$logs/$name.log" | head -n 20)
}

# Tests by name, in the log of a group: a filter that finds none would pass too.
named() { # group, tests
  local group=$1 test result good
  shift
  for test in "$@"; do
    result=$(ended "$group" "$test")
    good=no
    if [ "$result" = ok ]; then good=yes; fi
    note "  $test: ${result:-not run}" "$good"
  done
}

group host cargo test --locked --no-fail-fast -p framebind-host
named host the_core_has_the_three_picture_ports windows_folders_share_the_apps_one
group picture-decoder cargo test --locked --no-fail-fast -p framebind-image-decoder
group settings cargo test --locked --no-fail-fast -p framebind-settings

vulkan=the_gallery_presents_on_vulkan_and_rests
if [ -n "${NO_VULKAN:-}" ]; then
  group windows-start cargo test --locked -p framebind-windows --lib start:: -- --skip "$vulkan"
  note "  $vulkan: could not be tried, this machine has no Vulkan driver" no
else
  group windows-start cargo test --locked -p framebind-windows --lib start::
  named windows-start "$vulkan"
fi
named windows-start the_process_answers_with_its_app_id the_folder_is_the_local_one \
  settings_open_in_the_hosts_folder the_host_decodes_picture_files \
  the_gallery_presents_on_direct3d_and_rests the_start_names_the_process_first

# The gallery as a user starts it, and as Windows starts it for a click on a notification.
check_run() { # name, arguments of the gallery
  local name=$1 code=0 log verdict faults good=no
  shift
  log="$logs/$name.log"
  echo "::group::gallery $*"
  timeout 60 target/debug/framebind-gallery-desktop.exe "$@" 2>&1 </dev/null | tr -d '\r' | tee "$log"
  code=${PIPESTATUS[0]}
  echo "::endgroup::"
  verdict=$(read_check_verdict "$log")
  faults=$(grep -xE 'limit=(folders|app_id|dpi_awareness)|warning=(AppId|ComApartment)|(start|render)_error=.*|panic.*' "$log" | tr '\n' ' ')
  if [ "$code" = 0 ] && [ "${verdict%% *}" = pass ] && [ -z "$faults" ]; then good=yes; fi
  said="exit $code, verdict '$verdict', faults '${faults% }'"
  [ "$good" = yes ]
}

gallery() { # name, arguments of the gallery
  local name=$1 first
  if check_run "$@"; then note "$name: ok, $said" yes; return; fi
  # The process's time counts in whole ticks, so one interrupt in the rest window reads 1. A second
  # run that is not at rest either is a fault. Any other fault is one at once.
  if [[ "$said" == *"cpu ticks at rest', faults ''" ]]; then
    first=$said
    if check_run "$@"; then note "$name: ok at the second run, $said; the first: $first" yes; return; fi
  fi
  note "$name: FAILED, $said" no
}

if run gallery-build cargo build --locked -p framebind-gallery-desktop; then
  # The framework's own reader of a check run's log.
  sed -n '/^read_check_verdict()/,/^}/p' scripts/build-desktop.sh >"$logs/verdict.sh"
  # shellcheck disable=SC1091 # made in the line above
  source "$logs/verdict.sh"
  gallery gallery-check --check
  gallery gallery-for-a-click -Embedding --check
else
  note "gallery: not built" no
fi

# The app, the user who clicks, and the steps between them.
user() { # log
  run "$1-build" cargo build --locked "${app[@]}" || return 1
  run "$1" target/debug/start-user.exe
}

if user app && grep -qx 'start-user: all steps ... ok' "$logs/app.log"; then
  note "an app with notifications: passed" yes
else
  note "an app with notifications: FAILED" no
  while IFS= read -r line; do summary+=("  $line"); done < <(grep -m 2 '^error' "$logs/app-build.log" | cut -c1-200)
fi
if [ -f "$logs/app.log" ]; then
  while IFS= read -r line; do summary+=("  $line"); done < <(grep -E '^start-user: ' "$logs/app.log" | cut -c1-600)
fi

# One text of a source file changed, which must be there once; then the app has to fail at the named
# step, with the named words. The file is put back.
break_it() { # name, old, new, how the app has to fail
  local name=$1 file=crates/framebind-windows/src/start/win32.rs old=$2 new=$3 wanted=$4 result good=no
  cp "$file" "$logs/$name.before"
  if "$python" - "$file" "$old" "$new" <<'PY'
import sys
path, old, new = sys.argv[1:]
text = open(path, encoding="utf-8", newline="").read()
assert text.count(old) == 1, (path, text.count(old))
open(path, "w", encoding="utf-8", newline="").write(text.replace(old, new))
PY
  then
    user "$name"
    result=$(grep -m 1 '^start-user: .* FAILED: ' "$logs/$name.log" 2>/dev/null | cut -c1-300)
    if [ -n "$result" ] && grep -qF "$wanted" <<<"$result"; then good=yes; fi
    # One that does not compile tells nothing, and fails this script as one that is missed.
    if [ -z "$result" ]; then
      result="no step failed, or not run: $(grep -m 1 '^error' "$logs/$name-build.log" | cut -c1-160)"
    fi
    note "break $name: '$result', wanted '$wanted'" "$good"
  else
    note "break $name: the line to change was not found" no
  fi
  cp "$logs/$name.before" "$file"
  touch "$file"
}

break_it no-app-id \
  'unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(app_id)) }.is_ok()' \
  '!HSTRING::from(app_id).is_empty()' \
  'an app posts a notification ... FAILED: the show is Err(Unavailable)'
break_it no-folders \
  'with_app_folders(config, own_folders, errors)' \
  'with_app_folders(config, |_| None, errors)' \
  "an app gets its folders ... FAILED: the app's folders is none"

echo "RESULTS"
printf '%s\n' "${summary[@]}"
level=notice
if [ "$failed" = 1 ]; then level=error; fi
tell() { # title, text
  local text=${2//'%'/%25}
  text=$(head -c 3900 <<<"$text")
  echo "::$level title=$1::${text//$'\n'/%0A}"
}
# GitHub keeps 4,096 characters a notice: the tests in one, the app and the breaks in another.
all=$(printf '%s\n' "${summary[@]}")
tell "Results: tests and gallery" "$(sed '/^an app with/,$d' <<<"$all")"
tell "Results: the app and the breaks" "$(sed -n '/^an app with/,$p' <<<"$all")"
level=notice
for name in gallery-check gallery-for-a-click; do
  if [ -f "$logs/$name.log" ]; then tell "Log of $name" "$(tail -n 40 "$logs/$name.log")"; fi
done
if [ -f "$logs/app.log" ]; then tell "Log of the app's host" "$(grep '^app log| ' "$logs/app.log")"; fi
# The compile errors and panics of the groups; the breaks' failures are wanted, so not theirs.
cat "$logs"/{host,picture-decoder,settings,windows-start}.log >"$logs/all.txt"
"$python" ../tools/annotate.py "$logs/all.txt"
exit "$failed"
