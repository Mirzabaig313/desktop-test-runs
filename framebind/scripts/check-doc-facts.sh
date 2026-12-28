#!/usr/bin/env bash
# Checks the limits table of docs/architecture.md section 14 against the code: finds every constant
# a row names in the row's files and compares the value. Without --doc it also compares the "Total"
# of docs/reference/framebind-core.md, "Completeness", where that page is there, with the items of
# docs/public-api/framebind-core.txt. Each problem prints one line and makes the exit status 1, a
# row it cannot read included. No build.
#
# Usage: scripts/check-doc-facts.sh [--doc <architecture.md>] [--root <framebind folder>]
#
# The table is the first one under the heading "Limits and invariants" with the columns Name, Value
# and File:
#   Name   the backticked UPPER_SNAKE names, in order (`A`, `B`). `Type.NAME` or `Type::NAME` looks
#          for NAME in the row's file Type.kt, Type.java or Type.rs. Without a name, the names in
#          the File cell are used.
#   Value  their numbers, in order, split at ", ", ".." and " → ". Text after a number and its unit
#          is ignored, but arithmetic there is refused (write the result), and so is a piece after
#          the last name that starts with a digit. A number may hold "," and "_" or be "1 << 20" or
#          "2^23". Units: ns, us, ms, s, min, day, days, KiB, MiB, GiB, Ki, Mi, Gi; other words (dp,
#          px, frames) carry no scale.
#   File   the backticked paths ending in .rs, .kt, .java or "/" (a folder); "same" means the
#          previous row's files. A path is matched by its end under crates/, android/ and plugins/
#          and must match one file. "a/.../B.java" matches a file under a/ that ends in /B.java.
#
# In the code it reads `const NAME` or `static NAME` (Rust) and `NAME =` (Kotlin, Java), outside
# comments. It evaluates + - * / << and parentheses, other constants by name, Duration::from_secs,
# from_millis and from_nanos, and Duration.ofSeconds, ofMinutes and ofMillis. Integers are 64-bit
# and an overflow is refused. A name ending in _NS, _MS or _S is in that unit. A name defined more
# than once in a file must have one value, and a name that several files of the row define is
# refused.
# Tests: scripts/check-doc-facts-test.sh.
set -euo pipefail

US=$'\x1f'
re_duration='^Duration(::from_|\.of)(secs|millis|nanos|Seconds|Minutes|Millis)\((.*)\)$'
re_ident='(^|[^A-Za-z0-9_.])([A-Za-z_][A-Za-z0-9_]*)'
re_two_pow='^2\^([0-9]+)(.*)$'
re_shift='^([0-9]+)[[:space:]]*<<[[:space:]]*([0-9]+)(.*)$'
re_number='^([0-9][0-9_,]*(\.[0-9]+)?)(.*)$'
re_word='^[[:space:]]*([A-Za-z]+)'
re_float_cast='[[:space:]]as[[:space:]]+f(32|64)'
re_arithmetic='^[[:space:]]*(-|\+|\*|/|−|<<)[[:space:]]*[0-9]'

trim() {
  local s="$1"
  s="${s#"${s%%[![:space:]]*}"}"
  s="${s%"${s##*[![:space:]]}"}"
  printf '%s' "$s"
}

# The rows as "name cell US value cell US file cell", or "ERR US message" for a problem with the
# table.
limits_rows() {
  awk -F'|' '
    function trim(s) { gsub(/^[ \t]+|[ \t]+$/, "", s); return s }
    BEGIN { us = sprintf("%c", 31); state = 0 }
    /^## / {
      if (state == 0 && $0 ~ /Limits and invariants/) { state = 1; next }
      if (state >= 1) { exit }
    }
    state == 0 { next }
    /^\|/ {
      if (state == 1) {
        nc = vc = fc = 0
        for (i = 2; i < NF; i++) {
          h = tolower(trim($i))
          if (h == "name") nc = i
          if (h == "value") vc = i
          if (h == "file") fc = i
        }
        state = (nc && vc && fc) ? 2 : 4
        sep = 0
        next
      }
      if (state == 2 && !sep) { sep = 1; next }
      if (state == 2) { print trim($nc) us trim($vc) us trim($fc); rows++ }
      next
    }
    { if (state == 2) { exit } if (state == 4) { state = 1 } }
    END {
      if (state == 0) print "ERR" us "no heading \"Limits and invariants\" in the doc"
      else if (!rows) print "ERR" us "no table with the cells Name, Value and File under the heading"
    }
  ' "$1"
}

