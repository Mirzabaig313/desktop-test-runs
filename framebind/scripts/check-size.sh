#!/usr/bin/env bash
# Enforces the file-length limit (AGENTS.md, "Size and clarity"): a file holds at most 3,500
# lines, source and test alike. 3,000 is the size to aim for; the check counts the files over it.
# A source file aims at 1,500 lines: the check lists the ones over it with their length and does
# not refuse them (rule 18: such a file is judged in review against one subject per file). A test
# module is always a file of its own: the check refuses one written inline in a Rust file.
#
# Usage:
#   scripts/check-size.sh             check; exit 1 on a file over its limit or an inline test module
#   scripts/check-size.sh --baseline  rewrite scripts/size-baseline.txt from the tree as it is
#   scripts/check-size.sh --root DIR  (before either) run on the tree in DIR; for the test
#
# Files that were already longer when the limit was set are listed in scripts/size-baseline.txt
# as "<lines> <path>". A listed file may shrink but never grow; when it shrinks, lower its entry
# (the check says so), and remove the entry once the file is within the limit. The list may only
# shrink: never add a file to it to get a new file past the check.
set -euo pipefail

LIMIT=3500
AIM=3000
SOURCE_AIM=1500

# Inline test modules that still exist (rule 18), each "<path>:<module name>". The list may only
# shrink: move the module into a file of its own, then remove the entry. Never add one.
KNOWN_INLINE_TEST_MODULES=(
  "crates/framebind-text/src/lib.rs:test_support" # `pub(crate) mod test_support`
)

framebind_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
if [ "${1:-}" = "--root" ]; then
  if [ $# -lt 2 ]; then
    echo "usage: $0 [--root DIR] [--baseline]" >&2
    exit 2
  fi
  framebind_dir="$(cd "$2" && pwd)"
  shift 2
fi
cd "$framebind_dir"
baseline_file="scripts/size-baseline.txt"

# Every hand-written code file: Rust, Kotlin, shell and TypeScript. Build output, the vendored
# adapter, generated code and recorded fixtures are not ours to split.
list_files() {
  find crates plugins examples android benchmarks scripts \
    -type f \( -name '*.rs' -o -name '*.kt' -o -name '*.kts' -o -name '*.java' -o -name '*.sh' -o -name '*.ts' \) \
    -not -path '*/target/*' -not -path '*/build/*' -not -path '*/.gradle/*' \
    -not -path '*/fixtures/*' -not -path 'crates/framebind-widgets/src/icons/mod.rs' |
    LC_ALL=C sort
}

line_count() {
  wc -l <"$1" | tr -d ' '
}

# Whether file $1 is a test file (aim 3,000) and not a source file (aim 1,500).
is_test_file() {
  case "$1" in
    */tests/* | */test/* | */androidTest/* | */tests.rs | *_test.rs | *_tests.rs | */test_support.rs | \
      *Test.kt | *Tests.kt | *Test.java | *-test.sh) return 0 ;;
    *) return 1 ;;
  esac
}

# The inline test modules in Rust file $1, one "<line> <name>" per line: a `mod name {` that
# follows `#[cfg(test)]` or a `#[cfg(all(test, ...))]` (other attributes, comments and blank
# lines may sit between, and the attribute may share the line), or a module named `tests` or
# `test` with a body. `#[cfg(test)] mod tests;`, `#[cfg(test)]` on any other item and
# `cfg(not(test))` or `cfg(any(test, ...))` are not inline test modules.
inline_test_module_lines() {
  awk '
    function modname(s) {
      match(s, /mod[ \t]+[A-Za-z0-9_]+/)
      s = substr(s, RSTART, RLENGTH)
      sub(/mod[ \t]+/, "", s)
      return s
    }
    # The attribute on this line is complete: it ends with a bracket (a comment may follow).
    function ends_attribute(s) { return s ~ /\][ \t]*(\/\/.*)?$/ }
    BEGIN {
      visibility = "(pub([(][^)]*[)])?[ \t]+)?"
      module = "^[ \t]*" visibility "mod[ \t]+[A-Za-z0-9_]+[ \t]*[{]"
      test_module = "^[ \t]*" visibility "mod[ \t]+tests?[ \t]*[{]"
      cfg_test = "^[ \t]*#\\[cfg[(]test[)]\\]"
      cfg_all = "^[ \t]*#\\[cfg[(]all[(]"
      armed = 0
      in_attribute = 0
    }
    in_attribute { if (ends_attribute($0)) in_attribute = 0; next }
    $0 ~ cfg_test {
      rest = $0
      sub(cfg_test, "", rest)
      while (rest ~ /^[ \t]*#!?\[[^]]*\]/) sub(/^[ \t]*#!?\[[^]]*\]/, "", rest)
      sub(/[ \t]*\/\/.*$/, "", rest)
      if (rest ~ /^[ \t]*$/) { armed = 1; next }
      if (rest ~ module) { print NR " " modname(rest) }
      armed = 0
      next
    }
    $0 ~ cfg_all {
      armed = ($0 !~ /not[(]test[)]/ && $0 ~ /[(, ]test[,)]/)
      if (!ends_attribute($0)) in_attribute = 1
      next
    }
    armed && /^[ \t]*(\/\/|$)/ { next }
    armed && /^[ \t]*#!?\[/ { if (!ends_attribute($0)) in_attribute = 1; next }
    $0 ~ module {
      if (armed || $0 ~ test_module) { print NR " " modname($0) }
      armed = 0
      next
    }
    { armed = 0 }
  ' "$1"
}

