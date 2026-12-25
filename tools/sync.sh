#!/usr/bin/env bash
# Copies the framework's code and the files its tests read from the development repository into
# this repository: the paths of tools/include.txt, less the globs of tools/exclude.txt, with the
# text changes of tools/rewrite.txt applied to the copies.
#
# Usage: tools/sync.sh <path-to-development-repo> (--commit <rev> | --worktree)
#   --commit <rev>  takes `git archive <rev>` of the included paths.
#   --worktree      takes the tracked and untracked, not ignored, files of the included paths
#                   (`git ls-files -co --exclude-standard`) as they are on disk.
#
# It replaces only the top-level folders the include list names (framebind/, website/) and the
# file SOURCE, which records the source commit and whether the copied paths were dirty. It never
# touches tools/, .github/, README.md, .gitattributes or .git. Runs on bash 3.2.
set -euo pipefail

usage() {
  echo "usage: tools/sync.sh <path-to-development-repo> (--commit <rev> | --worktree)" >&2
  exit 2
}

fail() {
  echo "error: $*" >&2
  exit 1
}

if [ "$#" -lt 2 ]; then usage; fi
src_arg=$1
mode=$2
rev=
case "$mode" in
  --commit)
    if [ "$#" -ne 3 ]; then usage; fi
    rev=$3
    ;;
  --worktree)
    if [ "$#" -ne 2 ]; then usage; fi
    ;;
  *) usage ;;
esac

tools_dir=$(cd "$(dirname "$0")" && pwd)
out=$(cd "$tools_dir/.." && pwd)
include_file="$tools_dir/include.txt"
exclude_file="$tools_dir/exclude.txt"
rewrite_file="$tools_dir/rewrite.txt"
[ -f "$include_file" ] || fail "tools/include.txt is missing"
[ -f "$exclude_file" ] || fail "tools/exclude.txt is missing"

src=$(git -C "$src_arg" rev-parse --show-toplevel 2>/dev/null) || fail "not a git repository: $src_arg"

work="$out/.sync-work"
rm -rf "$work"
mkdir -p "$work/tree" "$work/new"
trap 'rm -rf "$work"' EXIT

# The lines of a list file without comments and blank lines.
entries() {
  grep -v -e '^[[:space:]]*#' -e '^[[:space:]]*$' "$1" || true
}

entries "$include_file" >"$work/include"
entries "$exclude_file" >"$work/exclude"
[ -s "$work/include" ] || fail "tools/include.txt names no path"

# The top-level names the include list covers: the only things a sync replaces.
cut -d/ -f1 "$work/include" | sort -u >"$work/tops"
while IFS= read -r top; do
  case "$top" in
    tools | .github | .git | .gitattributes | .gitignore | README.md | SOURCE | .sync-work | "" | . | ..)
      fail "tools/include.txt may not name the top-level path '$top'"
      ;;
  esac
done <"$work/tops"

# Whether path $1 is under an include line and matches no exclude glob.
keep() {
  local path=$1 line wanted=1
  while IFS= read -r line; do
    case "$line" in
      */) case "$path" in "$line"*) wanted=0 ;; esac ;;
      *) if [ "$path" = "$line" ]; then wanted=0; fi ;;
    esac
    if [ "$wanted" -eq 0 ]; then break; fi
  done <"$work/include"
  if [ "$wanted" -ne 0 ]; then return 1; fi
  while IFS= read -r line; do
    # shellcheck disable=SC2254 # the line is a glob on purpose
    case "$path" in $line) return 1 ;; esac
  done <"$work/exclude"
  return 0
}

# The candidate files, one relative path a line, into $work/candidates, and their contents under
# $work/tree.
if [ "$mode" = --commit ]; then
  # A tree id works too: the content of a commit not made yet, checked here before it is made.
  commit=$(git -C "$src" rev-parse --verify --quiet "$rev^{commit}" || git -C "$src" rev-parse --verify --quiet "$rev^{tree}") || fail "no commit or tree $rev"
  # shellcheck disable=SC2046 # one pathspec per include line, none holds a space
  git -C "$src" archive --format=tar "$commit" -- $(command cat "$work/include") \
    | tar -x -f - -C "$work/tree"
  dirty=no