# The backticked pieces of $1, one a line.
backticked() {
  printf '%s\n' "$1" | awk '{ while (match($0, /`[^`]+`/)) { print substr($0, RSTART + 1, RLENGTH - 2); $0 = substr($0, RSTART + RLENGTH) } }'
}

# The constant names in $1, one a line: `NAME`, or `Type.NAME` for `Type.NAME` and `Type::NAME`.
cell_names() {
  local tok
  backticked "$1" | while IFS= read -r tok; do
    if [[ $tok =~ ^([A-Za-z0-9_]+)(\.|::)([A-Z][A-Z0-9_]+)$ ]]; then
      echo "${BASH_REMATCH[1]}.${BASH_REMATCH[3]}"
    elif [[ $tok =~ ^[A-Z][A-Z0-9_]+$ ]]; then
      echo "$tok"
    fi
  done
}

# The backticked pieces of $1 that end in .rs, .kt, .java or "/".
cell_paths() {
  local tok
  backticked "$1" | while IFS= read -r tok; do
    case "$tok" in *.rs | *.kt | *.java | */) echo "$tok" ;; esac
  done
}

# The source files under the root, relative to it, one a line.
list_sources() {
  local root="$1" d dirs=""
  for d in crates android plugins; do
    if [ -d "$root/$d" ]; then dirs="$dirs $d"; fi
  done
  if [ -z "$dirs" ]; then return 0; fi
  # shellcheck disable=SC2086
  (cd "$root" && find $dirs \( -name target -o -name build -o -name .gradle -o -name node_modules \) -prune \
    -o -type f \( -name '*.rs' -o -name '*.kt' -o -name '*.java' \) -print | LC_ALL=C sort)
}

# The files of $SRC_LIST that path token $1 names: by its end, or all in a folder for a token with a
# trailing "/".
resolve_path() {
  awk -v t="/$1" '
    { p = "/" $0 }
    index(t, "/.../") > 0 {
      head = substr(t, 1, index(t, "/.../") - 1); tail = substr(t, index(t, "/.../") + 4)
      if (index(p, head "/") == 1 && length(p) > length(tail) && substr(p, length(p) - length(tail) + 1) == tail) print $0
      next
    }
    substr(t, length(t)) == "/" { if (index(p, t) > 0) print $0; next }
    length(p) >= length(t) && substr(p, length(p) - length(t) + 1) == t { print $0 }
  ' "$SRC_LIST"
}

