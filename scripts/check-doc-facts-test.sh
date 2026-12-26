#!/usr/bin/env bash
# Tests check-doc-facts.sh on a small source tree and doc tables kept in
# scripts/fixtures/doc-facts/ (tree/ holds Rust and Kotlin files that define the constants;
# agree.md, differs.md, ... are the docs). Needs no device and no build. The unit and one-row
# cases write a one-row doc into a temporary folder and run the script on the same tree.
# CHECK_DOC_FACTS_SCRIPT points the test at another copy of the script (to break a line of it
# and see its case fail).
# Usage: scripts/check-doc-facts-test.sh (exits non-zero when a case fails)
# The docs write names in backticks; single quotes keep them literal.
# shellcheck disable=SC2016
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fixtures="$here/fixtures/doc-facts"
tree="$fixtures/tree"
script="${CHECK_DOC_FACTS_SCRIPT:-$here/check-doc-facts.sh}"
work="$(mktemp -d "${TMPDIR:-/tmp}/check-doc-facts-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
failed=0

check() {
  if [ "$2" = "$3" ]; then
    echo "ok   $1"
  else
    echo "FAIL $1: got '$2', want '$3'"
    failed=1
  fi
}

# Runs the script on doc $1 and the fixture tree: sets $out (both streams) and $status.
run_doc() {
  status=0
  out="$(bash "$script" --doc "$1" --root "$tree" 2>&1)" || status=$?
}

# A doc with the one row "| $1 | $2 | $3 | x |" under the section's heading.
one_row_doc() {
  printf '%s\n' '## 14. Limits and invariants' '' '| Name | Value | File | When exceeded |' '| --- | --- | --- | --- |' "| $1 | $2 | $3 | x |" >"$work/row.md"
}

# Passes when the one row agrees with the tree: exit 0 and no "row" line.
row_passes() {
  one_row_doc "$2" "$3" "$4"
  run_doc "$work/row.md"
  check "$1" "$status" 0
  if [ "$status" -ne 0 ]; then echo "     $out"; fi
}

# Fails with exactly one problem line that contains $5.
row_fails() {
  one_row_doc "$2" "$3" "$4"
  run_doc "$work/row.md"
  check "$1-status" "$status" 1
  check "$1-one-line" "$(printf '%s\n' "$out" | grep -c 'check-doc-facts: row ')" 1
  check "$1-says" "$(if [[ $out == *"$5"* ]]; then echo yes; else echo "no: $out"; fi)" yes
}

app_file='`framebind-core/src/app.rs`'
twins_file='`framebind-core/src/twins.rs`'

# --- A table and a tree that agree ------------------------------------------------------------
run_doc "$fixtures/agree.md"
check agree-status "$status" 0
check agree-summary "$out" "check-doc-facts: 12 rows, 15 constants agree"

# --- The count of public items: the default run compares it, --doc reads the limits table alone --
# Runs the script with no --doc on a copy of the tree whose reference page is fixture $1.
run_count() {
  rm -rf "$work/count" && cp -R "$tree" "$work/count" && mkdir -p "$work/count/docs/reference" "$work/count/docs/public-api"
  cp "$fixtures/agree.md" "$work/count/docs/architecture.md"
  cp "$fixtures/public-items.txt" "$work/count/docs/public-api/framebind-core.txt"
  if [ -n "$1" ]; then cp "$fixtures/$1" "$work/count/docs/reference/framebind-core.md"; fi
  status=0
  out="$(bash "$script" --root "$work/count" 2>&1)" || status=$?
}
run_count items-agree.md
check count-agrees "$status" 0
check count-agrees-summary "$out" "check-doc-facts: 12 rows, 15 constants agree, and 1003 public items"
run_count items-differ.md
check count-differs-status "$status" 1
check count-differs-says "$(if [[ $out == *'row `Total`'*'is 1,002 in the doc and 1003 in docs/public-api/framebind-core.txt'* ]]; then echo yes; else echo "no: $out"; fi)" yes
run_count ''
check count-no-page-status "$status" 1
check count-no-page-says "$(if [[ $out == *'row `Total`'*'no single row'* ]]; then echo yes; else echo "no: $out"; fi)" yes

