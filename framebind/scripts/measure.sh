#!/usr/bin/env bash
# Installs the gallery's APK on a connected device and measures frame statistics, memory and GPU
# memory on its List page, then memory once more on the Home page (`pss_settled_kb`,
# `gpu_settled_mib`). It stops when the app loses the focus.
# Usage: measure.sh [debug|release]
set -euo pipefail

profile="${1:-debug}"
case "$profile" in
  debug | release) ;;
  *)
    echo "usage: $0 [debug|release]" >&2
    exit 2
    ;;
esac

pkg="dev.framebind.gallery"
framebind_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
apk="$framebind_dir/android/gallery/build/outputs/apk/$profile/gallery-$profile.apk"
# Statistics lines to collect, and the most flings to spend on them.
want_lines=10
max_flings=15

# Reads "Override size", what the display really uses, before "Physical size".
parse_size() {
  tr -d '\r' | awk '
    /Override size:/ { o = $0 }
    /Physical size:/ { p = $0 }
    END { l = (o != "") ? o : p; if (l != "") print l }' |
    sed -n 's/.*: *\([0-9][0-9]*\)x\([0-9][0-9]*\).*/\1 \2/p'
}
count_frames() {
  grep -c 'frames=[0-9]' || true
}
# Total PSS in KB. The layout of dumpsys differs between Android versions.
parse_pss() {
  awk '/TOTAL PSS:/ {print $3; exit} /^ *TOTAL +[0-9]/ {print $2; exit}'
}
# Pss Total in KB of the row $1 of `dumpsys meminfo <pkg>` ("EGL mtrack" the app's graphics buffers,
# "GL mtrack" its GPU driver memory), 0 when the row is missing.
parse_mtrack() {
  tr -d '\r' | awk -v row="$1" '
    { line = $0; sub(/^ +/, "", line) }
    !found && index(line, row " ") == 1 { rest = substr(line, length(row) + 1); split(rest, f, " "); print f[1] + 0; found = 1 }
    END { if (!found) print 0 }'
}
# GPU memory in bytes of process $1 from `dumpsys gpu --gpumem`, empty when there is no line for it.
parse_gpu_mem() {
  tr -d '\r' | awk -v pid="$1" '
    !found && $1 == "Proc" && $2 == pid && $3 == "total:" { print $4; found = 1 }'
}
# Bytes on stdin as MiB with one decimal, empty for empty input.
to_mib() {
  awk 'NF { printf "%.1f\n", $1 / 1048576 }'
}
# The SUMMARY fields of the settled reading, from `dumpsys meminfo` output $1 and GPU bytes $2 (may
# be empty).
settled_fields() {
  local pss mib
  pss="$(parse_pss <<<"$1")"
  mib="$(to_mib <<<"$2")"
  printf 'pss_settled_kb=%s gpu_settled_bytes=%s gpu_settled_mib=%s' \
    "$pss" "${2:-none}" "${mib:-none}"
}
# The first mCurrentFocus line of `dumpsys window`, trimmed, or nothing.
parse_focus() {
  tr -d '\r' | awk '!found && /mCurrentFocus=/ { sub(/^ +/, ""); print; found = 1 }'
}
# Whether the focus line on stdin names package $1.
focus_is() {
  local line
  line="$(parse_focus)"
  case "$line" in
    *" $1/"*) return 0 ;;
    *) return 1 ;;
  esac
}
# The parsers read their whole input and get captured text from a here-string. A reader that stops
# early would end the writer with SIGPIPE, which pipefail turns into a failure.
meminfo() {
  adb shell dumpsys meminfo "$pkg"
}
gpu_mem() {
  local pid out
  pid="$(adb shell pidof "$pkg" | tr -d '\r' | awk '{print $1}')"
  if [ -z "$pid" ]; then return 0; fi
  out="$(adb shell dumpsys gpu --gpumem 2>/dev/null || true)"
  parse_gpu_mem "$pid" <<<"$out"
}
# Stops the script unless the app has the focus: input would go to whatever else is in front.
require_focus() {
  local out
  out="$(adb shell dumpsys window)"
  if ! focus_is "$pkg" <<<"$out"; then
    echo "error: $pkg is not the focused window; stopped before sending input." >&2
    echo "focus: $(parse_focus <<<"$out")" >&2
    exit 1
  fi
}
host_log() {
  adb logcat -d -s Framebind:I
}
# Waits until no new frames= line appears for two seconds in a row, at most 30 s. A line comes only
# after about a second of unbroken frames, so one quiet second is not enough.
settle() {
  local before after i quiet=0
  before="$(host_log | count_frames)"
  for ((i = 0; i < 30; i++)); do
    sleep 1
    after="$(host_log | count_frames)"
    if [ "$after" -eq "$before" ]; then
      quiet=$((quiet + 1))
      if [ "$quiet" -ge 2 ]; then return 0; fi
    else
      quiet=0
    fi
    before="$after"
  done
  echo "warning: frames= lines still growing after 30 s" >&2
}

