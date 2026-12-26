#!/usr/bin/env bash
# Puts the attached phone back to the state the measuring scripts found it in, and prints what
# it reads back. Run it after every phone session, and after any session that was cut off:
# compare.sh restores what it changed only when it reaches its own end. With more than one
# device attached, ANDROID_SERIAL=<serial> in front of the command selects the phone.
#
# It changes only what compare.sh, measure.sh or a session's operator may have changed:
# - "stay awake while plugged in" off (`svc power stayon`); pass --stay-awake <value> to restore
#   a value other than 0 that was recorded before the session;
# - SurfaceFlinger timestats off and cleared;
# - the battery service's real state (`dumpsys battery reset`);
# - the frame-statistics switch `debug.framebind.frame_stats` to 0;
# - the renderer property `debug.framebind.renderer` to empty (compare.sh sets it to report=0 or
#   report=1 for the gallery and clears it on exit; a run that was killed leaves it);
# - the gallery and the three comparison apps stopped (with --uninstall: removed).
set -euo pipefail

stay_awake=0
uninstall=0
while [ $# -gt 0 ]; do
  case "$1" in
    --stay-awake) stay_awake="${2:?--stay-awake needs a value}"; shift 2 ;;
    --uninstall) uninstall=1; shift ;;
    *) echo "usage: phone-restore.sh [--stay-awake <value>] [--uninstall]" >&2; exit 2 ;;
  esac
done

apps="dev.framebind.gallery dev.framebind.nativetwin dev.framebind.composetwin dev.framebind.fluttertwin"

for app in $apps; do
  adb shell am force-stop "$app"
  if [ "$uninstall" = 1 ]; then adb uninstall "$app" >/dev/null 2>&1 || true; fi
done
adb shell dumpsys SurfaceFlinger --timestats -disable >/dev/null 2>&1 || true
adb shell dumpsys SurfaceFlinger --timestats -clear >/dev/null 2>&1 || true
adb shell dumpsys battery reset
adb shell setprop debug.framebind.frame_stats 0
adb shell setprop debug.framebind.renderer "''" # the remote shell reads '' as an empty value
if [ "$stay_awake" = 0 ]; then
  adb shell svc power stayon false
else
  adb shell settings put global stay_on_while_plugged_in "$stay_awake"
fi

# Read back, so the operator sees the state and not only the commands.
failed=0
got="$(adb shell settings get global stay_on_while_plugged_in | tr -d '\r')"
echo "stay_awake=$got"
if [ "$got" != "$stay_awake" ]; then failed=1; fi
got="$(adb shell getprop debug.framebind.frame_stats | tr -d '\r')"
echo "frame_stats=$got"
if [ "$got" != 0 ]; then failed=1; fi
got="$(adb shell getprop debug.framebind.renderer | tr -d '\r')"
echo "renderer=$got"
if [ -n "$got" ]; then failed=1; fi
running="$(adb shell ps -A | tr -d '\r' | grep -c framebind || true)"
echo "test_apps_running=$running"
if [ "$running" != 0 ]; then failed=1; fi
timestats_lines="$(adb shell dumpsys SurfaceFlinger --timestats -dump | wc -l | tr -d ' ')"
echo "timestats_dump_lines=$timestats_lines"
if [ "$timestats_lines" != 0 ]; then failed=1; fi
adb shell dumpsys battery | tr -d '\r' | grep -E 'powered: true|level:' | sed 's/^ */battery: /'
thermal_dump="$(adb shell dumpsys thermalservice | tr -d '\r')"
grep -m1 'Thermal Status' <<<"$thermal_dump" | sed 's/^ */thermal: /'

if [ "$failed" = 1 ]; then
  echo "error: the phone is not in its restored state; read the lines above" >&2
  exit 1
fi
echo "phone restored"