# --- A value that differs: the row and the file are named -------------------------------------
run_doc "$fixtures/differs.md"
check differs-status "$status" 1
check differs-names-row "$(if [[ $out == *'row `MAX_LAYOUT_ROUNDS`'* ]]; then echo yes; else echo "no: $out"; fi)" yes
check differs-names-file "$(if [[ $out == *'crates/framebind-core/src/app.rs'* ]]; then echo yes; else echo no; fi)" yes
check differs-values "$(if [[ $out == *'is 4 in the doc'*'and 3 in'* ]]; then echo yes; else echo "no: $out"; fi)" yes
check differs-one-problem "$(printf '%s\n' "$out" | grep -c 'check-doc-facts: row ')" 1

# --- A constant missing from its file ---------------------------------------------------------
run_doc "$fixtures/missing-const.md"
check missing-const-status "$status" 1
check missing-const-says "$(if [[ $out == *'`NO_SUCH_LIMIT` is not defined in'*'app.rs'* ]]; then echo yes; else echo "no: $out"; fi)" yes
check missing-const-one-problem "$(printf '%s\n' "$out" | grep -c 'check-doc-facts: row ')" 1

# --- A file that does not exist ---------------------------------------------------------------
run_doc "$fixtures/missing-file.md"
check missing-file-status "$status" 1
check missing-file-says "$(if [[ $out == *'file `framebind-core/src/gone.rs` does not exist'* ]]; then echo yes; else echo "no: $out"; fi)" yes
check missing-file-one-problem "$(printf '%s\n' "$out" | grep -c 'check-doc-facts: row ')" 1

# --- Digit separators in the doc against Rust's ------------------------------------------------
run_doc "$fixtures/separators.md"
check separators-status "$status" 0
check separators-summary "$out" "check-doc-facts: 3 rows, 3 constants agree"

# --- Kotlin: `const val NAME =`, `val NAME: T =`, hex, shl, a reference ----------------------
run_doc "$fixtures/kotlin.md"
check kotlin-status "$status" 0
check kotlin-summary "$out" "check-doc-facts: 8 rows, 8 constants agree"
row_fails kotlin-differs '`MAX_PASTE_UNITS`' '256 Ki' '`Clipboard.kt`' 'MAX_PASTE_UNITS'

# --- Units: every unit the real table uses, and a wrong unit fails ----------------------------
run_doc "$fixtures/units.md"
check units-status "$status" 0
if [ "$status" -ne 0 ]; then echo "$out"; fi
check units-summary "$out" "check-doc-facts: 14 rows, 14 constants agree"
row_passes unit-ms '`LONG_PRESS_MS`' '500 ms' "$app_file"
row_fails unit-ms-wrong-s '`LONG_PRESS_MS`' '500 s' "$app_file" 'LONG_PRESS_MS'
row_passes unit-ms-into-ns '`MAX_STEP_NS`' '64 ms' "$app_file"
row_fails unit-ms-into-ns-wrong '`MAX_STEP_NS`' '64 s' "$app_file" 'MAX_STEP_NS'
row_passes unit-s-into-ns '`TIME_JUMP_NS`' '10 s' "$app_file"
row_passes unit-s-into-ms '`SENSITIVE_CLIP_MS`' '60 s' "$app_file"
row_fails unit-s-into-ms-wrong '`SENSITIVE_CLIP_MS`' '60 ms' "$app_file" 'SENSITIVE_CLIP_MS'
row_passes unit-day '`MAX_IDLE_NS`' '1 day' "$app_file"
row_fails unit-day-wrong '`MAX_IDLE_NS`' '1 s' "$app_file" 'MAX_IDLE_NS'
row_passes unit-s-duration '`SPAWN_KEEP_ALIVE`' '30 s' '`framebind-core/src/ui_channel/pool.rs`'
row_passes unit-ms-duration '`RETRY_DELAY`' '250 ms' '`framebind-core/src/ui_channel/pool.rs`'
row_passes unit-s-in-kotlin-s '`READ_TIMEOUT_S`' '2 s' '`Clipboard.kt`'
row_passes unit-kib '`KEEP_STAGING_BYTES`' '64 KiB' "$app_file"
row_fails unit-kib-wrong '`KEEP_STAGING_BYTES`' '64 MiB' "$app_file" 'KEEP_STAGING_BYTES'
row_passes unit-mib '`RING_BYTES`' '4 MiB' "$app_file"
row_passes unit-mib-product '`MAX_FONT_BYTES`' '64 MiB' "$app_file"
row_passes unit-mib-shl '`MAX_QUEUED_BYTES`' '16 MiB' '`PluginExecutors.kt`'
row_passes unit-ki '`MAX_PASTE_UNITS`' '512 Ki UTF-16 units' '`Clipboard.kt`'
row_passes unit-ki-from-other-file '`MAX_JNI_UNITS`' '512 Ki UTF-16 units' '`framebind-android/src/ime.rs`'
row_passes unit-power-of-two-caret '`MAX_ELEMENTS`' '2^23' "$app_file"
row_passes unit-power-of-two-shift '`MAX_HOST_FLINGS`' '1 << 3' "$app_file"
row_passes unit-none-px '`GREY_ATLAS_INITIAL_PX`' '1,024 px' "$app_file"
row_passes unit-none-word '`MAX_DEPTH`' '256 levels' "$app_file"
row_passes unit-float-fraction '`MIN_SCALE`' '0.25' "$app_file"
row_passes unit-product-of-names '`MAX_SAMPLE_FLOATS`' '32 floats (8 reports of 4)' "$app_file"
row_passes unit-multiplier-text '`MAX_STALE_REDRAWS`' '6 × 16 ms' "$app_file"
row_passes unit-multi-line-const '`MAX_PENDING_CALLS`' '4,096' "$app_file"
row_passes unit-kotlin-hex '`MAX_PENDING_REQUESTS`' '36,864' '`PluginExecutors.kt`'
row_passes unit-kotlin-typed-val '`IDLE_THREAD_KEEP_ALIVE_MS`' '30 s' '`PluginExecutors.kt`'

