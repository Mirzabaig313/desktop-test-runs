#!/usr/bin/env bash
# Tests lab-iphone.sh with no Xcode and no device: the arguments it refuses, the command it prints
# for a zip it is given, the exit code of gcloud, and that neither what gcloud names nor the home
# folder comes through. The stub gcloud prints fixtures/lab-iphone/gcloud-output.txt, made-up lines in
# gcloud's form, then more forms of a project id and a path under the home folder.
# The build itself is not tested here: it needs Xcode's runner template.
# Usage: scripts/lab-iphone-test.sh (exits non-zero when a case fails)
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/lab-iphone-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/framebind/scripts" "$work/bin"
cp "$here/lab-iphone.sh" "$work/framebind/scripts/"
script="$work/framebind/scripts/lab-iphone.sh"
zip="$work/built.zip"
printf 'zip\n' >"$zip"
said="$work/said.txt"
command cat "$here/fixtures/lab-iphone/gcloud-output.txt" >"$said"
printf '%s\n' 'Project [madeup-project]' 'Project: madeup-project' 'projectId=madeup-project' \
  '"project_id": "madeup-project"' "Uploading [$zip] to Firebase Test Lab..." >>"$said"
printf '%s\n' '#!/usr/bin/env bash' "command cat '$said'" "exit \"\${STUB_EXIT:-0}\"" >"$work/bin/gcloud"
chmod +x "$work/bin/gcloud"
# The temporary tree is the home folder, so the zip lies under it.
export HOME="$work" PATH="$work/bin:$PATH" LAB_IPHONE_STAMP=now

failures=0
check() {
  if [ "$2" = "$3" ]; then
    echo "ok   $1"
  else
    printf 'FAIL %s\n  expected: %s\n  actual:   %s\n' "$1" "$3" "$2"
    failures=$((failures + 1))
  fi
}
exit_of() {
  local code=0
  "$@" >"$work/out" 2>&1 || code=$?
  echo "$code"
}

check "an unknown argument" "$(exit_of "$script" --nope)" 2
check "a device with a space" "$(exit_of "$script" --device 'model=a b')" 2
check "a test name with a slash" "$(exit_of "$script" --only 'x/test1')" 2
check "--only with a given zip" "$(exit_of "$script" --zip "$zip" --only test2Glass)" 2
check "a timeout with no unit" "$(exit_of "$script" --timeout 30)" 2
check "an empty --zip" "$(exit_of "$script" --zip '')" 2
check "no zip there" "$(exit_of "$script" --zip "$work/none.zip")" 1
check "no built gallery" "$(exit_of "$script")" 1
check "and says so" "$(command grep -c 'there is no built gallery' "$work/out" || true)" 1

check "prints, runs nothing" "$(exit_of "$script" --zip "$zip" --device model=iphonese3,version=26.3)" 0
# shellcheck disable=SC2088 # the ~ is the text the script prints
check "the printed command" "$(command cat "$work/out")" \
  "gcloud firebase test ios run --type xctest --test ~/built.zip --device model=iphonese3,version=26.3 --timeout 15m --results-dir framebind-gallery-now"

check "a longer run" "$(exit_of "$script" --zip "$zip" --timeout 30m)" 0
check "is in the command" "$(command grep -c -e '--timeout 30m ' "$work/out" || true)" 1

check "gcloud's own exit code" "$(STUB_EXIT=10 exit_of "$script" --run --zip "$zip")" 10
leaks="$(command grep -cE 'madeup-project|https?://|gs://|test-lab-|[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+\.' "$work/out" || true)"
check "no address, bucket, project or account comes through" "$leaks" 0
check "no path under the home folder comes through" "$(command grep -c -F -e "$HOME" "$work/out" || true)" 0
check "the raw output is kept" "$(command cmp "$said" \
  "$work/framebind/target/apple/gallery-lab/gcloud.log" && echo same)" same

[ "$failures" -eq 0 ] || exit 1