# Prints "<declared type> US <right-hand side>" for each definition of constant n in a file of
# language lang (rs, kt or java). With mode=comments it prints the lines that would define n outside
# a comment. The $ and quotes are awk's.
# shellcheck disable=SC2016
DEFINITIONS_AWK='
function code(line,   out, i, len, c, two, quote) {
  out = ""; i = 1; len = length(line)
  while (i <= len) {
    c = substr(line, i, 1); two = substr(line, i, 2)
    if (inblock) {
      if (two == "*/") { inblock = 0; i += 2 } else i++
      continue
    }
    if (two == "//") return out
    if (two == "/*") { inblock = 1; i += 2; continue }
    if (c == "\"" || (c == sprintf("%c", 39) && lang != "rs")) {
      quote = c; out = out c; i++
      while (i <= len) {
        c = substr(line, i, 1); out = out c; i++
        if (c == "\\") { out = out substr(line, i, 1); i++ }
        else if (c == quote) break
      }
      continue
    }
    out = out c; i++
  }
  return out
}
function defined(line,   re) {
  if (lang == "rs") re = "(^|[^A-Za-z0-9_])(const|static)[ \t]+(mut[ \t]+)?" n "[ \t]*:"
  else re = "(^|[^A-Za-z0-9_.])" n "[ \t]*(:[^=]*)?="
  if (!match(line, re)) return 0
  return lang == "rs" || substr(line, RSTART + RLENGTH, 1) != "="
}
function trim(s) { gsub(/^[ \t]+|[ \t]+$/, "", s); return s }
function emit(   i) {
  if (lang != "kt" && (i = index(buf, ";"))) buf = substr(buf, 1, i - 1)
  print type sprintf("%c", 31) trim(buf)
  reading = 0
}
function start(line,   rest, eq) {
  rest = substr(line, RSTART + RLENGTH)
  type = ""; needeq = 0
  if (lang == "rs") {
    eq = index(rest, "=")
    if (eq) { type = substr(rest, 1, eq - 1); buf = substr(rest, eq + 1) }
    else { type = rest; buf = ""; needeq = 1 }
  } else {
    buf = rest
  }
  type = trim(type); reading = 1
  if (lang != "kt" && index(buf, ";")) emit()
}
function goes_on(b, next_code,   t) {
  t = trim(b)
  if (t == "") return 1
  if (t ~ /([-+*\/%&|^(,]|[ \t](shl|shr|and|or|xor))$/) return 1
  next_code = trim(next_code)
  return next_code ~ /^([-+*\/%&|^]|<<|\.|(shl|shr|and|or|xor)[ \t])/
}
{
  c = code($0)
  if (reading && lang == "kt") {
    if (goes_on(buf, c)) { buf = buf " " c; next }
    emit()
  } else if (reading) {
    if (needeq && (eq = index(c, "="))) { c = substr(c, eq + 1); needeq = 0 }
    buf = buf " " c
    if (index(buf, ";")) emit()
    next
  }
  if (mode == "defs" && defined(c)) start(c)
  else if (mode == "comments" && !defined(c) && defined($0)) print $0
}
END { if (reading) emit() }
'

language_of() {
  case "$1" in *.rs) echo rs ;; *.java) echo java ;; *) echo kt ;; esac
}

# "<declared type> US <right-hand side>" for each definition of constant $2 in file $1.
const_defs() {
  if [ ! -f "$ROOT/$1" ]; then return 0; fi
  awk -v n="$2" -v lang="$(language_of "$1")" -v mode=defs "$DEFINITIONS_AWK" "$ROOT/$1"
}

# The lines of file $1 that define constant $2 only inside a comment.
const_commented_defs() {
  if [ ! -f "$ROOT/$1" ]; then return 0; fi
  awk -v n="$2" -v lang="$(language_of "$1")" -v mode=comments "$DEFINITIONS_AWK" "$ROOT/$1"
}

# The files that define constant $1, one a line.
files_defining() {
  local f
  while IFS= read -r f; do
    if [ -n "$(const_defs "$f" "$1")" ]; then echo "$f"; fi
  done < <(files_mentioning "$1")
}

# The files that define constant $1 only inside a comment, one a line.
files_commenting() {
  local f
  while IFS= read -r f; do
    if [ -n "$(const_commented_defs "$f" "$1")" ]; then echo "$f"; fi
  done < <(files_mentioning "$1")
}

# The source files whose text has the word $1, one a line.
files_mentioning() {
  (cd "$ROOT" && xargs grep -lw -e "$1" <"$SRC_LIST" 2>/dev/null || true)
}