row_passes rust-comment-with-semicolon '`MAX_COMMENTED`' '16' "$app_file"
row_passes kotlin-reference-other-file '`MAX_PASTE_BYTES`' '8 MiB' '`Clipboard.kt`'

# --- Folders the build writes (target, build) are not searched --------------------------------
cp -R "$tree" "$work/pruned"
mkdir -p "$work/pruned/crates/framebind-text/target/debug" "$work/pruned/android/host/build/gen"
printf '%s\n' 'pub const DEFAULT_MAX_LEN_BYTES: usize = 5;' >"$work/pruned/crates/framebind-text/target/debug/edit.rs"
printf '%s\n' 'const val MAX_QUEUED_BYTES = 5' >"$work/pruned/android/host/build/gen/Gen.kt"
one_row_doc '`MAX_JNI_UNITS`' '512 Ki' '`framebind-android/src/ime.rs`'
status=0
out="$(bash "$script" --doc "$work/row.md" --root "$work/pruned" 2>&1)" || status=$?
check pruned-folders "$status" 0
one_row_doc '`MAX_PASTE_BYTES`' '8 MiB' '`Clipboard.kt`'
status=0
out="$(bash "$script" --doc "$work/row.md" --root "$work/pruned" 2>&1)" || status=$?
check pruned-folders-kotlin "$status" 0

# --- The table is under the heading of section 14 only ----------------------------------------
printf '%s\n' '## 14. Limits and invariants' '' 'No table here.' '' '## 15. Next' '' '| Name | Value | File |' '| --- | --- | --- |' '| `MAX_DP` | 8,388,608 | `framebind-core/src/app.rs` |' >"$work/next.md"
run_doc "$work/next.md"
check next-section-table-ignored "$status:$(if [[ $out == *'no table with the cells Name, Value and File'* ]]; then echo yes; else echo no; fi)" 1:yes

# --- Java: a path with ".../", `Type.NAME` names, Duration.ofMinutes, a trailing ";" -----------
java='`android/build-logic/.../CargoRun.java`'
row_passes java-minutes '`CargoRun.TIMEOUT`' '30 min per run' "$java"
row_fails java-minutes-wrong '`CargoRun.TIMEOUT`' '30 s' "$java" 'CargoRun.TIMEOUT'
row_passes java-mib-product '`CargoRun.MAX_OUTPUT_BYTES`' '16 MiB of output' "$java"
row_passes java-semicolon '`CargoRun.MAX_ERROR_LINE`' '300 UTF-16 units' '`CargoRun.java`'
row_fails java-composite '`CargoRun.LIMITS`' '300 s' "$java" 'new: not defined'
row_fails java-elided-path-missing '`CargoRun.MAX_ERROR_LINE`' '300' '`android/build-logic/.../Gone.java`' 'does not exist'

