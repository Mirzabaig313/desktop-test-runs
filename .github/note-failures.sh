#!/usr/bin/env bash
# Trial only: runs one step of a job and, when it fails, repeats the lines that say why as a note of
# the run, which can be read without signing in. The script of the step is the first argument.
log=$(mktemp)
bash --noprofile --norc -eo pipefail "$1" 2>&1 | tee "$log"
code=${PIPESTATUS[0]}
if [ "$code" -ne 0 ]; then
  plain=$(sed -E 's/\x1b\[[0-9;]*m//g; s/\r$//' "$log")
  picked=$(printf '%s\n' "$plain" | grep -E -A3 '^(error|warning: unused)|panicked at|\.\.\. FAILED|^FAIL|^\(fail\)|^error: |FAILED$|^not ok|^e: |What went wrong|^test result: FAILED' | grep -v '^--$' | head -c 45000)
  text="exit $code
== picked
$picked
== end of the log
$(printf '%s\n' "$plain" | tail -n 45 | tail -c 9000)"
  text=${text//'%'/%25}
  text=${text//$'\r'/%0D}
  text=${text//$'\n'/%0A}
  echo "::error title=Step failed::$text"
fi
rm -f "$log"
exit "$code"
# trial: the Mac again, 2311