# Drops "_", leading zeros, type suffixes (u32, f32, L, UL) and casts from expression $1.
normalise_numbers() {
  printf '%s\n' "$1" | sed -E -e 's/[[:space:]]+as[[:space:]]+[a-z][a-z0-9]*//g' -e 's/[[:space:]]+shl[[:space:]]+/ << /g' |
    awk '
      function conv(w, hex) {
        if (w !~ /^[0-9]/) return w
        gsub(/_/, "", w)
        hex = (w ~ /^0[xX]/)
        if (hex) sub(/(u8|u16|u32|u64|u128|usize|i8|i16|i32|i64|i128|isize|UL|L|U)$/, "", w)
        else sub(/(u8|u16|u32|u64|u128|usize|i8|i16|i32|i64|i128|isize|f32|f64|UL|L|U)$/, "", w)
        if (w ~ /^[0-9]+$/) { sub(/^0+/, "", w); if (w == "") w = "0" }
        return w
      }
      { s = $0; out = ""
        while (match(s, /[A-Za-z0-9_.]+/)) {
          out = out substr(s, 1, RSTART - 1) conv(substr(s, RSTART, RLENGTH))
          s = substr(s, RSTART + RLENGTH)
        }
        print out s }'
}

# Prints "overflow" when integer expression $1 reaches 2^63 in floating point. An expression with
# hex is not checked. A division by zero prints nothing and is refused by the caller: macOS's awk
# stops at one, mawk gives infinity, the one value equal to its double here.
integer_overflow() {
  local probe
  if [[ $1 == *[xX]* ]]; then return 0; fi
  probe="$(printf '%s' "$1" | sed -E 's/([0-9]+)[[:space:]]*<<[[:space:]]*([0-9]+)/(\1*2^\2)/g')"
  awk "BEGIN { v = $probe; if (v < 0) v = -v; if (v >= 9223372036854775808 && v != v + v) print \"overflow\" }" 2>/dev/null || true
}

# Prints "out of range" for a hex literal of more than 16 digits or with the top of 64 bits set,
# which would read as a negative number.
hex_out_of_range() {
  local rest="$1" digits
  while [[ $rest =~ 0[xX]([0-9a-fA-F]+) ]]; do
    digits="${BASH_REMATCH[1]}"
    rest="${rest#*"${BASH_REMATCH[0]}"}"
    digits="${digits#"${digits%%[!0]*}"}"
    if [ "${#digits}" -gt 16 ] || { [ "${#digits}" -eq 16 ] && [[ $digits == [89a-fA-F]* ]]; }; then
      echo "out of range"
      return 0
    fi
  done
}

# The value of expression $1 (digits, hex, + - * / << and parentheses), in awk when $2 is 1 or the
# expression has a ".", else as 64-bit integers.
calc() {
  local e="$1" float="${2:-0}" v
  if [[ $e == *.* || $float == 1 ]]; then
    if [[ ! $e =~ ^[0-9.+*/\(\)[:space:]-]+$ ]]; then echo "ERR cannot evaluate \`$e\`"; return 0; fi
    v="$(awk "BEGIN { printf \"%.15g\", $e }" 2>/dev/null)" || v=""
    # mawk prints "inf" or "nan" for a division by zero, where macOS's awk fails.
    if [[ ! $v =~ [0-9] ]]; then echo "ERR cannot evaluate \`$e\`"; return 0; fi
  else
    if [[ ! $e =~ ^[0-9a-fA-FxX+*/\(\)\<[:space:]-]+$ ]]; then echo "ERR cannot evaluate \`$e\`"; return 0; fi
    if [ -n "$(hex_out_of_range "$e")" ]; then echo "ERR hex literal out of range (above 63 bits): \`$e\`"; return 0; fi
    if [ -n "$(integer_overflow "$e")" ]; then echo "ERR overflows 64 bits: \`$e\`"; return 0; fi
    v="$( (echo "$((e))") 2>/dev/null)" || { echo "ERR cannot evaluate \`$e\`"; return 0; }
  fi
  echo "OK $v"
}