# --- Comments are not code: // lines, /* */ and KDoc lines never define a value ----------------
comments_file='`Comments.kt`'
row_passes comment-line-above-kotlin-const '`MAX_COMMENTED_K`' '32' "$comments_file"
row_fails comment-line-above-kotlin-const-old-value '`MAX_COMMENTED_K`' '16' "$comments_file" 'MAX_COMMENTED_K'
row_passes kdoc-above-kotlin-const '`MAX_KDOC_K`' '9' "$comments_file"
row_fails kdoc-above-kotlin-const-old-value '`MAX_KDOC_K`' '7' "$comments_file" 'MAX_KDOC_K'
row_passes block-comment-above-kotlin-const '`MAX_BLOCK_K`' '2' "$comments_file"
row_fails block-comment-above-kotlin-const-old-value '`MAX_BLOCK_K`' '1' "$comments_file" 'MAX_BLOCK_K'
row_fails name-only-in-a-comment '`MAX_ONLY_IN_COMMENT`' '5' "$comments_file" 'only in a comment'
row_fails reference-only-in-a-comment '`MAX_USES_GHOST`' '6' "$comments_file" 'only in a comment'

# --- A value on the next line is read ---------------------------------------------------------
continued_file='`Continued.kt`'
lines_file='`Lines.java`'
row_passes java-value-up-to-semicolon '`MAX_L`' '1,048,576' "$lines_file"
row_fails java-value-first-line-only '`MAX_L`' '1,024' "$lines_file" 'MAX_L'
row_passes kotlin-line-ends-in-equals '`MAX_AFTER_EQUALS`' '1,048,576' "$continued_file"
row_fails kotlin-line-ends-in-equals-first-line-only '`MAX_AFTER_EQUALS`' '1,024' "$continued_file" 'MAX_AFTER_EQUALS'
row_passes kotlin-next-line-starts-with-operator '`MAX_BEFORE_OPERATOR`' '1 MiB' "$continued_file"
row_fails kotlin-next-line-starts-with-operator-first-line-only '`MAX_BEFORE_OPERATOR`' '1,024' "$continued_file" 'MAX_BEFORE_OPERATOR'
row_passes kotlin-next-line-starts-with-shl '`MAX_SHL_NEXT`' '1 MiB' "$continued_file"
row_passes kotlin-line-is-only-equals '`MAX_EQUALS_ENDS`' '12' "$continued_file"
row_passes kotlin-comparison-is-not-a-definition '`MAX_EQ_CHECK`' '3' "$continued_file"
row_passes rust-value-on-three-lines '`MAX_THREE_LINES`' '24' "$twins_file"
row_passes rust-equals-on-the-next-line '`MAX_EQ_NEXT_LINE`' '12' "$twins_file"
row_passes kotlin-next-const-is-not-joined '`MAX_PLAIN_ONE`' '5' "$continued_file"
row_passes kotlin-next-const-is-read-on-its-own '`MAX_PLAIN_TWO`' '6' "$continued_file"

# --- Twins: a name defined twice, a type that picks the file, several files -------------------
row_fails cfg-twins-differ-first '`MAX_TWIN`' '4' "$twins_file" 'defined 2 times'
row_fails cfg-twins-differ-second '`MAX_TWIN`' '8' "$twins_file" 'defined 2 times'
row_passes twins-with-one-value '`MAX_SAME_TWIN`' '3' "$twins_file"
row_passes type-names-its-file '`Lines.MAX_TYPED`' '10' "$lines_file"
row_fails type-names-no-file-of-the-row '`Other.MAX_TYPED`' '10' "$lines_file" 'is named Other.kt, Other.java or Other.rs'
row_fails name-defined-in-two-files-of-the-row '`MAX_BOTH`' '3' '`Continued.kt`, `Lines.java`' 'more than one'
row_passes type-picks-one-of-two-files '`Lines.MAX_BOTH`' '3' '`Continued.kt`, `Lines.java`'

