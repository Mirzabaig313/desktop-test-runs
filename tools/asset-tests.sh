#!/usr/bin/env bash
# The tests of an app's own pictures, of its files and of its small settings on a real Windows, then
# two breaks in this copy, each of which has to make one named test fail. Everything runs also after
# a failure, and the last lines have one result each.
#
# Usage: tools/asset-tests.sh <folder for the logs>     (from framebind/)
set -uo pipefail

logs=$1
python="$(command -v python3 || command -v python)"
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
# its own assertion. The file is put back.
break_it() { # name, file, old, new, test
  local name=$1 file=$2 old=$3 new=$4 test=$5 result good=no
  cp "$file" "$logs/$name.before"
  if "$python" - "$file" "$old" "$new" <<'PY'
import sys
path, old, new = sys.argv[1:]
text = open(path, encoding="utf-8", newline="").read()
assert text.count(old) == 1, (path, text.count(old))
open(path, "w", encoding="utf-8", newline="").write(text.replace(old, new))
PY
  then
    run "$name" cargo test --locked -p framebind-host --lib -- "$test" --nocapture
    result=$(ended "$name" "$test")
    if [ "$result" = FAILED ] && grep -q "panicked at .*assets.windows.tests.rs" "$logs/$name.log"; then
      good=yes
    fi
    note "break $name: $test ended as '${result:-not run}', wanted FAILED" "$good"
  else
    note "break $name: the line to change was not found" no
  fi
  cp "$logs/$name.before" "$file"
  touch "$file"
}

group host-files-and-assets cargo test --locked -p framebind-host --lib -- files:: assets:: --nocapture
# The tests only a Windows has, by name: a filter that finds none would pass too.
for test in a_junction_as_the_folder_is_none a_junction_is_refused_before_it_is_followed \
  a_junction_out_of_the_folder_is_refused another_case_is_not_found a_trailing_dot_is_not_found \
  a_drive_path_is_read_with_either_separator a_file_on_a_share_is_refused \
  another_name_of_a_file_is_refused; do
  result=$(ended host-files-and-assets "$test")
  good=no
  if [ "$result" = ok ]; then good=yes; fi
  note "  $test: ${result:-not run}" "$good"
done
group core-image cargo test --locked -p framebind-core --lib -- image::
group settings cargo test --locked --no-fail-fast -p framebind-settings
group settings-two-processes cargo test --locked -p framebind-settings --lib -- \
  two_processes_leave_a_whole_file --nocapture

windows=crates/framebind-host/src/assets/windows/mod.rs
break_it may_follow-always-true "$windows" \
  'std::fs::symlink_metadata(folder).is_ok_and(|folder| !folder.file_type().is_symlink())' \
  'std::fs::symlink_metadata(folder).is_ok_and(|folder| !folder.file_type().is_symlink()) || true' \
  a_junction_as_the_folder_is_none
break_it refuse_links-always-ok "$windows" \
  'fn refuse_links(path: &str, root_len: usize) -> Result<(), ImageError> {' \
  'fn refuse_links(path: &str, root_len: usize) -> Result<(), ImageError> { if root_len > 0 { return Ok(()); }' \
  a_junction_is_refused_before_it_is_followed

echo "RESULTS"
printf '%s\n' "${summary[@]}"
level=notice
if [ "$failed" = 1 ]; then level=error; fi
echo "::$level title=Results::$(printf '%s%%0A' "${summary[@]}")"
# The compile errors and panics of the groups; the breaks' panics are wanted, so not theirs.
cat "$logs"/{host-files-and-assets,core-image,settings,settings-two-processes}.log >"$logs/all.txt"
"$python" ../tools/annotate.py "$logs/all.txt"
exit "$failed"