# Evaluates expression $1 of file $2 at nesting depth $3, declared with type $4. Prints "OK
# <number>", "OK <number> ns" for a Duration, or "ERR <why>".
eval_expr() {
  local e="$1" file="$2" depth="$3" type="${4:-}" float=0 m lead id res val before after inner mult
  e="$(trim "${e%%//*}")"
  if [[ $e =~ $re_duration ]]; then
    inner="$(eval_expr "${BASH_REMATCH[3]}" "$file" "$depth")"
    if [[ $inner != OK* ]]; then echo "$inner"; return 0; fi
    case "${BASH_REMATCH[2]}" in
      secs | Seconds) mult=1000000000 ;;
      Minutes) mult=60000000000 ;;
      millis | Millis) mult=1000000 ;;
      *) mult=1 ;;
    esac
    val="${inner#OK }"
    echo "OK $(scale "${val%% *}" "$mult") ns"
    return 0
  fi
  if [[ $type =~ ^(f32|f64)$ || $e =~ $re_float_cast ]]; then float=1; fi
  e="$(normalise_numbers "$e")"
  while [[ $e =~ $re_ident ]]; do
    m="${BASH_REMATCH[0]}"
    lead="${BASH_REMATCH[1]}"
    id="${BASH_REMATCH[2]}"
    res="$(const_value "$id" "$file" $((depth + 1)))"
    if [[ $res != OK* ]]; then echo "ERR $id: ${res#ERR }"; return 0; fi
    val="${res#OK }"
    val="${val%% *}"
    before="${e%%"$m"*}"
    after="${e#*"$m"}"
    e="${before}${lead}(${val})${after}"
  done
  calc "$e" "$float"
}

# The value of constant $2 in file $1 at depth $3: "NONE" when the file does not define it, "OK
# <number> [ns]", or "ERR <why>".
defined_value() {
  local file="$1" name="$2" depth="$3" defs type rhs res first="" count=0 differ=0
  defs="$(const_defs "$file" "$name")"
  if [ -z "$defs" ]; then echo NONE; return 0; fi
  while IFS="$US" read -r type rhs; do
    res="$(eval_expr "$rhs" "$file" "$depth" "$type")"
    if [[ $res != OK* ]]; then echo "$res"; return 0; fi
    count=$((count + 1))
    if [ -z "$first" ]; then first="$res"; elif [ "$res" != "$first" ]; then differ=1; fi
  done <<<"$defs"
  if [ "$differ" -eq 1 ]; then echo "ERR defined $count times in $file with different values"; return 0; fi
  echo "$first"
}

# The value of constant $1 for an expression of file $2, defined there or in the one file that
# defines it.
const_value() {
  local name="$1" file="$2" depth="$3" res defs n
  if [ "$depth" -gt 5 ]; then echo "ERR nested more than 5 constants deep"; return 0; fi
  res="$(defined_value "$file" "$name" "$depth")"
  if [ "$res" = NONE ]; then
    defs="$(files_defining "$name")"
    n="$(printf '%s' "$defs" | grep -c . || true)"
    if [ "$n" -eq 0 ]; then
      if [ -n "$(files_commenting "$name")" ]; then echo "ERR defined only in a comment"; else echo "ERR not defined in a source file"; fi
      return 0
    fi
    if [ "$n" -gt 1 ]; then echo "ERR defined in $n files"; return 0; fi
    res="$(defined_value "$defs" "$name" "$depth")"
  fi
  echo "$res"
}

# $1 times $2, exact for whole numbers below 2^63, else in floating point.
scale() {
  if [[ $1 =~ ^[0-9]{1,18}$ && $2 =~ ^[0-9]{1,18}$ ]] &&
    awk -v a="$1" -v f="$2" 'BEGIN { exit !(a * f < 9.2e18) }'; then
    echo "$((10#$1 * 10#$2))"
    return 0
  fi
  awk -v a="$1" -v f="$2" 'BEGIN { printf "%.15g", a * f }'
}

# The factor to nanoseconds for a name ending in _NS, _MS or _S, else 1.
name_scale() {
  case "$1" in *_NS) echo 1 ;; *_MS) echo 1000000 ;; *_S) echo 1000000000 ;; *) echo 1 ;; esac
}

# Turns a result of defined_value for constant $2 into "OK <number>", in nanoseconds for a time.
code_value() {
  local val="${1#OK }"
  if [[ $val == *" ns" ]]; then echo "OK ${val%% *}"; return 0; fi
  echo "OK $(scale "$val" "$(name_scale "$2")")"
}

