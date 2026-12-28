# Shared by every probe step. Written with the step to one shell's stdin, inside `{ ... }` so that
# the shell parses it all before a command can read the rest. The app logs only output lines made of
# `word=number` pairs.
D="${FRAMEBIND_PROBE_DIR:-/sdcard/Download/framebind-probe}"
POWER_STATS=android.hardware.power.stats.IPowerStats/default
GALLERY=dev.framebind.gallery
LAB_PROPERTY=debug.framebind.renderer
mkdir -p "$D"

# Screen size for the flings. Probes 3 and 4 set SKIP_WM_SIZE: `wm size` would delay the first
# command after a measured window.
size=""
[ -n "${SKIP_WM_SIZE:-}" ] || size="$(wm size | grep -o '[0-9][0-9]*x[0-9][0-9]*' | tail -n 1)"
W="${size%x*}"
H="${size#*x}"
if [ -z "$size" ]; then
  W=1080
  H=2400
fi

bytes() { n="$(wc -c 2>/dev/null < "$1" | tr -d ' ')"; echo "${n:-0}"; }
lines() { n="$(wc -l 2>/dev/null < "$1" | tr -d ' ')"; echo "${n:-0}"; }
# Count of matching lines, 0 when the file is missing.
matches() { grep -c -i -E "$1" "$2" || true; }
stats() { echo "exit=$2 bytes=$(bytes "$1") lines=$(lines "$1")"; }

# One power-stats reading, kept in FILE.
snapshot() {
  dumpsys "$POWER_STATS" > "$D/$1" 2>&1
  code=$?
  echo "snapshot=$2 exit=$code bytes=$(bytes "$D/$1")"
}

# Starts the gallery and waits for its first frame.
start_gallery() {
  am start -W -n "$GALLERY/.MainActivity" > "$D/$1" 2>&1
  code=$?
  echo "start_exit=$code started_ok=$(matches '^Status: ok' "$D/$1")"
}

note_focus() {
  dumpsys window | grep mCurrentFocus > "$D/$1" 2>&1
  echo "gallery_focused=$(matches 'dev\.framebind\.gallery' "$D/$1")"
}

gallery_has_focus() { grep -q 'dev\.framebind\.gallery' "$D/$1"; }

# Half the screen upwards in 100 ms, as scripts/measure.sh does.
fling() { input swipe $((W / 2)) $((H * 3 / 4)) $((W / 2)) $((H / 4)) 100; }