# --- Arithmetic after the doc's number is refused ---------------------------------------------
row_fails doc-minus-after-power '`MAX_ELEMENTS`' '2^23 - 1' "$app_file" 'arithmetic'
row_fails doc-plus-after-number '`MAX_HOST_FLINGS`' '8 + 1' "$app_file" 'arithmetic'
row_fails doc-minus-sign-after-number '`MAX_ELEMENTS`' '8,388,608 − 1' "$app_file" 'arithmetic'
row_fails doc-plus-after-shift '`MAX_ELEMENTS`' '1 << 23 + 1' "$app_file" 'arithmetic'
row_fails doc-star-after-unit '`MAX_HOST_FLINGS`' '8 s * 2' "$app_file" 'arithmetic'
row_fails doc-slash-after-number '`MAX_HOST_FLINGS`' '8 / 2' "$app_file" 'arithmetic'

# --- Floats: a cast to f32 or f64 divides as floats -------------------------------------------
row_passes float-cast-division '`MAX_HALF`' '0.5' "$twins_file"
row_fails float-cast-division-as-integers '`MAX_HALF`' '0' "$twins_file" 'MAX_HALF'
row_passes cast-division-with-an-alias-type '`MAX_ALIASED`' '0.5' "$twins_file"
row_passes float-type-divides-integer-looking-values '`MAX_FLOAT_RATIO`' '0.5' "$twins_file"
row_passes double-cast-division '`MAX_QUARTER`' '0.25' "$twins_file"

row_passes number-then-a-hyphenated-word '`MAX_DEPTH`' '256 UTF-16 units' "$app_file"

# --- Extra values after the names are refused when they start with a digit --------------------
row_fails extra-number-after-the-names '`MAX_DEPTH`' '256, 99' "$app_file" 'extra value'

# --- Numbers are exact: leading zeros, overflow, 2^53 + 1 -------------------------------------
row_passes leading-zero-is-decimal '`MAX_OCTAL_LOOKING`' '10' "$twins_file"
row_fails leading-zero-is-not-octal '`MAX_OCTAL_LOOKING`' '8' "$twins_file" 'MAX_OCTAL_LOOKING'
row_fails shift-overflows-i64 '`MAX_OVERFLOW`' '0' "$twins_file" 'overflow'
row_passes integer-beyond-two-to-the-53 '`MAX_EXACT`' '9,007,199,254,740,993' "$twins_file"
row_fails integer-beyond-two-to-the-53-off-by-one '`MAX_EXACT`' '9,007,199,254,740,992' "$twins_file" 'MAX_EXACT'

# --- A longer or prefixed name defined first is not the name asked for ------------------------
row_passes longer-rust-name-defined-first '`MAX_PREFIXED`' '7' "$twins_file"
row_passes longer-kotlin-name-defined-first '`MAX_BYTES_FIRST`' '5' "$continued_file"
row_passes prefixed-kotlin-name-defined-first '`MAX_LEFT`' '6' "$continued_file"

# --- A comment mark inside a string or a character literal does not open a comment ------------
strings_file='`Strings.kt`'
row_passes rust-after-a-string-with-a-block-mark '`MAX_AFTER_STRING`' '31' "$twins_file"
row_passes rust-after-a-string-with-an-escaped-quote '`MAX_AFTER_ESCAPED_QUOTE`' '32' "$twins_file"
row_passes kotlin-after-a-string-with-a-block-mark '`MAX_AFTER_GLOB`' '41' "$strings_file"
row_passes kotlin-after-a-quote-character '`MAX_AFTER_QUOTE_CHAR`' '42' "$strings_file"
row_passes kotlin-after-a-string-with-two-slashes '`MAX_AFTER_SLASHES`' '43' "$strings_file"
row_passes kotlin-after-a-slash-character '`MAX_AFTER_SLASH_CHAR`' '44' "$strings_file"
row_passes java-after-a-string-and-a-quote-character '`MAX_AFTER_JAVA_STRING`' '45' "$lines_file"
row_passes rust-after-a-string-ending-in-an-escaped-quote '`MAX_AFTER_ESCAPED_BLOCK`' '33' "$twins_file"
row_passes rust-lifetime-is-not-a-character-literal '`MAX_LIFETIME_COMMENT`' '4' "$twins_file"
row_passes rust-comment-after-a-string '`MAX_STRING_END_COMMENT`' '5' "$twins_file"
row_passes kotlin-comment-after-a-quote-character '`MAX_QUOTE_COMMENT`' '4' "$strings_file"