# The factor from unit word $1 to nanoseconds or bytes, or nothing for another word.
unit_factor() {
  case "$1" in
    ns) echo 1 ;;
    us) echo 1000 ;;
    ms) echo 1000000 ;;
    s) echo 1000000000 ;;
    min) echo 60000000000 ;;
    day | days) echo 86400000000000 ;;
    KiB | Ki) echo 1024 ;;
    MiB | Mi) echo 1048576 ;;
    GiB | Gi) echo 1073741824 ;;
  esac
}

# One value of a Value cell as "OK <number>" (in ns or bytes) or "ERR <why>".
parse_value() {
  local s num rest factor
  s="$(trim "$1")"
  s="${s#±}"
  s="${s#×}"
  s="${s#≤}"
  s="${s#<}"
  s="${s#\~}"
  s="$(trim "$s")"
  if [[ $s =~ $re_two_pow ]]; then
    num="$(awk -v p="${BASH_REMATCH[1]}" 'BEGIN { printf "%.0f", 2 ^ p }')"
    rest="${BASH_REMATCH[2]}"
  elif [[ $s =~ $re_shift ]]; then
    num="$((BASH_REMATCH[1] << BASH_REMATCH[2]))"
    rest="${BASH_REMATCH[3]}"
  elif [[ $s =~ $re_number ]]; then
    num="${BASH_REMATCH[1]//[_,]/}"
    rest="${BASH_REMATCH[3]}"
  else
    echo "ERR no number at the start of \`$1\`"
    return 0
  fi
  factor=1
  if [[ $rest =~ $re_word ]]; then
    factor="$(unit_factor "${BASH_REMATCH[1]}")"
    if [ -n "$factor" ]; then rest="${rest#"${BASH_REMATCH[0]}"}"; else factor=1; fi
  fi
  if [[ $rest =~ $re_arithmetic ]]; then
    echo "ERR arithmetic after the number in \`$1\`; write the result"
    return 0
  fi
  echo "OK $(scale "$num" "$factor")"
}

# The values of a Value cell, one a line, cut at ";" and "(".
split_values() {
  printf '%s\n' "$1" | awk '{
    s = $0; sub(/;.*/, "", s); sub(/ \(.*/, "", s)
    gsub(/, |\.\.| → /, "\n", s)
    print s }'
}

# Whole numbers compare exactly, others to 12 digits.
same_number() {
  if [[ $1 =~ ^-?[0-9]+$ && $2 =~ ^-?[0-9]+$ ]]; then
    [ "$1" = "$2" ]
    return
  fi
  awk -v a="$1" -v b="$2" 'BEGIN {
    d = a - b; if (d < 0) d = -d
    m = (a < 0 ? -a : a); if ((b < 0 ? -b : b) > m) m = (b < 0 ? -b : b)
    exit !(d <= m * 1e-12) }'
}

problems=0
checked=0
problem() {
  echo "check-doc-facts: row $1: $2" >&2
  problems=$((problems + 1))
}

# Sets ROW_FILES to the files for the path tokens $2 of row $1 and reports a token that matches no
# file or, unless it is a folder, several. Returns 1 on a problem. Not for a subshell, which would
# lose the problem count.
resolve_row_files() {
  local row="$1" tok found n failed=0
  ROW_FILES=""
  while IFS= read -r tok; do
    [ -n "$tok" ] || continue
    found="$(resolve_path "$tok")"
    n="$(printf '%s' "$found" | grep -c . || true)"
    if [ "$n" -eq 0 ]; then
      problem "$row" "file \`$tok\` does not exist under crates/, android/ or plugins/"
      failed=1
    elif [ "$n" -gt 1 ] && [[ $tok != */ ]]; then
      problem "$row" "file \`$tok\` matches $n files; write its crate path"
      failed=1
    else
      ROW_FILES="$ROW_FILES$found"$'\n'
    fi
  done <<<"$2"
  return "$failed"
}

# The files of $2 (one a line) named Type.kt, Type.java or Type.rs, for the Type of $1.
files_of_type() {
  local f base
  while IFS= read -r f; do
    base="${f##*/}"
    if [ "${base%.*}" = "$1" ]; then echo "$f"; fi
  done <<<"$2"
}