# Whether "<path>:<module name>" $1 is listed in KNOWN_INLINE_TEST_MODULES.
is_known_inline() {
  local entry
  # The `+` form: an empty array is an unbound variable under `set -u` on bash 3.2.
  for entry in ${KNOWN_INLINE_TEST_MODULES[@]+"${KNOWN_INLINE_TEST_MODULES[@]}"}; do
    if [ "$entry" = "$1" ]; then return 0; fi
  done
  return 1
}

# Refuses every inline test module in the Rust files except the listed ones (a listed module is
# one path and one name). Exit 1 when a module is refused or a listed module is gone.
check_inline_test_modules() {
  local file line name entry failed=0 hits
  while IFS= read -r file; do
    hits="$(inline_test_module_lines "$file")"
    while read -r line name; do
      [ -n "$line" ] || continue
      if is_known_inline "$file:$name"; then continue; fi
      echo "error: $file:$line: an inline test module \`$name\`; a test module is a file of its own (AGENTS.md rule 18)." >&2
      failed=1
    done <<<"$hits"
  done < <(list_files | grep '\.rs$')
  for entry in ${KNOWN_INLINE_TEST_MODULES[@]+"${KNOWN_INLINE_TEST_MODULES[@]}"}; do
    file="${entry%%:*}"
    name="${entry#*:}"
    # A missing file makes awk fail, and its message is not wanted: the entry is reported.
    if ! inline_test_module_lines "$file" 2>/dev/null | awk -v n="$name" '$2 == n { found = 1 } END { exit !found }'; then
      echo "error: $file has no inline test module \`$name\` now; remove it from KNOWN_INLINE_TEST_MODULES." >&2
      failed=1
    fi
  done
  return "$failed"
}

# Prints the source files over SOURCE_AIM lines, longest first, with the count before them.
report_source_files_over_aim() {
  local file lines list=""
  while IFS= read -r file; do
    if is_test_file "$file"; then continue; fi
    lines="$(line_count "$file")"
    if [ "$lines" -gt "$SOURCE_AIM" ]; then list+="$lines $file"$'\n'; fi
  done < <(list_files)
  echo "source files over $SOURCE_AIM lines (judged in review, not refused): $(printf '%s' "$list" | grep -c . || true)"
  if [ -n "$list" ]; then
    printf '%s' "$list" | sort -rn | awk '{ print "  " $1 " " $2 }'
  fi
}

write_baseline() {
  local file lines
  {
    echo "# Files longer than the limit on the day it was set (3,500 lines since 2026-11-18). See check-size.sh."
    echo "# <lines> <path>. An entry may only go down; remove it when the file is within the limit."
    while IFS= read -r file; do
      lines="$(line_count "$file")"
      if [ "$lines" -gt "$LIMIT" ]; then
        echo "$lines $file"
      fi
    done < <(list_files)
  } >"$baseline_file"
  echo "wrote $baseline_file ($(grep -vc '^#' "$baseline_file") files)"
}

# The recorded length of file $1, or nothing when it is not listed.
baseline_of() {
  awk -v f="$1" '$0 !~ /^#/ && $2 == f { print $1; exit }' "$baseline_file"
}

check() {
  local file lines limit recorded failed=0 shrunk=0 over_aim=0
  while IFS= read -r file; do
    lines="$(line_count "$file")"
    limit="$LIMIT"
    recorded="$(baseline_of "$file")"
    if [ "$lines" -gt "$AIM" ]; then over_aim=$((over_aim + 1)); fi
    if [ -z "$recorded" ]; then
      if [ "$lines" -gt "$limit" ]; then
        echo "error: $file has $lines lines; the limit is $limit. Split it." >&2
        failed=1
      fi
    elif [ "$lines" -gt "$recorded" ]; then
      echo "error: $file grew from $recorded to $lines lines; it is over the limit of $limit and may only shrink." >&2
      failed=1
    elif [ "$lines" -lt "$recorded" ]; then
      echo "note: $file shrank from $recorded to $lines lines; lower its entry in $baseline_file." >&2
      shrunk=1
    fi
  done < <(list_files)
  # An entry for a file that is gone or within its limit must be removed.
  while read -r recorded file; do
    if [ ! -f "$file" ]; then
      echo "error: $baseline_file lists $file, which no longer exists; remove the entry." >&2
      failed=1
    elif [ "$(line_count "$file")" -le "$LIMIT" ]; then
      echo "error: $file is within its limit now; remove its entry from $baseline_file." >&2
      failed=1
    fi
  done < <(grep -v '^#' "$baseline_file")
  check_inline_test_modules || failed=1
  if [ "$failed" -ne 0 ]; then exit 1; fi
  if [ "$shrunk" -eq 0 ]; then echo "file sizes: ok"; else echo "file sizes: ok (entries to lower, see notes)"; fi
  echo "files over $AIM lines (the size to aim for): $over_aim"
  report_source_files_over_aim
}

case "${1:-}" in
  "") check ;;
  --baseline) write_baseline ;;
  *)
    echo "usage: $0 [--root DIR] [--baseline]" >&2
    exit 2
    ;;
esac
