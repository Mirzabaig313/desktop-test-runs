#!/usr/bin/env bash
# Tests check-size.sh on small trees built in a temporary folder: files of chosen lengths, and the
# source snippets kept in scripts/fixtures/check-size/ (inline test modules and the cases that
# look like one). Needs no device and no build. Each case runs the script with --root on its own
# tree, so the real tree and the real baseline are never read.
# CHECK_SIZE_SCRIPT points the test at another copy of the script (to break a line of it and see
# its case fail).
# Usage: scripts/check-size-test.sh (exits non-zero when a case fails)
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fixtures="$here/fixtures/check-size"
script="${CHECK_SIZE_SCRIPT:-$here/check-size.sh}"
# The system bash on macOS is 3.2, the oldest the script has to run under.
shell=/bin/bash
if [ ! -x "$shell" ]; then shell=bash; fi
work="$(mktemp -d "${TMPDIR:-/tmp}/check-size-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
failed=0
cases=0

check() {
  cases=$((cases + 1))
  if [ "$2" = "$3" ]; then
    echo "ok   $1"
  else
    echo "FAIL $1: got '$2', want '$3'"
    failed=1
  fi
}

# yes when text $1 contains $2, else no.
has() {
  if [[ $1 == *"$2"* ]]; then echo yes; else echo no; fi
}

# The file the script lists as holding one inline test module, and the module's name.
known=crates/framebind-text/src/lib.rs
known_name=test_support

# A fresh tree $1 with the folders the script scans, an empty baseline and the listed file with
# its one inline module (a tree without it fails, as the real one would); sets $root.
new_tree() {
  root="$work/$1"
  mkdir -p "$root/crates/demo/src" "$root/scripts" "$root/plugins" "$root/examples" "$root/android" "$root/benchmarks" "$root/$(dirname "$known")"
  printf '%s\n' '# test baseline' >"$root/scripts/size-baseline.txt"
  cp "$fixtures/known-module.rs" "$root/$known"
}

# Writes $2 lines to the file $1 (relative to the tree).
lines_file() {
  mkdir -p "$(dirname "$root/$1")"
  awk -v n="$2" 'BEGIN { for (i = 0; i < n; i++) print "// line" }' >"$root/$1"
}

# Copies fixture $1 to $2 (relative to the tree).
put_fixture() {
  mkdir -p "$(dirname "$root/$2")"
  cp "$fixtures/$1" "$root/$2"
}

baseline() {
  printf '%s\n' "$@" >>"$root/scripts/size-baseline.txt"
}

# Runs the script on $root: sets $out (stdout), $err (stderr) and $status.
run() {
  status=0
  "$shell" "$script" --root "$root" "$@" >"$work/out" 2>"$work/err" || status=$?
  out="$(command cat "$work/out")"
  err="$(command cat "$work/err")"
}

# --- The limit of 3,500 lines -----------------------------------------------------------------
new_tree limit-at
lines_file crates/demo/src/big.rs 3500
run
check limit-at-status "$status" 0
check limit-at-says "$out" "$(printf 'file sizes: ok\nfiles over 3000 lines (the size to aim for): 1\nsource files over 1500 lines (judged in review, not refused): 1\n  3500 crates/demo/src/big.rs')"

new_tree limit-over
lines_file crates/demo/src/big.rs 3501
run
check limit-over-status "$status" 1
check limit-over-says "$(has "$err" 'error: crates/demo/src/big.rs has 3501 lines; the limit is 3500. Split it.')" yes

# --- The count of files over 3,000 lines --------------------------------------------------------
new_tree aim-count
lines_file crates/demo/src/a.rs 3000
lines_file crates/demo/src/b.rs 3001
lines_file crates/demo/src/tests.rs 3400
run
check aim-count-status "$status" 0
check aim-count-says "$(has "$out" 'files over 3000 lines (the size to aim for): 2')" yes

# --- The baseline: a listed file may shrink, never grow ---------------------------------------
new_tree baseline-same
lines_file crates/demo/src/big.rs 3600
baseline '3600 crates/demo/src/big.rs'
run
check baseline-same-status "$status" 0
check baseline-same-says "$(has "$out" 'file sizes: ok')" yes

new_tree baseline-grew
lines_file crates/demo/src/big.rs 3601
baseline '3600 crates/demo/src/big.rs'
run
check baseline-grew-status "$status" 1
check baseline-grew-says "$(has "$err" 'error: crates/demo/src/big.rs grew from 3600 to 3601 lines')" yes

