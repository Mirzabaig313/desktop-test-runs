# Shared by every probe step. EnergyProbeInstrumentation writes this file and then one step's
# file to the stdin of a shell (UiAutomation.executeShellCommandRw), inside one `{ ... }` group
# so the shell has parsed everything before a command could read its stdin. Every line a step
# prints to stdout is a set of `word=number` pairs: the app logs only those lines.
D="${FRAMEBIND_PROBE_DIR:-/sdcard/Download/framebind-probe}"
POWER_STATS=android.hardware.power.stats.IPowerStats/default
GALLERY=dev.framebind.gallery
LAB_PROPERTY=debug.framebind.renderer
mkdir -p "$D"

# The screen size, for the flings; the fallback is a common phone size.
# Probe 3 and 4 set SKIP_WM_SIZE: their scripts send no input, and `wm size` would delay the first
# command after a measured window.
size=""
[ -n "${SKIP_WM_SIZE:-}" ] || size="$(wm size | grep -o '[0-9][0-9]*x[0-9][0-9]*' | tail -n 1)"
W="${size%x*}"
H="${size#*x}"
if [ -z "$size" ]; then
  W=1080
  H=2400
fi

# bytes FILE and lines FILE: a count, 0 when the file is missing.
bytes() { n="$(wc -c 2>/dev/null < "$1" | tr -d ' ')"; echo "${n:-0}"; }
lines() { n="$(wc -l 2>/dev/null < "$1" | tr -d ' ')"; echo "${n:-0}"; }
# matches PATTERN FILE: how many lines match (a count, 0 when none).
matches() { grep -c -i -E "$1" "$2" || true; }
# stats FILE EXIT: a command's exit code and the size of the file that holds its output.
stats() { echo "exit=$2 bytes=$(bytes "$1") lines=$(lines "$1")"; }

# snapshot FILE NUMBER: one reading of the power-stats HAL, kept whole in FILE.
snapshot() {
  dumpsys "$POWER_STATS" > "$D/$1" 2>&1
  code=$?
  echo "snapshot=$2 exit=$code bytes=$(bytes "$D/$1")"
}

# start_gallery FILE: starts the gallery and waits for its first frame.
start_gallery() {
  am start -W -n "$GALLERY/.MainActivity" > "$D/$1" 2>&1
  code=$?
  echo "start_exit=$code started_ok=$(matches '^Status: ok' "$D/$1")"
}

# note_focus FILE: records the focused window; prints 1 when it is the gallery's.
note_focus() {
  dumpsys window | grep mCurrentFocus > "$D/$1" 2>&1
  echo "gallery_focused=$(matches 'dev\.framebind\.gallery' "$D/$1")"
}

gallery_has_focus() { grep -q 'dev\.framebind\.gallery' "$D/$1"; }

# Half the screen upwards in 100 ms, as scripts/measure.sh sends it.
fling() { input swipe $((W / 2)) $((H * 3 / 4)) $((W / 2)) $((H / 4)) 100; }
