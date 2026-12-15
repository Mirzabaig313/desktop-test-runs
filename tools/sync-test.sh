#!/usr/bin/env bash
# Tests tools/sync.sh on a small fixture repository made in a temporary folder: no network, no
# cargo. Usage: tools/sync-test.sh
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# Keep the user's git configuration (signing, hooks, templates) out of the fixture.
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
g() { git -C "$tmp/dev" -c user.name=fixture -c user.email=fixture -c commit.gpgsign=false "$@"; }

failures=0
fail() {
  echo "FAIL: $*" >&2
  failures=$((failures + 1))
}
present() { [ -e "$tmp/out/$1" ] || fail "$2: $1 is missing"; }
absent() { [ ! -e "$tmp/out/$1" ] || fail "$2: $1 is present"; }

# The development repository.
mkdir -p "$tmp/dev/fw/src" "$tmp/dev/fw/docs/api" "$tmp/dev/fw/docs/plans" "$tmp/dev/font"
printf 'fn main() {}\n' >"$tmp/dev/fw/src/main.rs"
printf 'notes\n' >"$tmp/dev/fw/src/notes.tmp"
printf '#!/bin/sh\n' >"$tmp/dev/fw/run.sh"
chmod +x "$tmp/dev/fw/run.sh"
printf 'api\n' >"$tmp/dev/fw/docs/api/core.txt"
printf 'internal\n' >"$tmp/dev/fw/docs/plans/plan.md"
printf 'font\n' >"$tmp/dev/font/a.ttf"
printf 'developer {\n  id.set("someone")\n  name.set("Some One")\n}\n' >"$tmp/dev/fw/src/pub.kts"
printf 'other\n' >"$tmp/dev/font/b.ttf"
printf '*.log\n' >"$tmp/dev/.gitignore"
g init -q
g add -A
g commit -q -m fixture
commit=$(g rev-parse HEAD)

# The test runs repository: this tools/ folder's script, with the fixture's lists.
mkdir -p "$tmp/out/tools" "$tmp/out/.github"
cp "$here/sync.sh" "$tmp/out/tools/sync.sh"
printf '# a comment\nfw/src/\nfw/run.sh\nfw/docs/api/\n\nfont/a.ttf\n' >"$tmp/out/tools/include.txt"
printf '*.tmp\n' >"$tmp/out/tools/exclude.txt"
rewrites() {
  printf '# a comment\nfw/src/pub.kts\t(developer \\{\\s*id\\.set\\(")[^"]*\tneutral\n' >"$tmp/out/tools/rewrite.txt"
  printf 'fw/src/pub.kts\t(developer \\{\\s*id\\.set\\("[^"]*"\\)\\s*name\\.set\\(")[^"]*\tNeutral Authors\n' >>"$tmp/out/tools/rewrite.txt"
}
rewrites
printf 'kept\n' >"$tmp/out/README.md"
printf 'kept\n' >"$tmp/out/.github/ci.yml"

run() { "$tmp/out/tools/sync.sh" "$@" >"$tmp/log" 2>&1; }

# --commit: the included paths, less the excluded ones.
run "$tmp/dev" --commit HEAD || fail "commit: exit $? ($(command cat "$tmp/log"))"
present fw/src/main.rs commit
present fw/docs/api/core.txt commit
present font/a.ttf commit
absent fw/src/notes.tmp "commit: excluded"
absent fw/docs/plans/plan.md "commit: not included"
absent font/b.ttf "commit: not included"
[ -x "$tmp/out/fw/run.sh" ] || fail "commit: run.sh lost its exec bit"
grep -q -x "commit=$commit" "$tmp/out/SOURCE" || fail "commit: SOURCE lacks the full commit id"
grep -q -x "dirty=no" "$tmp/out/SOURCE" || fail "commit: SOURCE is not dirty=no"
if grep -q -F "$tmp" "$tmp/out/SOURCE"; then fail "commit: SOURCE holds a local path"; fi
present README.md "commit: untouched"
present .github/ci.yml "commit: untouched"
present tools/include.txt "commit: untouched"
absent .sync-work "commit: work folder left"
grep -q 'id.set("neutral")' "$tmp/out/fw/src/pub.kts" || fail "rewrite: the id is not changed"
grep -q 'name.set("Neutral Authors")' "$tmp/out/fw/src/pub.kts" || fail "rewrite: the name is not changed"
if grep -q -i 'someone\|some one' "$tmp/out/fw/src/pub.kts"; then fail "rewrite: the old text is left"; fi

# --worktree: untracked files come in, ignored ones do not, and the tree is dirty.
printf 'new\n' >"$tmp/dev/fw/src/new.rs"
printf 'log\n' >"$tmp/dev/fw/src/build.log"
run "$tmp/dev" --worktree || fail "worktree: exit $? ($(command cat "$tmp/log"))"
present fw/src/new.rs "worktree: untracked"
absent fw/src/build.log "worktree: ignored"
absent fw/src/notes.tmp "worktree: excluded"
grep -q -x "dirty=yes" "$tmp/out/SOURCE" || fail "worktree: SOURCE is not dirty=yes"
grep -q -x "mode=worktree" "$tmp/out/SOURCE" || fail "worktree: SOURCE lacks the mode"

# --commit again: the untracked file of the last sync is gone (stale files are removed).
run "$tmp/dev" --commit "$commit" || fail "re-sync: exit $?"
absent fw/src/new.rs "re-sync: stale"

# A deleted tracked file stays out of a worktree sync.
rm "$tmp/dev/fw/src/main.rs"
run "$tmp/dev" --worktree || fail "deleted: exit $? ($(command cat "$tmp/log"))"
absent fw/src/main.rs "worktree: deleted on disk"
g checkout -q -- fw/src/main.rs

# A rewrite that matches nothing, or names a file that was not copied, fails the sync.
printf 'fw/src/pub.kts\t(publisher \\{)[^"]*\tneutral\n' >"$tmp/out/tools/rewrite.txt"
if run "$tmp/dev" --commit "$commit"; then fail "rewrite: exit 0 with no match"; fi
grep -q "nothing matches in 'fw/src/pub.kts'" "$tmp/log" || fail "rewrite: the message does not name the file"
printf 'fw/src/gone.kts\t(a)b\tc\n' >"$tmp/out/tools/rewrite.txt"
if run "$tmp/dev" --commit "$commit"; then fail "rewrite: exit 0 with a file that was not copied"; fi
rewrites

# An include line that matches nothing fails, and leaves the last sync in place.
printf 'fw/src/\nfw/gone.rs\n' >"$tmp/out/tools/include.txt"
if run "$tmp/dev" --worktree; then fail "missing include: exit 0"; fi
grep -q "fw/gone.rs" "$tmp/log" || fail "missing include: the message does not name the line"
present fw/docs/api/core.txt "missing include: last sync kept"

# An include line may not take over tools/ or the other repository files.
printf 'tools/\n' >"$tmp/out/tools/include.txt"
if run "$tmp/dev" --worktree; then fail "tools include: exit 0"; fi
present tools/sync.sh "tools include: untouched"

# Bad arguments.
if run "$tmp/dev"; then fail "usage: exit 0 with no mode"; fi
if run "$tmp/dev" --commit; then fail "usage: exit 0 with no rev"; fi
if run "$tmp/dev" --commit no-such-rev; then fail "usage: exit 0 with an unknown rev"; fi
if run "$tmp" --worktree; then fail "usage: exit 0 outside a repository"; fi

if [ "$failures" -ne 0 ]; then
  echo "$failures failure(s)" >&2
  exit 1
fi
echo "ok sync-test"
