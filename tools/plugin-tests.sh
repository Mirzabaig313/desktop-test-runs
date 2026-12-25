#!/usr/bin/env bash
# Runs each group of the plugins' Windows tests, all of them also after a failure, with one log a
# group, and reports every log through annotate.py.
#
# Usage: tools/plugin-tests.sh <folder for the logs>     (from framebind/)
set -uo pipefail

logs=$1
python="$(command -v python3 || command -v python)"
summary=()
failed=0

# GitHub keeps ten annotations a step, so the groups' results are one annotation, made at the end.
group() {
  local name=$1 result=passed
  shift
  echo "::group::$name"
  "$@" 2>&1 | tee "$logs/$name.log" || result=FAILED
  echo "::endgroup::"
  if [ "$result" = FAILED ]; then failed=1; fi
  summary+=("$name $result, $(grep -c '^test .* ok$' "$logs/$name.log") tests ok")
}

half=framebind-plugin
group build cargo test --no-run -p $half-https-desktop -p $half-connectivity-desktop \
  -p $half-file-picker-desktop -p $half-demo-desktop -p $half-live-update-desktop
group connectivity cargo test -p $half-connectivity-desktop --lib -- --include-ignored
group connectivity-system cargo test -p $half-connectivity-desktop --test system_network -- --ignored --nocapture
group file-picker cargo test -p $half-file-picker-desktop --lib -- --include-ignored --skip by_hand
group file-picker-filter cargo test -p $half-file-picker-desktop --test filter_time -- --include-ignored --nocapture
group demo cargo test -p $half-demo-desktop --lib -- --include-ignored
group live-update cargo test -p $half-live-update-desktop --lib -- --include-ignored --skip by_hand
group https cargo test -p $half-https-desktop --lib
group https-winhttp cargo test -p $half-https-desktop --lib winhttp::tests -- --ignored
group https-loopback env RUSTFLAGS="--cfg framebind_lab" cargo test -p $half-https-desktop --test loopback -- \
  --ignored --test-threads=1 --nocapture

level=notice
if [ "$failed" = 1 ]; then level=error; fi
echo "::$level title=Groups::$(printf '%s%%0A' "${summary[@]}")"
# What the tests with --nocapture say of this machine.
said=$(grep -h -v -e '^test ' -e '^running ' -e '^ *Compiling ' -e '^$' \
  "$logs"/connectivity-system.log "$logs"/file-picker-filter.log "$logs"/https-loopback.log | head -c 20000)
echo "::notice title=What the tests said::${said//$'\n'/%0A}"
cat "$logs"/*.log >"$logs/all.txt"
"$python" ../tools/annotate.py "$logs/all.txt"
exit "$failed"
