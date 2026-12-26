#!/usr/bin/env bash
# Trial only: does a program the tool started keep the tool's own output open?
say() { local text=${2//'%'/%25}; text=${text//$'\r'/}; text=${text//$'\n'/%0A}; echo "::notice title=$1::$text"; }
tool="$PWD/target/debug/framebind.exe"
adb="$ANDROID_HOME/platform-tools/adb.exe"
piped() { # title: the tool's output through a pipe, read to its end, for at most 40 s
  local begin=$SECONDS code
  timeout -k 5 40 bash -c '"$0" doctor --offline | cat >"$1"' "$tool" "$RUNNER_TEMP/piped.txt" </dev/null; code=$?
  all+="$1: exit $code after $((SECONDS - begin)) s, $(wc -l <"$RUNNER_TEMP/piped.txt") lines"$'\n'
}
all=""
"$adb" kill-server >/dev/null 2>&1; sleep 2
piped "no adb server before"
piped "an adb server from before"
"$adb" kill-server >/dev/null 2>&1; sleep 2
"$adb" start-server >/dev/null 2>&1; sleep 2
piped "an adb server the shell started"
"$adb" kill-server >/dev/null 2>&1; sleep 2
mv "$adb" "$adb.away"; piped "no adb at all"; mv "$adb.away" "$adb"
say "pipe" "$all"
exit 0