# A release gallery logs its frames= lines only while this property is 1.
FRAME_STATS_PROP="debug.framebind.frame_stats"
FRAME_STATS_SET=0
FRAME_STATS_BEFORE=""
# The flag goes up before the write, so an exit between the write and the read-back still restores.
enable_frame_stats() {
  FRAME_STATS_BEFORE="$(adb shell getprop "$FRAME_STATS_PROP" | tr -d '\r')" || { echo "error: could not read $FRAME_STATS_PROP" >&2; return 1; }
  FRAME_STATS_SET=1
  adb shell setprop "$FRAME_STATS_PROP" 1 || { echo "error: could not set $FRAME_STATS_PROP" >&2; return 1; }
}
# The flag drops only when the phone holds the recorded value again.
restore_frame_stats() {
  local value="$FRAME_STATS_BEFORE" got
  if [ -z "$value" ]; then value="''"; fi
  adb shell setprop "$FRAME_STATS_PROP" "$value" || { echo "error: could not restore $FRAME_STATS_PROP" >&2; return 1; }
  got="$(adb shell getprop "$FRAME_STATS_PROP" | tr -d '\r')" || got="?"
  if [ "$got" != "$FRAME_STATS_BEFORE" ]; then
    echo "error: $FRAME_STATS_PROP still holds a value ($got) after restoring it" >&2
    return 1
  fi
  FRAME_STATS_SET=0
}
# The command that sets property $1 to $2 by hand. The host's shell removes the outer quotes, so an
# empty value needs quotes inside the remote command.
manual_setprop_command() {
  if [ -z "$2" ]; then printf 'adb shell "setprop %s '"''"'"' "$1"; else printf 'adb shell setprop %s %s' "$1" "$2"; fi
}
measure_cleanup() {
  if [ "$FRAME_STATS_SET" = 1 ] && ! restore_frame_stats 2>/dev/null; then
    echo "warning: $FRAME_STATS_PROP NOT restored (it was '$FRAME_STATS_BEFORE'; run: $(manual_setprop_command "$FRAME_STATS_PROP" "$FRAME_STATS_BEFORE"))" >&2
  fi
  adb shell am force-stop "$pkg" >/dev/null 2>&1 || true
}

# Tab presses from launch to the gallery's List row. The gallery's test
# `list_row_is_the_scripts_tab_stop` reads this line.
LIST_TAB_STOPS=5
# The keys that open the List page from launch.
list_keys() {
  local i keys=""
  for ((i = 0; i < LIST_TAB_STOPS; i++)); do keys+="KEYCODE_TAB "; done
  printf '%sKEYCODE_ENTER' "$keys"
}

# Serials of the ready devices, one a line. Split at the tab, since a serial found by mDNS can hold
# a space.
attached_devices() {
  adb devices | awk -F '\t' 'NR > 1 && $2 == "device" { print $1 }'
}

# `exit 0` runs only when the script is not sourced and `return` fails.
# shellcheck disable=SC2317
if [ "${MEASURE_SOURCE_ONLY:-}" = "1" ]; then return 0 2>/dev/null || exit 0; fi

# adb honours ANDROID_SERIAL. Without it there must be exactly one device.
devices="$(attached_devices)"
if [ -z "$devices" ]; then
  echo "error: no device connected (adb devices lists none). Plug in a phone with USB debugging or start an emulator." >&2
  exit 1
fi
if [ -z "${ANDROID_SERIAL:-}" ] && [ "$(printf '%s\n' "$devices" | wc -l | tr -d ' ')" -gt 1 ]; then
  echo "error: more than one device attached; set ANDROID_SERIAL to one of:" >&2
  printf '%s\n' "$devices" >&2
  exit 1
fi
if [ ! -f "$apk" ]; then
  echo "error: $apk not found; run scripts/build-android.sh $profile first" >&2
  exit 1
fi

adb install -r "$apk" >/dev/null
trap measure_cleanup EXIT
enable_frame_stats
adb logcat -c
adb shell am force-stop "$pkg"
# -W returns once the launch has drawn its first frame.
adb shell am start -W -n "$pkg/.MainActivity" >/dev/null

size="$(adb shell wm size | parse_size)"
if [ -z "$size" ]; then
  echo "error: could not read the screen size from 'adb shell wm size'" >&2
  exit 1
fi
read -r w h <<<"$size"
x="$((w / 2))"