# Sets DEFINING_FILES to the files of $2 that define constant $1 and DEFINITION_RESULT to the value
# in the first. Reports to row $3 a name that a file defines with several values, and returns 1
# then.
find_definition() {
  local name="$1" files="$2" row="$3" f res
  DEFINING_FILES=""
  DEFINITION_RESULT=""
  while IFS= read -r f; do
    [ -n "$f" ] || continue
    res="$(defined_value "$f" "$name" 0)"
    if [ "$res" = NONE ]; then continue; fi
    if [[ $res != OK* ]]; then problem "$row" "\`$name\` in $f: ${res#ERR }"; return 1; fi
    if [ -z "$DEFINING_FILES" ]; then DEFINITION_RESULT="$res"; fi
    DEFINING_FILES="$DEFINING_FILES$f"$'\n'
  done <<<"$files"
}

# Reports to row $1 that files $3 do not define constant $2, with a hint when a comment does.
report_not_defined() {
  local f commented=""
  while IFS= read -r f; do
    [ -n "$f" ] || continue
    if [ -n "$(const_commented_defs "$f" "$2")" ]; then commented=" (defined only in a comment in $f)"; fi
  done <<<"$3"
  problem "$1" "\`$2\` is not defined in $(printf '%s' "$3" | tr '\n' ' ')$commented"
}