new_tree baseline-shrank
lines_file crates/demo/src/big.rs 3550
baseline '3600 crates/demo/src/big.rs'
run
check baseline-shrank-status "$status" 0
check baseline-shrank-note "$(has "$err" 'note: crates/demo/src/big.rs shrank from 3600 to 3550 lines')" yes
check baseline-shrank-ok "$(has "$out" 'file sizes: ok (entries to lower, see notes)')" yes

new_tree baseline-within
lines_file crates/demo/src/big.rs 100
baseline '3600 crates/demo/src/big.rs'
run
check baseline-within-status "$status" 1
check baseline-within-says "$(has "$err" 'error: crates/demo/src/big.rs is within its limit now; remove its entry')" yes

new_tree baseline-gone
baseline '3600 crates/demo/src/gone.rs'
run
check baseline-gone-status "$status" 1
check baseline-gone-says "$(has "$err" 'lists crates/demo/src/gone.rs, which no longer exists; remove the entry.')" yes

new_tree baseline-write
lines_file crates/demo/src/big.rs 3600
lines_file crates/demo/src/edge.rs 3500
run --baseline
check baseline-write-status "$status" 0
check baseline-write-entry "$(grep -c '^3600 crates/demo/src/big.rs$' "$root/scripts/size-baseline.txt")" 1
check baseline-write-only-over-limit "$(grep -vc '^#' "$root/scripts/size-baseline.txt")" 1
run
check baseline-write-then-check "$status" 0

# --- Usage --------------------------------------------------------------------------------------
new_tree usage
run --nonsense
check usage-status "$status" 2
check usage-says "$(has "$err" 'usage:')" yes

# --- Source files over 1,500 lines: listed with their length, never refused --------------------
new_tree over-aim
lines_file crates/demo/src/a.rs 1501
lines_file crates/demo/src/b.rs 1600
lines_file crates/demo/src/edge.rs 1500
lines_file crates/demo/src/mytest_support.rs 1503
lines_file scripts/thing.sh 1502
# One test file for each pattern the script knows (each is over 1,500 lines and none is listed).
lines_file crates/demo/src/tests.rs 1700
lines_file crates/demo/tests/big.rs 1700
lines_file crates/demo/src/fling_test.rs 1700
lines_file crates/demo/src/fling_tests.rs 1700
lines_file crates/demo/src/test_support.rs 1700
lines_file android/host/src/test/kotlin/Fixture.kt 1700
lines_file android/host/src/androidTest/kotlin/Screen.kt 1700
lines_file android/host/src/main/kotlin/PluginTest.kt 1700
lines_file android/host/src/main/kotlin/PluginTests.kt 1700
lines_file android/host/src/main/java/PluginTest.java 1700
lines_file scripts/thing-test.sh 1700
run
check over-aim-status "$status" 0
check over-aim-header "$(has "$out" 'source files over 1500 lines (judged in review, not refused): 4')" yes
check over-aim-longest-first "$(printf '%s\n' "$out" | grep -A1 'judged in review' | tail -1)" '  1600 crates/demo/src/b.rs'
check over-aim-lists-a "$(printf '%s\n' "$out" | grep -c '^  1501 crates/demo/src/a.rs$')" 1
check over-aim-lists-script "$(printf '%s\n' "$out" | grep -c '^  1502 scripts/thing.sh$')" 1
check over-aim-lists-look-alike "$(printf '%s\n' "$out" | grep -c '^  1503 crates/demo/src/mytest_support.rs$')" 1
check over-aim-not-edge "$(has "$out" 'edge.rs')" no
check over-aim-not-test-files "$(printf '%s\n' "$out" | grep -c '1700')" 0

new_tree over-aim-none
lines_file crates/demo/src/a.rs 1500
run
check over-aim-none-status "$status" 0
check over-aim-none-count "$(has "$out" 'source files over 1500 lines (judged in review, not refused): 0')" yes
check over-aim-none-no-list "$(printf '%s\n' "$out" | grep -c '^  [0-9]')" 0

# --- An inline test module is refused, the cases that look like one are not --------------------
inline_fails() {
  new_tree "$1"
  put_fixture "$2" crates/demo/src/lib.rs
  run
  check "$1-status" "$status" 1
  check "$1-names-file-and-line" "$(has "$err" "error: crates/demo/src/lib.rs:$3: an inline test module")" yes
  check "$1-one-line" "$(printf '%s\n' "$err" | grep -c 'inline test module')" 1
}
inline_passes() {
  new_tree "$1"
  put_fixture "$2" crates/demo/src/lib.rs
  run
  check "$1-status" "$status" 0
  check "$1-no-complaint" "$(has "$err" 'inline test module')" no
}

