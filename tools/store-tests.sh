#!/usr/bin/env bash
# The tests of the secure store's Windows half on a real Windows, then breaks in this copy, each of
# which has to make one named test fail. Everything runs also after a failure, and the last lines
# have one result each.
#
# Usage: tools/store-tests.sh <folder for the logs>     (from framebind/)
set -uo pipefail

logs=$1
python="$(command -v python3 || command -v python)"
package=framebind-plugin-secure-store-desktop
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

# How the test whose name ends in $2 ended in the log $1: ok, FAILED, or nothing. With --nocapture
# its own lines can stand between its name and its result.
ended() {
  grep -A200 -E "^test ([^ ]*::)?$2 " "$logs/$1.log" | grep -oE '(ok|FAILED)$' | head -n 1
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
# an assertion of the crate's tests. The file is put back.
break_it() { # name, file, old, new, test
  local name=$1 file=plugins/secure-store/desktop/src/$2 old=$3 new=$4 test=$5 result good=no
  cp "$file" "$logs/$name.before"
  if "$python" - "$file" "$old" "$new" <<'PY'
import sys
path, old, new = sys.argv[1:]
text = open(path, encoding="utf-8", newline="").read()
assert text.count(old) == 1, (path, text.count(old))
open(path, "w", encoding="utf-8", newline="").write(text.replace(old, new))
PY
  then
    run "$name" cargo test --locked -p "$package" --lib -- "$test" --nocapture
    result=$(ended "$name" "$test")
    if [ "$result" = FAILED ] && grep -qE "panicked at .*src.(win32|blob_files|blob).tests" "$logs/$name.log"; then
      good=yes
    fi
    note "break $name: $test ended as '${result:-not run}', wanted FAILED" "$good"
  else
    note "break $name: the line to change was not found" no
  fi
  cp "$logs/$name.before" "$file"
  touch "$file"
}

group rust-half cargo test --locked -p framebind-plugin-secure-store --lib
export FRAMEBIND_STORE_NOTES
FRAMEBIND_STORE_NOTES="$(cygpath --windows "$logs/said.txt")"
group store cargo test --locked -p "$package" --lib -- --test-threads=1
unset FRAMEBIND_STORE_NOTES
# The tests only a Windows has, by name: a filter that finds none would pass too.
for test in windows_gives_the_fixed_digest what_is_encrypted_is_the_fixed_vector \
  another_entropy_opens_nothing a_changed_file_gives_no_wrong_secret \
  a_file_with_another_start_is_safe a_cut_file_never_opens another_environment_is_noted trailing_bytes_never_open \
  the_opened_block_is_wiped_before_its_free a_reserved_id_keeps_its_secrets \
  windows_names_the_users_folder the_sweep_leaves_another_processs_file \
  nobody_takes_a_puts_file_away a_scanner_that_lets_go_stops_no_put \
  a_scanner_that_stays_keeps_the_old_file a_file_found_in_another_case_is_ours \
  a_file_open_elsewhere_is_replaced_if_shared a_long_folder_is_no_hindrance \
  a_file_is_renamed_and_deleted_by_its_handle a_sweep_beside_puts_takes_no_secret \
  a_killed_put_keeps_one_value two_processes_leave_a_whole_file the_files_pass_the_shared_checks; do
  result=$(ended store "$test")
  good=no
  if [ "$result" = ok ]; then good=yes; fi
  note "  $test: ${result:-not run}" "$good"
done

break_it no-wipe-before-the-free win32/dpapi.rs \
  'unsafe { slice::from_raw_parts_mut(start.as_ptr(), self.len) }.zeroize();' \
  'let _ = unsafe { slice::from_raw_parts_mut(start.as_ptr(), self.len) };' \
  the_opened_block_is_wiped_before_its_free
break_it a-shared-temporary-file win32/files.rs \
  '        .share_mode(0)
        .custom_flags(FILE_FLAG_WRITE_THROUGH.0)' \
  '        .share_mode(7)
        .custom_flags(FILE_FLAG_WRITE_THROUGH.0)' \
  nobody_takes_a_puts_file_away
break_it no-second-try blob_files/mod.rs \
  'const HELD: [i32; 3] = [5, 32, 33];' 'const HELD: [i32; 3] = [-1, -2, -3];' \
  a_scanner_that_lets_go_stops_no_put

break_it no-digest-check blob/basic.rs \
  '    if *found != *digest(protector, owner, secret)? {' '    if false {' \
  what_opens_is_the_exact_secret
break_it no-posix-rename win32/files.rs \
  'RENAME_REPLACE | RENAME_POSIX, &to' 'RENAME_REPLACE, &to' \
  a_file_open_elsewhere_is_replaced_if_shared

# A minute of what the crate did before: closed, renamed and swept by name. It passes whatever it
# finds; its note says how often a stored file was gone.
# `unset` above took the value too.
export FRAMEBIND_STORE_NOTES
FRAMEBIND_STORE_NOTES="$(cygpath --windows "$logs/said.txt")"
group the-old-way-by-name cargo test --locked -p "$package" --lib -- --ignored \
  a_sweep_by_name_can_take_a_file
unset FRAMEBIND_STORE_NOTES

# A note that is missing is no answer.
for start in 'added=' 'wrong entropy:' 'trailing bytes:' 'these can be changed' 'puts=100' 'beside a sweep:' \
  'a rename over a file held with sharing 0' 'step folder:' 'the old way by name:'; do
  if ! grep -qF "$start" "$logs/said.txt"; then note "note '$start': NOT THERE" no; fi
done
if grep -q 'COULD NOT' "$logs/said.txt"; then note 'a step could not be made: see what Windows said' no; fi

echo "RESULTS"
printf '%s\n' "${summary[@]}"
level=notice
if [ "$failed" = 1 ]; then level=error; fi
echo "::$level title=Results::$(printf '%s%%0A' "${summary[@]}")"
said=$(tr -d '\r' <"$logs/said.txt" | head -c 3900)
echo "::notice title=What Windows said::${said//$'\n'/%0A}"
# The compile errors and panics of the groups; the breaks' panics are wanted, so not theirs.
cat "$logs"/{rust-half,store}.log >"$logs/all.txt"
"$python" ../tools/annotate.py "$logs/all.txt"
exit "$failed"
