#!/usr/bin/env bash
# Trial only: the tool's tests, their failures as a note of the run.
say() { local text=${2//'%'/%25}; text=${text//$'\r'/}; text=${text//$'\n'/%0A}; echo "::notice title=$1::$text"; }
cargo test --locked --no-fail-fast -p framebind-cli >"$RUNNER_TEMP/t.txt" 2>&1
say "tests" "$(grep -E '^test result|FAILED|^error' "$RUNNER_TEMP/t.txt" | sort | uniq -c)
$(grep -A14 'panicked at' "$RUNNER_TEMP/t.txt" | head -c 9000)"
exit 0