# Compares doc value $3 with constant $2 (NAME or Type.NAME) in files $4, for row $1.
check_constant() {
  local row="$1" token="$2" doc_text="$3" files="$4" name="${2##*.}" type="" doc code rhs
  if [[ $token == *.* ]]; then
    type="${token%.*}"
    files="$(files_of_type "$type" "$files")"
    if [ -z "$files" ]; then
      problem "$row" "no file of the row is named $type.kt, $type.java or $type.rs (for \`$token\`)"
      return 0
    fi
  fi
  find_definition "$name" "$files" "$row" || return 0
  if [ -z "$DEFINING_FILES" ]; then report_not_defined "$row" "$name" "$files"; return 0; fi
  if [ "$(printf '%s' "$DEFINING_FILES" | grep -c .)" -gt 1 ]; then
    problem "$row" "\`$name\` is defined in more than one of its files: $(printf '%s' "$DEFINING_FILES" | tr '\n' ' ')"
    return 0
  fi
  doc="$(parse_value "$doc_text")"
  if [[ $doc != OK* ]]; then problem "$row" "${doc#ERR } (for \`$name\`)"; return 0; fi
  code="$(code_value "$DEFINITION_RESULT" "$name")"
  checked=$((checked + 1))
  if ! same_number "${doc#OK }" "${code#OK }"; then
    rhs="$(const_defs "${DEFINING_FILES%%$'\n'*}" "$name" | head -n 1)"
    problem "$row" "\`$name\` is $(trim "$doc_text") in the doc (${doc#OK }) and $(trim "${rhs#*"$US"}") in ${DEFINING_FILES%%$'\n'*} (${code#OK })"
  fi
}

# Reports to row $1 each of the values $2 after the first $3 that starts with a digit.
report_extra_values() {
  local piece
  while IFS= read -r piece; do
    if [[ $piece =~ ^[[:space:]]*[0-9] ]]; then problem "$1" "extra value \`$piece\` after the $3 names"; fi
  done < <(printf '%s\n' "$2" | tail -n +$(($3 + 1)))
}

# PREV_TOKENS keeps the previous row's path tokens for "same", even when that row could not be read.
check_row() {
  local row="$1" value_cell="$2" file_cell="$3" names toks files values name i n nv text
  if [[ $file_cell == same* ]]; then toks="$PREV_TOKENS"; else toks="$(cell_paths "$file_cell")"; fi
  PREV_TOKENS="$toks"
  names="$(cell_names "$row")"
  if [ -z "$names" ]; then names="$(cell_names "$file_cell")"; fi
  if [ -z "$names" ]; then
    problem "$row" "no constant name in the Name or File cell"
    return 0
  fi
  if [ -z "$toks" ]; then
    problem "$row" "no file path in the File cell"
    return 0
  fi
  resolve_row_files "$row" "$toks" || return 0
  files="$ROW_FILES"
  values="$(split_values "$value_cell")"
  n="$(printf '%s\n' "$names" | grep -c .)"
  nv="$(printf '%s\n' "$values" | grep -c . || true)"
  if [ "$nv" -lt "$n" ]; then
    problem "$row" "$n names but $nv values in \`$value_cell\`"
    return 0
  fi
  report_extra_values "$row" "$values" "$n"
  i=0
  while IFS= read -r name; do
    i=$((i + 1))
    text="$(printf '%s\n' "$values" | sed -n "${i}p")"
    check_constant "$row" "$name" "$text" "$files"
  done <<<"$names"
}

# Sets PUBLIC_ITEMS to the number of items in framebind-core's recorded public API and reports a
# reference page whose "Total" differs.
check_item_count() {
  local page="docs/reference/framebind-core.md" list="docs/public-api/framebind-core.txt" total
  local label="\`Total\` of $page"
  if [ ! -f "$ROOT/$page" ]; then return; fi
  PUBLIC_ITEMS="$(grep -cv -e '^#' -e '^$' "$ROOT/$list" 2>/dev/null || true)"
  total="$(sed -nE 's/^\| \*\*Total\*\* \| \*\*([0-9,]+)\*\* \|$/\1/p' "$ROOT/$page" 2>/dev/null || true)"
  if [ -z "$total" ] || [ "$total" != "${total%%$'\n'*}" ]; then
    problem "$label" "no single row \`| **Total** | **<number>** |\`"
  elif [ "${total//,/}" != "$PUBLIC_ITEMS" ]; then
    problem "$label" "is $total in the doc and ${PUBLIC_ITEMS:-no file} in $list"
  fi
}

PUBLIC_ITEMS=""
PREV_TOKENS=""
ROW_FILES=""
DEFINING_FILES=""
DEFINITION_RESULT=""
SRC_LIST=""
ROOT=""
WORK_DIR=""

usage() {
  awk 'NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "${BASH_SOURCE[0]}" >&2
  exit 2
}

main() {
  local doc="" rows row_count=0 name_cell value_cell file_cell
  ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
  while [ $# -gt 0 ]; do
    case "$1" in
      --doc) doc="${2:-}"; shift 2 || usage ;;
      --root) ROOT="$(cd "${2:-}" && pwd)"; shift 2 || usage ;;
      *) usage ;;
    esac
  done
  if [ -z "$doc" ]; then
    doc="$ROOT/docs/architecture.md"
    check_item_count
  fi
  if [ ! -f "$doc" ]; then echo "check-doc-facts: no doc at $doc" >&2; exit 1; fi
  WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/check-doc-facts.XXXXXX")"
  trap 'rm -rf "$WORK_DIR"' EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM
  SRC_LIST="$WORK_DIR/sources"
  list_sources "$ROOT" >"$SRC_LIST"
  rows="$(limits_rows "$doc")"
  while IFS="$US" read -r name_cell value_cell file_cell; do
    if [ "$name_cell" = ERR ]; then problem "$doc" "$value_cell"; continue; fi
    row_count=$((row_count + 1))
    check_row "$name_cell" "$value_cell" "$file_cell"
  done <<<"$rows"
  if [ "$problems" -gt 0 ]; then
    echo "check-doc-facts: $problems problems in $row_count rows" >&2
    exit 1
  fi
  echo "check-doc-facts: $row_count rows, $checked constants agree${PUBLIC_ITEMS:+, and $PUBLIC_ITEMS public items}"
}

# `exit 0` runs only when the script is not sourced and `return` fails.
# shellcheck disable=SC2317
if [ "${DOC_FACTS_SOURCE_ONLY:-}" = "1" ]; then return 0 2>/dev/null || exit 0; fi

main "$@"