# --- A hex literal beyond 63 bits is out of range ---------------------------------------------
row_fails hex-all-sixty-four-bits '`MAX_HEX_FULL`' '18,446,744,073,709,551,615' "$twins_file" 'out of range'
row_fails hex-top-bit-set '`MAX_HEX_TOP_BIT`' '9,223,372,036,854,775,808' "$twins_file" 'out of range'
row_fails hex-seventeen-digits '`MAX_HEX_SEVENTEEN`' '18,446,744,073,709,551,616' "$twins_file" 'out of range'
row_passes hex-largest-i64 '`MAX_HEX_I64`' '9,223,372,036,854,775,807' "$twins_file"
row_passes hex-with-leading-zeros '`MAX_HEX_PADDED`' '1' "$twins_file"
row_passes hex-thirty-two-bits '`MAX_HEX_32`' '4,294,967,295' "$twins_file"

# --- Rows the script cannot read are failures, never skips ------------------------------------
row_fails no-constant 'Velocity window' '100 ms' "$app_file" 'row Velocity window: no constant name'
row_passes name-from-file-cell 'Font weight' '3' '`framebind-core/src/app.rs`: `MAX_LAYOUT_ROUNDS`'
row_fails count-mismatch '`MIN_SCALE`..`MAX_SCALE`' '0.25' "$app_file" '2 names but 1 values'
row_fails value-unreadable '`MAX_DP`' 'many' "$app_file" 'no number at the start'
row_fails no-file '`MAX_DP`' '8,388,608' 'none' 'no file path'
row_fails same-first-row '`MAX_DP`' '8,388,608' 'same' 'no file path'
row_fails ambiguous-file '`DEFAULT_MAX_LEN_BYTES`' '1 MiB' '`edit.rs`' 'matches 2 files'
row_fails undefined-reference '`MAX_JNI_UNITS`' '512 Ki' '`framebind-core/src/app.rs`' 'is not defined'

printf '%s\n' '# No heading' '' '| Name | Value | File |' '| --- | --- | --- |' '| `MAX_DP` | 1 | `x.rs` |' >"$work/noheading.md"
run_doc "$work/noheading.md"
check no-heading "$status:$(if [[ $out == *'no heading "Limits and invariants"'* ]]; then echo yes; else echo no; fi)" 1:yes
printf '%s\n' '## 14. Limits and invariants' '' '| Name | Value |' '| --- | --- |' '| `MAX_DP` | 1 |' >"$work/nofilecol.md"
run_doc "$work/nofilecol.md"
check no-file-column "$status:$(if [[ $out == *'no table with the cells Name, Value and File'* ]]; then echo yes; else echo no; fi)" 1:yes
run_doc "$work/does-not-exist.md"
check no-doc "$status:$(if [[ $out == *'no doc at'* ]]; then echo yes; else echo no; fi)" 1:yes
status=0
bash "$script" --bogus >/dev/null 2>&1 || status=$?
check usage-exit "$status" 2