else
  commit=$(git -C "$src" rev-parse --verify HEAD)
  # shellcheck disable=SC2046 # one pathspec per include line, none holds a space
  git -C "$src" -c core.quotePath=false ls-files -co --exclude-standard -- $(command cat "$work/include") >"$work/listed"
  while IFS= read -r path; do
    # A tracked file deleted on disk is left out, as the worktree no longer has it.
    if [ -f "$src/$path" ] || [ -L "$src/$path" ]; then
      mkdir -p "$work/tree/$(dirname "$path")"
      cp -p "$src/$path" "$work/tree/$path"
    fi
  done <"$work/listed"
  # shellcheck disable=SC2046 # as above
  if [ -n "$(git -C "$src" -c core.quotePath=false status --porcelain -- $(command cat "$work/include"))" ]; then
    dirty=yes
  else
    dirty=no
  fi
fi

(cd "$work/tree" && find . \( -type f -o -type l \) | sed 's|^\./||' | LC_ALL=C sort) >"$work/candidates"

# Every include line must match a file, so a renamed source path fails here, not in a test run.
while IFS= read -r line; do
  # A folder line matches a path it begins; a file line, a path equal to it.
  if ! awk -v want="$line" '
    (want ~ /\/$/ && index($0, want) == 1) || $0 == want { found = 1; exit }
    END { exit !found }
  ' "$work/candidates"; then
    fail "tools/include.txt: '$line' matches no file in the source"
  fi
done <"$work/include"

count=0
while IFS= read -r path; do
  if keep "$path"; then
    mkdir -p "$work/new/$(dirname "$path")"
    mv "$work/tree/$path" "$work/new/$path"
    count=$((count + 1))
  fi
done <"$work/candidates"

# The text changes in the copies. A line names a file, a perl regex whose first group is kept,
# and the text written after that group. A line whose file was not copied, or whose regex
# matches nothing, fails the sync, so a change in the source is noticed.
if [ -f "$rewrite_file" ]; then
  entries "$rewrite_file" >"$work/rewrite"
  while IFS=$'\t' read -r path pattern text; do
    file="$work/new/$path"
    [ -f "$file" ] || fail "tools/rewrite.txt: '$path' was not copied"
    RW_PATTERN="$pattern" RW_TEXT="$text" perl -0pi -e '
      BEGIN { $n = 0 }
      $n += s/$ENV{RW_PATTERN}/$1$ENV{RW_TEXT}/g;
      END { exit($n ? 0 : 1) }' "$file" || fail "tools/rewrite.txt: nothing matches in '$path'"
  done <"$work/rewrite"
fi

# Every file a copied Rust source includes at build time (include_str! or include_bytes! with a plain
# path) must be copied too, so a missing file fails the sync, not the compile of a test run.
# classes.dex is made by the Android build, is not in git, and only an Android build reads it.
# Comment lines are skipped first: a doc comment may show an include as an example
# (framebind-test's plugin/contract.rs shows `include_str!("../Cargo.toml")`), which builds nothing.
missing=$(cd "$work/new" && KNOWN_MISSING='framebind/vendor/accesskit_android/classes.dex' \
  find . -name '*.rs' -type f -exec perl -0777 -ne '
  s{^[ \t]*//.*$}{}mg;
  while (/include_(?:str|bytes)!\(\s*"([^"]+)"\s*,?\s*\)/g) {
    my $rel = $1;
    (my $dir = $ARGV) =~ s{/[^/]*$}{};
    my @parts;
    for my $seg (split m{/}, "$dir/$rel") {
      next if $seg eq "" || $seg eq ".";
      if ($seg eq "..") { pop @parts } else { push @parts, $seg }
    }
    my $path = join "/", @parts;
    next if grep { $_ eq $path } split / /, $ENV{KNOWN_MISSING};
    print "$path (from $ARGV)\n" unless -e $path;
  }' {} +)
[ -z "$missing" ] || fail "copied sources include files that are not copied; add them to tools/include.txt:
$missing"

# Replace the covered top-level folders and SOURCE, nothing else.
while IFS= read -r top; do
  rm -rf "${out:?}/$top"
  if [ -e "$work/new/$top" ]; then mv "$work/new/$top" "$out/$top"; fi
done <"$work/tops"

{
  echo "commit=$commit"
  echo "mode=${mode#--}"
  echo "dirty=$dirty"
} >"$out/SOURCE"

echo "synced $count files from $commit (${mode#--}, dirty=$dirty)"