# The host logs a frames= line only after a second of unbroken frames. A resting finger or a slow
# drag logs none, so a fling on the List page is measured. Nothing has the focus at launch: each Tab
# moves it one control on, and Enter opens the page.
require_focus
read -ra list_keys_array <<<"$(list_keys)"
adb shell input keyevent "${list_keys_array[@]}"
# Let the page slide in, then count only the lines of the flings.
sleep 1
adb logcat -b main -c

fling() {
  require_focus
  # Half the screen in 100 ms, well above the top fling speed.
  adb shell input swipe "$x" "$((h * 3 / 4))" "$x" "$((h / 4))" 100
}

flings=0
count=0
while [ "$count" -lt "$want_lines" ] && [ "$flings" -lt "$max_flings" ]; do
  fling
  flings="$((flings + 1))"
  # Let the fling end before the next one.
  sleep 3
  count="$(host_log | count_frames)"
  if [ "$count" -eq 0 ] && [ "$flings" -ge 3 ]; then
    echo "error: no frames= line after $flings flings; did the Tabs and Enter open the List page?" >&2
    echo "--- crashes ---" >&2
    adb logcat -b crash -d | grep -F "$pkg" >&2 || echo "no crashes" >&2
    exit 1
  fi
done

log="$(host_log)"
stats="$(printf '%s\n' "$log" | grep 'frames=[0-9]' | head -n "$want_lines" || true)"
echo "$stats"
if [ "$count" -lt "$want_lines" ]; then
  echo "warning: only $count of $want_lines stats lines captured in $flings flings" >&2
fi

# Memory while a fling animates.
fling
mem_anim="$(meminfo)"
pss_anim="$(parse_pss <<<"$mem_anim")"
egl_anim="$(parse_mtrack "EGL mtrack" <<<"$mem_anim")"
gl_anim="$(parse_mtrack "GL mtrack" <<<"$mem_anim")"

# A finger resting on a row for 3 s, and the second after it lifts, must log no frames= line.
settle
adb logcat -b main -c
require_focus
adb shell input swipe "$x" "$((h / 2))" "$x" "$((h / 2))" 3000
sleep 1
mem_idle="$(meminfo)"
pss_idle="$(parse_pss <<<"$mem_idle")"
egl_idle="$(parse_mtrack "EGL mtrack" <<<"$mem_idle")"
gl_idle="$(parse_mtrack "GL mtrack" <<<"$mem_idle")"
gpu_bytes="$(gpu_mem)"
gpu_mib="$(to_mib <<<"$gpu_bytes")"
idle_log="$(adb logcat -b main -d -s Framebind:I)"
idle_frames="$(printf '%s\n' "$idle_log" | count_frames)"
if [ "$idle_frames" -eq 0 ]; then idle_check=PASS; else idle_check=FAIL; fi

# Back on the Home page, with the List page freed and the transition over.
require_focus
adb shell input keyevent KEYCODE_BACK
settle
sleep 3
settled="$(settled_fields "$(meminfo)" "$(gpu_mem)")"

apk_bytes="$(wc -c <"$apk" | tr -d ' ')"

echo "--- crashes ---"
crashes="$(adb logcat -b crash -d | grep -F "$pkg" || true)"
if [ -z "$crashes" ]; then echo "no crashes"; else echo "$crashes"; fi

last="$(printf '%s\n' "$stats" | tail -n 1)"
ui_p99="$(printf '%s\n' "$last" | sed -n 's/.*ui_p99_us=\([0-9]*\).*/\1/p')"
render_p99="$(printf '%s\n' "$last" | sed -n 's/.*render_p99_us=\([0-9]*\).*/\1/p')"
echo "idle = no frames: $idle_check ($idle_frames frames= lines during a 3 s long press and 1 s after)"
echo "graphics (meminfo, KB): animating EGL mtrack=$egl_anim GL mtrack=$gl_anim; idle EGL mtrack=$egl_idle GL mtrack=$gl_idle"
if [ -n "$gpu_bytes" ]; then
  echo "GPU memory (dumpsys gpu --gpumem, idle): $gpu_bytes bytes = $gpu_mib MiB"
else
  echo "GPU memory: not reported (dumpsys gpu --gpumem has no line for the app)"
fi
echo "SUMMARY $profile: ui_p99_us=$ui_p99 render_p99_us=$render_p99 pss_animating_kb=$pss_anim pss_idle_kb=$pss_idle egl_mtrack_idle_kb=$egl_idle gl_mtrack_idle_kb=$gl_idle gpu_idle_bytes=${gpu_bytes:-none} gpu_idle_mib=${gpu_mib:-none} $settled apk_bytes=$apk_bytes idle_no_frames=$idle_check"