# --- The functions, on their own --------------------------------------------------------------
# shellcheck source=check-doc-facts.sh
DOC_FACTS_SOURCE_ONLY=1 source "$script"
ROOT="$tree"
SRC_LIST="$work/sources"
list_sources "$ROOT" >"$SRC_LIST"
check source-list-sorted "$(if LC_ALL=C sort "$SRC_LIST" | cmp -s - "$SRC_LIST"; then echo y; else echo n; fi)" y
check source-list-relative "$(grep -cE '^(crates|android)/' "$SRC_LIST")" "$(wc -l <"$SRC_LIST" | tr -d ' ')"
check parse-ms "$(parse_value '500 ms')" "OK 500000000"
check parse-s "$(parse_value '5 s')" "OK 5000000000"
check parse-day "$(parse_value '1 day')" "OK 86400000000000"
check parse-kib "$(parse_value '64 KiB')" "OK 65536"
check parse-mib "$(parse_value '1 MiB default')" "OK 1048576"
check parse-ki "$(parse_value '512 Ki UTF-16 units')" "OK 524288"
check parse-separators "$(parse_value '8,388,608 dp')" "OK 8388608"
check parse-underscores "$(parse_value '8_388_608')" "OK 8388608"
check parse-caret "$(parse_value '2^23')" "OK 8388608"
check parse-shift "$(parse_value '1 << 20')" "OK 1048576"
check parse-at-most "$(parse_value '≤ 1 s')" "OK 1000000000"
check parse-less-than "$(parse_value '<8')" "OK 8"
check parse-about "$(parse_value '~5 ms')" "OK 5000000"
check parse-times-prefix "$(parse_value '×4')" "OK 4"
check parse-plus-minus "$(parse_value '±999')" "OK 999"
check parse-cut-at-semicolon "$(parse_value '60 s; the twin of Kotlin')" "OK 60000000000"
check parse-decimal "$(parse_value '0.25')" "OK 0.25"
check parse-no-number "$(parse_value 'many')" 'ERR no number at the start of `many`'
check split-list "$(split_values '1,024, ×4' | tr '\n' '|')" '1,024|×4|'
check split-range "$(split_values '0.25..16' | tr '\n' '|')" '0.25|16|'
check split-arrow "$(split_values '1,024 → 2,048 px' | tr '\n' '|')" '1,024|2,048 px|'
check split-cut "$(split_values '2 s (100 ms, 5 s); more, text' | tr '\n' '|')" '2 s|'
check eval-shift "$(eval_expr '1 << 20' x.rs 0)" "OK 1048576"
check eval-suffixes "$(eval_expr '1_024u32 * 2usize' x.rs 0)" "OK 2048"
check eval-cast "$(eval_expr '3 as usize' x.rs 0)" "OK 3"
check eval-float "$(eval_expr '0.5 * 8.0' x.rs 0)" "OK 4"
check eval-duration "$(eval_expr 'Duration::from_secs(30)' x.rs 0)" "OK 30000000000 ns"
check eval-java-duration "$(eval_expr 'Duration.ofMinutes(30)' x.java 0)" "OK 1800000000000 ns"
check eval-hex "$(eval_expr '0xffff - 0x7000 + 1' x.rs 0)" "OK 36864"
check eval-shl "$(eval_expr '16L shl 20' x.kt 0)" "OK 16777216"
check eval-divide "$(eval_expr '4096 / 8' x.rs 0)" "OK 512"
check eval-not-evaluable "$(eval_expr 'foo()' x.rs 0 2>&1)" 'ERR foo: not defined in a source file'
check eval-division-by-zero "$(eval_expr '1 / 0' x.rs 0)" 'ERR cannot evaluate `1 / 0`'
check eval-float-division-by-zero "$(eval_expr '1.0 / 0' x.rs 0)" 'ERR cannot evaluate `1.0 / 0`'
check eval-zero-by-zero "$(eval_expr '0 / 0' x.rs 0)" 'ERR cannot evaluate `0 / 0`'
check eval-injection "$(calc "\$(touch $work/pwned)")" "ERR cannot evaluate \`\$(touch $work/pwned)\`"
check eval-injection-ran-nothing "$(if [ -e "$work/pwned" ]; then echo ran; else echo no; fi)" no
check eval-reference-same-file "$(eval_expr 'SAMPLE_FLOATS * MAX_HOST_FLINGS' crates/framebind-core/src/app.rs 0)" "OK 32"
check eval-reference-other-file "$(eval_expr 'DEFAULT_MAX_LEN_BYTES / 2' crates/framebind-android/src/ime.rs 0)" "OK 524288"
check name-scale "$(name_scale A_NS):$(name_scale A_MS):$(name_scale A_S):$(name_scale A_ITEMS)" "1:1000000:1000000000:1"
check same-number-equal "$(if same_number 8388608 8388608.0; then echo y; else echo n; fi)" y
check same-number-exact-integers "$(if same_number 9007199254740992 9007199254740993; then echo y; else echo n; fi)" n
check same-number-differ "$(if same_number 1000000000 1000000001; then echo y; else echo n; fi)" n

exit "$failed"
