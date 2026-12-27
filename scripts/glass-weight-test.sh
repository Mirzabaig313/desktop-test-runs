#!/usr/bin/env bash
# Tests glass-weight.sh with a stub adb in a temporary folder, so no call can reach a phone. The fake phone
# keeps its two properties in files and answers logcat by the arm the renderer property asks for. Its log still
# holds lines of the process before, as a phone's does.
# Usage: scripts/glass-weight-test.sh (exits non-zero when a case fails; needs bun)
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
scratch="$(mktemp -d "${TMPDIR:-/tmp}/glass-weight-test.XXXXXX")"
trap 'rm -rf "$scratch"' EXIT
export FAKE_PHONE="$scratch/phone"
export GLASS_WEIGHT_WAIT_S=0
mkdir "$FAKE_PHONE" "$scratch/bin"
failures=0

has() {
  case "$2" in
    *"$3"*) echo "ok   $1" ;;
    *)
      printf 'FAIL %s\n  not found: %s\n  in: %s\n' "$1" "$3" "$2"
      failures=$((failures + 1))
      ;;
  esac
}
eq() { has "$1" "[$2]" "[$3]"; }

command cat >"$scratch/bin/adb" <<'STUB'
#!/usr/bin/env bash
p="$FAKE_PHONE"
printf '%s\n' "$*" >>"$p/log"
put() { if [ "$2" = "''" ]; then : >"$p/$1"; else printf '%s\n' "$2" >"$p/$1"; fi; }
case "$*" in
  devices) printf 'List of devices attached\nserial\tdevice\n' ;;
  "shell pm path "*) echo package:/data/app ;;
  "shell getprop debug.framebind.renderer") command cat "$p/renderer" ;;
  "shell getprop debug.framebind.frame_stats") command cat "$p/stats" ;;
  "shell setprop debug.framebind.renderer "*) put renderer "$4" ;;
  "shell setprop debug.framebind.frame_stats "*) put stats "$4" ;;
  "shell date "*) printf '12-26 10:00:00.000\r\n' ;;
  "shell am force-stop dev.framebind.gallery") ;;
  "shell am start -W -n dev.framebind.gallery/.MainActivity") echo $(($(command cat "$p/pid") + 1)) >"$p/pid" ;;
  "shell pidof dev.framebind.gallery") command cat "$p/pid" ;;
  "shell dumpsys window") echo "  mCurrentFocus=Window{1 u0 ${FAKE_FRONT:-dev.framebind.gallery}/x.MainActivity}" ;;
  "logcat -d "*"-T 12-26 10:00:00.000 -s Framebind:I")
    case "$*" in
      *" --pid=$(command cat "$p/pid") "*) ;;
      *) for ((i = 0; i < 40; i++)); do echo "12-26 10:00:00.100  1  2 I Framebind: replay passes=32 frames=20 median_ns=7"; done ;;
    esac
    say() { printf '12-26 10:00:01.000  1  2 I Framebind: %s\r\n' "$1"; }
    ns=200000 glass="" pass=--
    if grep -q 'glass=again' "$p/renderer"; then
      ns=280000 glass=" glass_median_ns=900000 glass_p10_ns=1 glass_p90_ns=2" pass=900000
    fi
    for ((i = 0; i < ${FAKE_LINES:-29}; i++)); do say "replay passes=32 frames=20 median_ns=$ns p10_ns=1 p90_ns=2 surface_px=9$glass"; done
    say "report ui_ns=1 glass_surfaces=1 glass_backdrop_area_px=100000 glass_blur_area_px=100000 glass_composite_area_px=250000 glass_reused=0 glass_gpu_ns=$pass"
    ;;
  *) printf '%s\n' "$*" >>"$p/unexpected"; exit 1 ;;
esac
STUB
chmod +x "$scratch/bin/adb"
PATH="$scratch/bin:$PATH"

# Runs the script on a phone whose renderer property holds $1; its output and exit code go to $out.
run() {
  printf '%s' "$1" >"$FAKE_PHONE/renderer"
  printf '0\n' >"$FAKE_PHONE/stats"
  : >"$FAKE_PHONE/log"
  echo 100 >"$FAKE_PHONE/pid"
  shift
  out="$("$here/glass-weight.sh" "$@" 2>&1 && echo "exit 0" || echo "exit $?")"
}
restored() {
  eq "$1: both properties are as before" "$(command cat "$FAKE_PHONE/renderer")|$(command cat "$FAKE_PHONE/stats")" "|0"
}

run "" 2
has "it prints the line for weights.rs" "$out" "    glass: Some(GlassWeights { pass: 1.50000, composite: 0.32000 }),"
has "it ends well" "$out" "exit 0"
restored "a whole run"
eq "each round has both arms, in turn" \
  "$(sed -n 's/^shell setprop debug.framebind.renderer \(clamp.*\)/\1/p' "$FAKE_PHONE/log" | tr '\n' ' ')" \
  "clamp=0,opaque=0,replay=32,open=glass_weight clamp=0,opaque=0,replay=32,open=glass_weight,glass=again clamp=0,opaque=0,replay=32,open=glass_weight clamp=0,opaque=0,replay=32,open=glass_weight,glass=again "

FAKE_FRONT=com.android.systemui run "" 1
has "a locked phone stops it" "$out" "error: the gallery is not in front"
has "a locked phone is a failure" "$out" "exit 1"
restored "a locked phone"

FAKE_LINES=3 run "" 1
has "a gallery that logs no replay stops it" "$out" "fewer than 10 replay lines"
restored "a gallery that logs no replay"

# Stopped while it waits for lines: the phone is put back all the same.
printf '' >"$FAKE_PHONE/renderer"
printf '0\n' >"$FAKE_PHONE/stats"
for signal in TERM HUP; do
  : >"$FAKE_PHONE/log"
  FAKE_LINES=3 GLASS_WEIGHT_WAIT_S=60 "$here/glass-weight.sh" 1 >/dev/null 2>&1 &
  script=$!
  for ((i = 0; i < 100; i++)); do
    if grep -q '^logcat ' "$FAKE_PHONE/log"; then break; fi
    sleep 0.1
  done
  has "$signal: the renderer property was set" "$(command cat "$FAKE_PHONE/renderer")" "open=glass_weight"
  kill -s "$signal" "$script"
  code=0
  wait "$script" || code=$?
  eq "$signal: it ends with the signal's code" "$code" "$((128 + $(kill -l "$signal")))"
  restored "$signal"
done

run "replay=8" 1
has "a property left set is refused" "$out" "holds a value"
eq "and nothing is changed" "$(grep -c 'setprop\|force-stop' "$FAKE_PHONE/log" || true)" "0"

run "" 10
has "too many rounds are refused" "$out" "exit 2"
eq "no unknown adb call was made" "$(command cat "$FAKE_PHONE/unexpected" 2>/dev/null || true)" ""

if [ "$failures" -gt 0 ]; then
  echo "$failures failed"
  exit 1
fi
echo "all passed"
