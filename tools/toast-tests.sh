#!/usr/bin/env bash
# The tests of the notifications plugin's Windows half on a real Windows, then breaks in this copy,
# each of which has to make one named test fail. Everything runs also after a failure, and the last
# lines have one result each.
#
# Usage: tools/toast-tests.sh <folder for the logs>     (from framebind/)
set -uo pipefail

logs=$1
python="$(command -v python3 || command -v python)"
package=framebind-plugin-notifications-desktop
summary=()
failed=0

note() { # result line, and whether it is good
  summary+=("$1")
  if [ "$2" != yes ]; then failed=1; fi
}

# Runs one cargo call into the log $1.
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
}

# One text of a source file changed, which must be there once; then the named test has to fail in
# an assertion of the module's tests. The file is put back.
break_it() { # name, file, old, new, test
  local name=$1 file=plugins/notifications/desktop/src/toast/$2 old=$3 new=$4 test=$5 result good=no
  cp "$file" "$logs/$name.before"
  if "$python" - "$file" "$old" "$new" <<'PY'
import sys
path, old, new = sys.argv[1:]
text = open(path, encoding="utf-8", newline="").read()
assert text.count(old) == 1, (path, text.count(old))
open(path, "w", encoding="utf-8", newline="").write(text.replace(old, new))
PY
  then
    run "$name" cargo test --locked -p "$package" --lib -- "$test" --include-ignored
    result=$(ended "$name" "$test")
    if [ "$result" = FAILED ] && grep -qE "panicked at .*src.toast.tests" "$logs/$name.log"; then
      good=yes
    fi
    # One that does not compile tells nothing of the test, and fails this script as one that is missed.
    if [ -z "$result" ]; then
      result="not run: $(grep -m 1 '^error' "$logs/$name.log" | cut -c1-160)"
    fi
    note "break $name: $test ended as '$result', wanted FAILED" "$good"
  else
    note "break $name: the line to change was not found" no
  fi
  cp "$logs/$name.before" "$file"
  touch "$file"
}

group rust-half cargo test --locked -p framebind-plugin-notifications --lib
# By hand: a test that opens the settings, for a person to look at.
export FRAMEBIND_TOAST_NOTES
FRAMEBIND_TOAST_NOTES="$(cygpath --windows "$logs/said.txt")"
group toasts cargo test --locked -p "$package" --lib -- --include-ignored --skip by_hand --test-threads=1
unset FRAMEBIND_TOAST_NOTES
# The tests only a Windows has, by name: a filter that finds none would pass too.
for test in markup_in_a_title_stays_text a_toast_has_its_name_and_no_mirror \
  a_document_is_made_on_any_thread two_new_class_ids_differ a_bad_app_id_is_not_forgotten \
  the_registry_keeps_texts_alone a_show_a_replacement_and_removals_hold \
  a_show_behind_a_removal_stays a_scheduled_toast_arrives_within_a_second \
  a_newer_show_beats_one_that_comes_due a_closed_half_removes_once_more \
  every_id_is_shown_and_cleared_at_once \
  a_schedule_is_replaced_removed_and_comes the_first_notification_writes_the_keys \
  two_threads_make_one_class a_clear_in_the_queue_holds_at_the_close \
  the_apps_window_gives_its_title a_minimised_window_is_restored \
  a_call_hands_its_launch_text_to_the_door a_closed_door_is_a_failed_call \
  a_panic_does_not_leave_the_callback every_object_of_the_class_is_freed \
  a_revoked_class_lets_go_of_its_door; do
  result=$(ended toasts "$test")
  good=no
  if [ "$result" = ok ]; then good=yes; fi
  note "  $test: ${result:-not run}" "$good"
done

# By itself, in a program that no other test used before it.
export FRAMEBIND_TOAST_NOTES
FRAMEBIND_TOAST_NOTES="$(cygpath --windows "$logs/alone.txt")"
group newer-show-alone cargo test --locked -p "$package" --lib -- --include-ignored a_newer_show_beats_one_that_comes_due
unset FRAMEBIND_TOAST_NOTES

# Taps between processes: a program with no harness, so its own last line says how it ended.
taps=FAILED
if run taps cargo test --locked -p "$package" --test tap_server -- --run &&
  grep -q '^tap_server: all steps ... ok$' "$logs/taps.log"; then
  taps=passed
fi
note "taps between processes: $taps" "$([ "$taps" = passed ] && echo yes || echo no)"
while IFS= read -r line; do summary+=("  $line"); done < <(grep '^tap_server: ' "$logs/taps.log")

break_it any-length-of-launch-text activator.rs \
  '(0..=MAX_LAUNCH_UNITS)' '(0..=9_999)' \
  a_call_hands_its_launch_text_to_the_door
break_it an-object-that-stays activator.rs \
  'if left == 0 {' 'if left == 77 {' \
  every_object_of_the_class_is_freed
break_it the-title-pasted post.rs \
  'document.LoadXml(&HSTRING::from(FRAME))?;' \
  'document.LoadXml(&HSTRING::from(FRAME.replace("/></visual>", &format!("><text>{}</text></binding></visual>", toast.title.as_str()))))?;' \
  markup_in_a_title_stays_text
break_it one-toast-is-mirrored post.rs \
  $'NotificationMirroring::Disabled)?;\n    Ok(notification)\n}\n\n/// [`notification`]' \
  $'NotificationMirroring::Allowed)?;\n    Ok(notification)\n}\n\n/// [`notification`]' \
  a_toast_has_its_name_and_no_mirror
break_it a-schedule-stays history.rs \
  'is_refused: notifier.RemoveFromSchedule(&toast).is_err(),' 'is_refused: false,' \
  a_schedule_is_replaced_removed_and_comes
break_it a-key-stays registry.rs \
  'RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key))' \
  'RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(format!("{key}-other")))' \
  the_first_notification_writes_the_keys

echo "RESULTS"
printf '%s\n' "${summary[@]}"
level=notice
if [ "$failed" = 1 ]; then level=error; fi
echo "::$level title=Results::$(printf '%s%%0A' "${summary[@]}")"
tell() { # title, file, and the lines of it
  local text
  text=$(tr -d '\r' <"$2" | grep -E "$3" | head -c 3900)
  echo "::notice title=$1::${text//$'\n'/%0A}"
}
tell "What Windows did" "$logs/said.txt" '^a (show|class|scheduled)|took too long'
tell "All 24 at once" "$logs/said.txt" '^all: '
tell "What the center had" "$logs/said.txt" '^(shows|after a close): '
tell "What it had for one test alone" "$logs/alone.txt" 'the center has'
# The compile errors and panics of the groups; the breaks' panics are wanted, so not theirs.
cat "$logs"/{rust-half,toasts,taps}.log >"$logs/all.txt"
"$python" ../tools/annotate.py "$logs/all.txt"
exit "$failed"