inline_fails inline-module inline-module.rs 7
inline_fails inline-module-attributes inline-module-attributes.rs 11
inline_fails inline-module-oneline inline-module-oneline.rs 6
inline_fails inline-bare-tests bare-tests-module.rs 6
inline_fails inline-comment-between comment-between.rs 8
inline_passes inline-file-module file-module.rs
inline_fails inline-attribute-bracket attribute-with-bracket.rs 8
inline_fails inline-cfg-all-test cfg-all-test.rs 7
inline_fails inline-cfg-test-comment cfg-test-comment.rs 7
inline_fails inline-pub-in-path pub-in-path.rs 6
inline_fails inline-same-line-attributes same-line-attributes.rs 6
inline_passes inline-cfg-not-test cfg-not-test.rs
inline_passes inline-test-item-module test-item-module.rs

new_tree inline-says-why
put_fixture inline-module.rs crates/demo/src/lib.rs
run
check inline-says-why-rule "$(has "$err" 'a test module is a file of its own (AGENTS.md rule 18)')" yes

# A module in a Kotlin or shell file is not Rust: only .rs files are read for it.
new_tree inline-rs-only
put_fixture inline-module.rs crates/demo/src/Lib.kt
put_fixture inline-module.rs scripts/not-rust.sh
run
check inline-rs-only-status "$status" 0

# --- The one known inline module, listed by path -------------------------------------------------
new_tree known-passes
run
check known-passes-status "$status" 0
check known-passes-no-complaint "$(has "$err" 'inline test module')" no

new_tree known-second
put_fixture known-two-modules.rs "$known"
run
check known-second-status "$status" 1
check known-second-names-line "$(has "$err" "error: $known:14: an inline test module")" yes
check known-second-only-second "$(printf '%s\n' "$err" | grep -c 'inline test module')" 1

new_tree known-moved-out
put_fixture known-no-module.rs "$known"
run
check known-moved-out-status "$status" 1
check known-moved-out-says "$(has "$err" "error: $known has no inline test module \`$known_name\` now; remove it from KNOWN_INLINE_TEST_MODULES")" yes

new_tree known-file-missing
rm "$root/$known"
run
check known-file-missing-status "$status" 1
check known-file-missing-says "$(has "$err" "error: $known has no inline test module \`$known_name\` now; remove it from KNOWN_INLINE_TEST_MODULES")" yes
check known-file-missing-no-awk-noise "$(has "$err" "can't open")" no

new_tree known-other-file
put_fixture known-module.rs crates/demo/src/lib.rs
run
check known-other-file-status "$status" 1
check known-other-file-names-file "$(has "$err" 'error: crates/demo/src/lib.rs:7: an inline test module')" yes

# The entry pins the module's name: another inline module in the listed file is refused, and the
# listed one is reported gone.
new_tree known-renamed
put_fixture known-renamed-module.rs "$known"
run
check known-renamed-status "$status" 1
check known-renamed-refuses-new "$(has "$err" "error: $known:7: an inline test module \`tests\`")" yes
check known-renamed-reports-old "$(has "$err" "error: $known has no inline test module \`$known_name\` now")" yes

# --- An empty list (the state after the last module moves out), under bash 3.2 --------------------
# A copy of the script without its one entry: an empty array under `set -u` fails on bash 3.2 when
# it is expanded the plain way.
sed '/^  "crates\/framebind-text\/src\/lib.rs:test_support"/d' "$script" >"$work/empty-list.sh"
check empty-list-copy-differs "$(if cmp -s "$script" "$work/empty-list.sh"; then echo same; else echo differs; fi)" differs
check empty-list-is-empty "$(grep -c '^  "crates/' "$work/empty-list.sh" || true)" 0
new_tree empty-list-clean
rm "$root/$known"
status=0
"$shell" "$work/empty-list.sh" --root "$root" >"$work/out" 2>"$work/err" || status=$?
check empty-list-clean-status "$status" 0
check empty-list-clean-stderr "$(command cat "$work/err")" ""
new_tree empty-list-refuses
status=0
"$shell" "$work/empty-list.sh" --root "$root" >"$work/out" 2>"$work/err" || status=$?
check empty-list-refuses-status "$status" 1
check empty-list-refuses-says "$(has "$(command cat "$work/err")" "error: $known:7: an inline test module")" yes

# --- The real tree as the script knows it --------------------------------------------------------
check known-list-is-one "$(grep -c '^  "crates/' "$script")" 1
check known-list-pins-the-name "$(grep -c "^  \"$known:$known_name\"" "$script")" 1

if [ "$failed" -ne 0 ]; then
  echo "check-size-test: FAILED"
  exit 1
fi
echo "check-size-test: $cases checks passed"
