#!/usr/bin/env bash
# Measures the gallery and its native twins the same way, on one phone, with the same scripted input
# and through the same system counters, and summarises the runs with a verdict per measure.
#
# Usage:
#   scripts/compare.sh build [--variant release|debug]
#       Build the platform-views twin (benchmarks/android-views). scripts/build-android.sh builds
#       the gallery.
#   scripts/compare.sh run <scenario> [--runs N] [--apps gallery,twin] [--variant release|debug]
#                          [--no-compile] [--layer <app>=<name>] [--raw <file>]
#       Append raw rows to benchmarks/results/android/raw/<date>-<scenario>.tsv or to --raw.
#       --apps takes the gallery and one of twin (the default), compose and flutter. The gallery may
#       carry one renderer switch, `gallery:<key>=<value>`, to compare a renderer setting. Its rows
#       go to <date>-<scenario>-<key>-<value>.tsv, and a switch the gallery ignored stops the run.
#       compose and flutter get raw files of their own.
#   scripts/compare.sh summarise <raw.tsv>
#       Medians, spreads and verdicts as Markdown tables, one per scenario, variant and run.
#   scripts/compare.sh layers [--apps gallery,twin|compose|flutter]
#       Print the SurfaceFlinger layers of each app and the one the script would read.
#
# Scenarios (`all` is the ones marked *):
#   launch*, settled*, rest*, background*, size*
#   battery            a minute of List flings and one at rest, from batterystats
#   return:list        the first frame after a return from Home
#   page:<name>*       list, gestures, motion, text, fields, plugins, drawing, widgets,
#                      widgets-stepped: a scripted window on a page of the gallery
#   page:list-gpu      the List flings, for GPU time per frame alone
#   page:feed, page:sheets, page:sheets-island, page:transition
#                      heavy screens over a card feed; not in the platform-views twin, the island
#                      dialog in Compose only
#   page:mixed, page:refresh, page:grid, page:sections
#                      the screens of the Lists page; Compose only
#   page:images        flings over photos; Compose only
#   page:glass, page:glass-gpu
#                      rows under a glass bar; Compose only
#   page:https         10 requests of 1 MiB and of 32 MiB; Compose only. Both apps must be measuring
#                      builds (build-android.sh --lab-https-ca), with scripts/lab-https-server.ts
#                      running and `adb reverse tcp:8443 tcp:8443` set.
#
# Reading the numbers:
# - The frame report costs the gallery GPU time that a twin does not pay, so it is on only in the
#   -gpu scenarios.
# - GPU time gets no verdict. A HWUI twin's comes from `dumpsys gfxinfo` and includes the wait in
#   the queue, the gallery's from timestamps in its own command buffer, about one frame a second.
# - page:refresh gets no verdict on frames: the gallery's spinner steps 8 times a second, Material's
#   draws every frame.
# - page:transition also writes the window's frames to <raw>-frames-<start>-<app>-run<N>.tsv and a
#   summary to <raw>-bursts.txt. Odd bursts are pushes, even ones pops.
# - The HTTPS peak memory is coarse, since each reading takes a few hundred ms.
#
# The phone: input goes only to the focused app. debug.framebind.renderer must be empty at the
# start. On every exit the script stops the apps and restores the battery state, timestats,
# debug.framebind.renderer and debug.framebind.frame_stats. It never clears the logs or the battery
# statistics. With more than one device attached, ANDROID_SERIAL=<serial> selects the phone.
set -euo pipefail

compare_scripts_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# measure.sh reads its first argument before its source-only return, so it needs a valid one.
MEASURE_SOURCE_ONLY=1 source "$compare_scripts_dir/measure.sh" debug
framebind_dir="$(cd "$compare_scripts_dir/.." && pwd)"

GALLERY_PKG="dev.framebind.gallery"
GALLERY_ACTIVITY=".MainActivity"
TWIN_PKG="dev.framebind.nativetwin"
TWIN_ACTIVITY=".MainActivity"
# Never in the default APPS.
COMPOSE_PKG="dev.framebind.composetwin"
COMPOSE_ACTIVITY=".MainActivity"
# Never in the default APPS.
FLUTTER_PKG="dev.framebind.fluttertwin"
FLUTTER_ACTIVITY=".MainActivity"
# The layer each app's frames are read from. Empty means pick_layer looks it up.
LAYER_OVERRIDE_GALLERY="${GALLERY_LAYER:-}"
LAYER_OVERRIDE_TWIN="${TWIN_LAYER:-}"
LAYER_OVERRIDE_COMPOSE="${COMPOSE_LAYER:-}"
LAYER_OVERRIDE_FLUTTER="${FLUTTER_LAYER:-}"
# The one file the script writes on the phone, removed after each dump and on exit.
UI_DUMP_PATH="/sdcard/fb-compare-dump.xml"
# %s is how `input text` sends a space.
SAMPLE_NAME='abc%sdef'
SAMPLE_EMAIL='sample@example.com'
SAMPLE_PASSWORD='Sample-pass-42'
SAMPLE_NOTE='Sixty%scharacters%sof%sfixed%ssample%stext%styped%sinto%sthe%snote%sok'
# By hint: the Note card's title comes first in both apps' dumps and has the same word.
FIELDS_NAME='hint:Name'
FIELDS_NOTE='hint:Note'
# The ring keeps 127 frames, about 1 s at 120 Hz.
POLL_S=0.5
# A poll of this many rows shows a full ring. Android 17 prints no row for an unused place, where
# older versions print zeros, and shows 122 to 127 rows for a full one.
FULL_RING_ROWS=120
# "Quiet" is no new or pending frame for four polls in a row (2 s), within 60 polls.
QUIET_POLLS=4
QUIET_MAX_POLLS=60

app_pkg() {
  case "$1" in
    gallery) echo "$GALLERY_PKG" ;;
    twin) echo "$TWIN_PKG" ;;
    compose) echo "$COMPOSE_PKG" ;;
    flutter) echo "$FLUTTER_PKG" ;;
    *)
      echo "error: unknown app '$1' (gallery, twin, compose or flutter)" >&2
      return 1
      ;;
  esac
}
app_activity() {
  case "$1" in
    gallery) echo "$GALLERY_ACTIVITY" ;;
    twin) echo "$TWIN_ACTIVITY" ;;
    compose) echo "$COMPOSE_ACTIVITY" ;;
    flutter) echo "$FLUTTER_ACTIVITY" ;;
  esac
}
app_apk() {
  case "$1" in
    gallery) echo "$framebind_dir/android/gallery/build/outputs/apk/$2/gallery-$2.apk" ;;
    twin) echo "$framebind_dir/benchmarks/android-views/app/build/outputs/apk/$2/app-$2.apk" ;;
    compose) echo "$framebind_dir/benchmarks/android-compose/app/build/outputs/apk/$2/app-$2.apk" ;;
    flutter) echo "$framebind_dir/benchmarks/android-flutter/build/app/outputs/flutter-apk/app-arm64-v8a-$2.apk" ;;
  esac
}

# The parsers read their whole input and get captured text from a here-string. A reader that stops
# early would end the writer with SIGPIPE, which pipefail turns into a failure.

# Candidate layers of package $1 in `dumpsys SurfaceFlinger --list`: names that start with
# "<package>/". On Android 16 a line is "RequestedLayerState{<name> parentId=<n>}", on older
# releases the bare name. The window's container and the activity record hold the name behind a
# prefix.
parse_layers() {
  tr -d '\r' | awk -v pkg="$1" '
    {
      n = $0
      sub(/^[ \t]+/, "", n)
      sub(/^RequestedLayerState\{/, "", n)
      sub(/ parentId=.*$/, "", n)
      sub(/\}$/, "", n)
      # Android 17 names the frame layer of a window "VRI-<package>/<activity>#<n>".
      if (index(n, pkg "/") == 1 || index(n, "VRI-" pkg "/") == 1) print n
    }'
}
# The buffer layers of package $1's SurfaceViews, where a Flutter app's frames go:
# "SurfaceView[<package>/<activity>]@0(BLAST)#<n>" on Android 16. The container and the "Background
# for" layer hold no frames.
parse_surface_layers() {
  # The name may begin with a hex token and a space, which is part of it.
  parse_all_layer_names | awk -v pfx="SurfaceView[$1/" '
    { m = $0; sub(/^[0-9a-f]+ /, "", m) }
    index(m, pfx) == 1 && index(m, "(BLAST)#") > 0'
}
# Whether package $1 on the phone is the APK file $2, by the SHA-256 of its base APK.
installed_is() {
  local path want got
  path="$(adb shell pm path "$1" 2>/dev/null | tr -d '\r' | sed -n 's/^package://p' | head -n 1)" || return 1
  [ -n "$path" ] || return 1
  want="$(shasum -a 256 "$2" | cut -d ' ' -f 1)" || return 1
  got="$(adb shell sha256sum "$path" 2>/dev/null | tr -d '\r' | cut -d ' ' -f 1)" || return 1
  [ -n "$got" ] && [ "$got" = "$want" ]
}
# Every layer name of `dumpsys SurfaceFlinger --list`, one a line.
parse_all_layer_names() {
  tr -d '\r' | awk '
    {
      n = $0
      sub(/^[ \t]+/, "", n)
      sub(/^RequestedLayerState\{/, "", n)
      sub(/ parentId=.*$/, "", n)
      sub(/\}$/, "", n)
      print n
    }'
}
# The one layer of package $1 (with $2 "surface", its SurfaceView's). Fails and lists the candidates
# unless there is exactly one.
pick_layer() {
  local found count
  if [ "${2:-}" = surface ]; then found="$(parse_surface_layers "$1")"; else found="$(parse_layers "$1")"; fi
  count="$(grep -c . <<<"$found" || true)"
  if [ "$count" -eq 1 ]; then
    printf '%s\n' "$found"
    return 0
  fi
  echo "error: $count layers found for $1; pass --layer <app>=<name>. Candidates:" >&2
  if [ "$count" -gt 0 ]; then printf '  %s\n' "$found" >&2; fi
  return 1
}

# Centre "x y" of the $2-th node (default the first) whose text, content-desc or hint is label $1,
# from a `uiautomator dump`. "hint:<text>" matches the hint only: an empty field reports its hint as
# its text too, but a heading with the same words has no hint. The $fields are awk's.
# shellcheck disable=SC2016
UI_AWK='
  function attr(line, name,   i, rest, j) {
    i = index(line, " " name "=\"")
    if (i == 0) return ""
    rest = substr(line, i + length(name) + 3)
    j = index(rest, "\"")
    return substr(rest, 1, j - 1)
  }
  BEGIN {
    if (substr(label, 1, 5) == "hint:") { hint_only = 1; label = substr(label, 6) }
    gsub(/&/, "\\&amp;", label); gsub(/</, "\\&lt;", label)
    gsub(/>/, "\\&gt;", label); gsub(/"/, "\\&quot;", label)
  }
  # A list row is named by its title, subtitle and value joined with ", ", so "Row 3" finds "Row 3,
  # Item 3 of 10,000, 09:27" and never "Row 30, ...".
  attr($0, "hint") == label || (!hint_only && (attr($0, "text") == label || attr($0, "content-desc") == label || index(attr($0, "content-desc"), label ", ") == 1)) {
    k++
    if (nth == 0 || k == nth) {
      b = attr($0, "bounds")
      gsub(/\]\[/, ",", b); gsub(/[\[\]]/, "", b)
      split(b, c, ",")
      print int((c[1] + c[3]) / 2), int((c[2] + c[4]) / 2)
    }
  }'
parse_bounds() {
  tr '>' '\n' | awk -v label="$1" -v nth="${2:-1}" "$UI_AWK"
}
# Every node labelled $1, one "x y" per line.
parse_bounds_all() {
  tr '>' '\n' | awk -v label="$1" -v nth=0 "$UI_AWK"
}

# `dumpsys SurfaceFlinger --latency <layer>`: a line with one number is the refresh period in ns,
# each other line is "desired actual ready" in ns. Unused rows are zeros, and a frame not yet
# presented has INT64_MAX as its actual present. The polls also carry `/proc/uptime` before and
# after.
parse_latency_period() {
  tr -d '\r' | awk '!f && NF == 1 && $1 ~ /^[0-9]+$/ { print $1; f = 1 }'
}
# The presented frames.
parse_latency() {
  tr -d '\r' | awk 'NF == 3 && $2 != "0" && length($2) < 19 { print $1, $2, $3 }'
}
# Joins several polls into one sorted "actual period" line per presented frame. The actual present
# identifies a frame, and its period is that of the first poll that saw it presented. Keeps only
# frames after $1 (ns) and within [$2, $3] when given.
join_latency() {
  tr -d '\r' | awk -v after="${1:-}" -v from="${2:-}" -v to="${3:-}" '
    NF == 1 && $1 ~ /^[0-9]+$/ { per = $1; next }
    NF == 3 && $2 != "0" && length($2) < 19 {
      a = $2
      if (after != "" && a + 0 <= after + 0) next
      if (from != "" && a + 0 < from + 0) next
      if (to != "" && a + 0 > to + 0) next
      if (!(a in seen)) seen[a] = per
    }
    END { for (a in seen) print a, seen[a] }' | sort -n
}
# Every refresh period in the polls, smallest first.
latency_periods() {
  tr -d '\r' | awk 'NF == 1 && $1 ~ /^[0-9]+$/ { print $1 }' | sort -n -u
}
# The newest presented frame and the number of pending ones: unchanged while nothing is drawn.
latency_signature() {
  tr -d '\r' | awk '
    NF == 3 && $2 != "0" && length($2) < 19 && $2 + 0 > m + 0 { m = $2 }
    NF == 3 && length($2) >= 19 { p++ }
    END { print (m == "" ? 0 : m), p + 0 }'
}
# Counts the joins where frames may have been lost: a full ring whose oldest frame is newer than the
# previous poll's newest.
latency_suspect() {
  tr -d '\r' | awk -v full="$FULL_RING_ROWS" '
    function close_poll() {
      if (!open) return
      if (prev_n > 0 && n > 0 && zeros == 0 && rows >= full && min + 0 > prev_max + 0) s++
      prev_n = n; prev_max = max
      open = 0
    }
    NF == 1 && $1 ~ /^[0-9]+$/ { close_poll(); open = 1; n = 0; rows = 0; zeros = 0; min = ""; max = ""; next }
    NF == 3 && open {
      rows++
      if ($1 == "0" && $2 == "0") { zeros++; next }
      if ($2 != "0" && length($2) < 19) {
        n++
        if (min == "" || $2 + 0 < min + 0) min = $2
        if (max == "" || $2 + 0 > max + 0) max = $2
      }
    }
    END { close_poll(); print s + 0 }'
}
# Seconds to wait so that the next poll starts POLL_S after this one started, from the poll's first
# and last /proc/uptime lines. POLL_S when they are missing.
poll_sleep() {
  tr -d '\r' | awk -v cad="$POLL_S" '
    NF == 2 && $1 ~ /^[0-9]+\.[0-9]+$/ { n++; if (n == 1) a = $1; b = $1 }
    END {
      if (n < 2) { print cad; exit }
      v = cad - (b - a); if (v < 0) v = 0
      s = sprintf("%.3f", v); sub(/0+$/, "", s); sub(/\.$/, "", s); print s
    }'
}

# Frame statistics of one window from sorted "actual period" lines (join_latency). Arguments:
# 1. the placed inputs, "down:up:kind" tokens in ns on SurfaceFlinger's clock; kind is move, hold,
#    tap, key or text; "down:up" is a move when up > down, else a tap
# 2. the number of bursts the input declares (0: none declared)
# 3. whether the input clock is known (default: when inputs are given)
# 4. the number of inputs that could not be placed; each may explain one gap over G
# 5. the number of holds among all inputs (default: the hold tokens); each adds one rest to the
#    bursts declared when gaps_unexplained is counted
# 6. a file for the frame rows, 7. the phase words of the bursts, "a b" alternating
#
# Each interval d from frame a to frame b is judged against the refresh period p of b. L = T = 60 ms
# cover the clock's uncertainty.
# - d <= 1.5 p: in a burst.
# - Over 1.5 p with a DOWN in (a + L, b + T], or the UP of an input that does not move: a rest,
#   which ends the burst. A DOWN right after frame a is no rest, so a late frame after a touch stays
#   a miss. A freeze during a hold cannot be told from a rest.
# - Inside a hold's span [DOWN - T, UP + T]: hold timed, since the app's own timers draw then. Left
#   out of avg, p99 and max.
# - Two refreshes long (d <= 2.5 p) inside a move's span [DOWN - T, UP + 40 ms + T]: input paced,
#   since a drag draws one frame per MOVE event. Left out of avg, p99 and max.
# - Over G = 250 ms otherwise: a stall, which ends the burst and counts as a missed refresh. It is a
#   rest when an unplaced input is left to explain it, or when the input clock is unknown.
# - Over 1.5 p otherwise: a missed refresh. It stays in avg, p99 and max.
#
# missed_vsyncs adds round(d / p) - 1 for each missed refresh and stall. slow_at_burst_start counts
# the missed refreshes in the first 8 intervals after a rest of 1 s or more, where the panel may
# still be at its resting rate. gaps_unexplained is the difference between the rests seen and
# expected, either way. input_clock is 1 when the clock is known and every input was placed.
#
# The frame rows are burst (from 1), phase, frame (its number in the burst), present_ns, interval_ns
# (NA for a burst's first frame), period_ns (NA when none was read, and then judged as 16666667),
# long (a missed refresh or a stall) and slow_start (counted in slow_at_burst_start). An extra or a
# merged rest shifts the phases of every later burst.
present_stats() {
  local clock="${3:-}"
  if [ -z "$clock" ]; then
    if [ -n "$1" ]; then clock=1; else clock=0; fi
  fi
  awk -v ins="$1" -v declared="${2:-0}" -v clock="$clock" -v unplaced="${4:-0}" -v holds="${5:-}" -v ff="${6:-}" -v labels="${7:-}" -v G=250000000 -v L=60000000 -v T=60000000 '
    function in_gap(x, a, b) { return x > a + L && x <= b + T }
    function rest_input(a, b,   i) {
      for (i = 1; i <= nin; i++) {
        if (in_gap(dn[i], a, b)) return 1
        if (kd[i] != "move" && in_gap(up[i], a, b)) return 1
      }
      return 0
    }
    function paced(a, b,   i) { for (i = 1; i <= nin; i++) if (kd[i] == "move" && a >= dn[i] - T && b <= up[i] + 40000000 + T) return 1; return 0 }
    function in_hold(a, b,   i) { for (i = 1; i <= nin; i++) if (kd[i] == "hold" && a >= dn[i] - T && b <= up[i] + T) return 1; return 0 }
    function close_burst() { blist = blist (blist == "" ? "" : ",") bsize; bsize = 1; pos = 0 }
    function ms(x) { return sprintf("%.2f", x / 1e6) }
    function write_rows(   i, bn, idx, iv, lg) {
      for (i = 1; i <= n; i++) {
        if (i == 1 || fk[i] == "rest") { bn++; idx = 1; iv = "NA"; lg = 0 }
        else { idx++; iv = sprintf("%.0f", t[i] - t[i - 1]); lg = (fk[i] == "miss" || fk[i] == "stall") ? 1 : 0 }
        printf "%d\t%s\t%d\t%.0f\t%s\t%s\t%d\t%d\n", bn, (nlab > 0 ? lab[(bn - 1) % nlab + 1] : "-"), idx, t[i], iv, (P[i] > 0 ? P[i] : "NA"), lg, sl[i] + 0 > ff
      }
      close(ff)
    }
    BEGIN {
      if (ff != "") {
        nlab = split(labels, lab, " ")
        printf "burst\tphase\tframe\tpresent_ns\tinterval_ns\tperiod_ns\tlong\tslow_start\n" > ff
      }
      k = split(ins, f, " ")
      for (i = 1; i <= k; i++) {
        c = split(f[i], g, ":")
        if (c < 2) continue
        nin++; dn[nin] = g[1] + 0; up[nin] = g[2] + 0
        kd[nin] = (c >= 3 && g[3] != "") ? g[3] : (up[nin] > dn[nin] ? "move" : "tap")
        if (kd[nin] == "hold") nhold++
      }
      left = unplaced + 0
    }
    NF >= 1 { n++; t[n] = $1 + 0; P[n] = $2 + 0 }
    END {
      bsize = (n > 0) ? 1 : 0
      long_rest = 1
      for (i = 2; i <= n; i++) {
        d = t[i] - t[i - 1]; p = P[i]; if (p <= 0) p = 16666667
        kind = "in"
        if (2 * d > 3 * p) {
          r2 = int(d / p + 0.5)
          if (clock && rest_input(t[i - 1], t[i])) kind = "rest"
          else if (clock && in_hold(t[i - 1], t[i])) kind = "hold"
          else if (clock && r2 == 2 && 2 * d <= 5 * p && paced(t[i - 1], t[i])) kind = "paced"
          else if (!clock && d > G) kind = "rest"
          else if (d > G && left > 0) { kind = "rest"; left--; fallback++ }
          else if (d > G) kind = "stall"
          else kind = "miss"
        }
        fk[i] = kind
        if (kind == "rest") {
          close_burst(); rest++; rt += d
          if (d > rmax) rmax = d
          if (rmin == "" || d < rmin) rmin = d
          long_rest = (d >= 1000000000)
          continue
        }
        if (kind == "stall") {
          close_burst(); stalls++; missed++; mv += int(d / p + 0.5) - 1; long_rest = 0
          continue
        }
        # While the finger is held the timers of the app draw (the press, the long-press).
        if (kind == "hold") { bsize++; pos++; held++; continue }
        bsize++; pos++; motion += d; nb_++; bv[nb_] = d
        if (kind == "paced") { paced_n++; continue }
        nv++; v[nv] = d; s += d
        if (kind == "miss") {
          missed++; mv += int(d / p + 0.5) - 1
          if (long_rest && pos <= 8) { slow++; sl[i] = 1 }
        }
      }
      if (n > 0) blist = blist (blist == "" ? "" : ",") bsize
      for (i = 2; i <= nv; i++) { x = v[i]; for (j = i - 1; j >= 1 && v[j] > x; j--) v[j + 1] = v[j]; v[j + 1] = x }
      for (i = 2; i <= nb_; i++) { x = bv[i]; for (j = i - 1; j >= 1 && bv[j] > x; j--) bv[j + 1] = bv[j]; bv[j + 1] = x }
      avg = "NA"; p99 = "NA"; mx = "NA"; med = "NA"; hz = "NA"
      if (nv > 0) { avg = ms(s / nv); p99 = ms(v[int((nv * 99 + 99) / 100)]); mx = ms(v[nv]) }
      # The render rate: the median of every interval inside a burst, input-paced ones too.
      if (nb_ > 0) {
        m = (nb_ % 2) ? bv[(nb_ + 1) / 2] : (bv[nb_ / 2] + bv[nb_ / 2 + 1]) / 2
        med = sprintf("%.3f", m / 1e6); hz = sprintf("%.1f", 1e9 / m)
      }
      # Rests expected: one fewer than the bursts declared, plus one per hold, which rests at its
      # DOWN and again at its UP.
      gu = "NA"
      nh = (holds != "") ? holds + 0 : nhold
      if (declared > 0) { gu = rest - (declared - 1 + nh); if (gu < 0) gu = -gu }
      if (clock && fallback > 0 && gu == "NA") gu = fallback
      full = (clock && unplaced + 0 == 0) ? 1 : 0
      printf "frames=%d intervals=%d avg_ms=%s p99_ms=%s max_ms=%s missed=%d missed_vsyncs=%d stalls=%d slow_at_burst_start=%d", n, nv, avg, p99, mx, missed, mv, stalls, slow
      printf " rest_gaps=%d rest_ms_total=%s rest_ms_min=%s rest_ms_max=%s input_paced=%d hold_timed=%d", rest, ms(rt), (rmin == "" ? "NA" : ms(rmin)), (rest ? ms(rmax) : "NA"), paced_n, held
      printf " bursts=%d burst_frames=%s motion_ms=%s median_ms=%s render_hz=%s gaps_unexplained=%s input_clock=%d\n", (n > 0 ? rest + stalls + 1 : 0), (blist == "" ? "NA" : blist), ms(motion), med, hz, gu, full
      if (ff != "") write_rows()
    }'
}
# One line from the frame rows file $1, for each phase word of $2..: "<phase>_bursts=N
# <phase>_first_interval_p50_ms=X <phase>_first_interval_p90_ms=X <phase>_long_intervals=N
# <phase>_slow_at_burst_start=N".
# The first interval of a burst lies between its first two frames. The percentiles are nearest-rank,
# NA when no burst has two frames.
burst_summary() {
  local file="$1"
  shift
  awk -F '\t' -v phases="$*" '
    function ms(x) { return sprintf("%.2f", x / 1e6) }
    function nearest(ph, pc,   i, j, x, r) {
      if (nfirst[ph] == 0) return "NA"
      for (i = 2; i <= nfirst[ph]; i++) { x = first[ph, i]; for (j = i - 1; j >= 1 && first[ph, j] > x; j--) first[ph, j + 1] = first[ph, j]; first[ph, j + 1] = x }
      r = int((nfirst[ph] * pc + 99) / 100)
      return ms(first[ph, r])
    }
    NR > 1 {
      ph = $2
      if ($3 == 1) bursts[ph]++
      if ($3 == 2 && $5 != "NA") { nfirst[ph]++; first[ph, nfirst[ph]] = $5 + 0 }
      if ($7 == 1) longs[ph]++
      if ($8 == 1) slows[ph]++
    }
    END {
      np = split(phases, ph_list, " ")
      for (k = 1; k <= np; k++) {
        ph = ph_list[k]
        printf "%s%s_bursts=%d %s_first_interval_p50_ms=%s %s_first_interval_p90_ms=%s %s_long_intervals=%d %s_slow_at_burst_start=%d", (k > 1 ? " " : ""), ph, bursts[ph] + 0, ph, nearest(ph, 50), ph, nearest(ph, 90), ph, longs[ph] + 0, ph, slows[ph] + 0
      }
      printf "\n"
    }' "$file"
}
# The value of key $1 in a "k=v k=v" line on stdin.
kv() {
  awk -v k="$1" '{ for (i = 1; i <= NF; i++) if (index($i, k "=") == 1) v = substr($i, length(k) + 2) } END { print v }'
}

# SurfaceFlinger stamps frames with CLOCK_MONOTONIC, while /proc/uptime is BOOTTIME. `dumpsys
# meminfo <pid>` prints both first, "Uptime: <monotonic ms> Realtime: <boottime ms>", which gives
# the offset in ms. It changes only when the phone sleeps.
parse_clock_offset() {
  tr -d '\r' | awk '!f && $1 == "Uptime:" && $3 == "Realtime:" { print $4 - $2; f = 1 }'
}
# The first /proc/uptime line on stdin, on SurfaceFlinger's clock, in ns (offset $1 in ms).
uptime_ns() {
  tr -d '\r' | awk -v off="$1" '!f && NF == 2 && $1 ~ /^[0-9]+\.[0-9]+$/ { printf "%.0f\n", ($1 * 1000 - off) * 1e6; f = 1 }'
}
# The last /proc/uptime line, as above.
uptime_ns_last() {
  tr -d '\r' | awk -v off="$1" 'NF == 2 && $1 ~ /^[0-9]+\.[0-9]+$/ { u = $1 } END { if (u != "") printf "%.0f\n", (u * 1000 - off) * 1e6 }'
}
# The first frame in one --latency poll presented at or after $1 (ns on SurfaceFlinger's clock):
# "first=<ns or NA> oldest=<ns or NA> rolled=<0|1> frames=<n>". rolled is 1 when the ring is full
# and its oldest frame is at or after $1, so that "first" may not be the first.
first_frame_after() {
  tr -d '\r' | awk -v from="$1" '
    NF == 3 && $1 == "0" && $2 == "0" { zeros++; next }
    NF == 3 && $2 != "0" && length($2) < 19 {
      n++; a = $2 + 0
      if (oldest == "" || a < oldest) oldest = a
      if (a >= from + 0 && (first == "" || a < first)) first = a
    }
    END {
      printf "first=%s oldest=%s rolled=%d frames=%d\n", (first == "" ? "NA" : sprintf("%.0f", first)), (oldest == "" ? "NA" : sprintf("%.0f", oldest)), (n > 0 && zeros == 0 && oldest >= from + 0) ? 1 : 0, n
    }'
}
# The milliseconds, one decimal, from $2 to $1 (ns on one clock).
return_ms() {
  awk -v a="$1" -v b="$2" 'BEGIN { printf "%.1f\n", (a - b) / 1e6 }'
}
# Turns input records into "down up kind err_ms" lines in ns on SurfaceFlinger's clock, or "NA kind"
# for one that cannot be placed. A record is "### input [<n>] [<kind> <ms>]", /proc/uptime, the
# input, /proc/uptime, the RecentQueue blocks of `dumpsys input` (for gestures and keys),
# /proc/uptime. A recorded file can have a "cmd=input ..." comment line instead of kind and
# duration. A record with neither is an error.
# - Gestures and keys: the first RecentQueue block is the dispatcher's. An event's time is the
#   dump's time minus its age, and the dump lies between the second and last uptime lines, which
#   gives err_ms. The queue keeps 10 events, so a long gesture loses its DOWN: then DOWN = UP -
#   duration.
# - Typed text would overflow the queue. The input spans the uptime lines around the command, and
#   that span is its uncertainty.
parse_input_times() {
  tr -d '\r' | awk -v off="$1" '
    function out_na() { print "NA", (kind == "" ? "unknown" : kind) }
    function flush(   i, dump, start, tm, dmin, umax, err) {
      if (!rec) return
      rec = 0
      if (kind == "") { print "error: an input record without a kind; it is not placed" > "/dev/stderr"; out_na(); return }
      if (kind == "text") {
        if (nu < 2) { out_na(); return }
        printf "%.0f %.0f text %.0f\n", (u[1] * 1000 - off) * 1e6, (u[2] * 1000 - off) * 1e6, (u[2] - u[1]) * 1000
        return
      }
      if (nu < 3) { out_na(); return }
      dump = (u[2] + u[nu]) / 2 * 1000; start = u[1] * 1000 - 20
      err = (u[nu] - u[2]) / 2 * 1000 + 10
      dmin = ""; umax = ""
      for (i = 1; i <= ne; i++) {
        if (kind == "key" && ev[i] != "K") continue
        if (kind != "key" && kind != "" && ev[i] != "M") continue
        tm = dump - age[i]
        if (tm < start) continue
        if (act[i] == "D" && (dmin == "" || tm < dmin)) dmin = tm
        if (act[i] == "U" && (umax == "" || tm > umax)) umax = tm
      }
      if (dmin == "" && umax != "") dmin = umax - dur
      if (dmin == "") { out_na(); return }
      if (umax == "" || umax < dmin) umax = dmin + dur
      printf "%.0f %.0f %s %.0f\n", (dmin - off) * 1e6, (umax - off) * 1e6, (kind == "" ? "tap" : kind), err
    }
    /^### input/ {
      flush(); rec = 1; nu = 0; blk = 0; ne = 0; kind = ""; dur = 0
      n = split($0, h, " ")
      if (n >= 4 && h[n - 1] ~ /^(move|hold|tap|key|text)$/) { kind = h[n - 1]; dur = h[n] + 0 }
      next
    }
    /^### / { flush(); next }
    !rec { next }
    kind == "" && /cmd=input / {
      c = $0; sub(/.*cmd=input /, "", c); split(c, w, " ")
      if (w[1] == "tap") kind = "tap"
      else if (w[1] == "swipe") { dur = w[6] + 0; kind = (w[2] == w[4] && w[3] == w[5]) ? "hold" : "move" }
      else if (w[1] == "keyevent") kind = "key"
      else if (w[1] == "text") kind = "text"
      next
    }
    NF == 2 && $1 ~ /^[0-9]+\.[0-9]+$/ && $2 ~ /^[0-9.]+$/ { nu++; u[nu] = $1; next }
    /RecentQueue:/ { blk++; next }
    blk == 1 && /Event\(action=(DOWN|UP)\)/ {
      ne++; act[ne] = ($0 ~ /action=DOWN/) ? "D" : "U"
      ev[ne] = ($0 ~ /KeyEvent/) ? "K" : "M"
      a = $0; sub(/.*age=/, "", a); sub(/ms.*/, "", a); age[ne] = a + 0
    }
    END { flush() }'
}

# Sums every record of layer $1 in `--timestats -dump` (there is one per display and render rate):
# total and dropped frames, the records and their rates, the last average rate and SetFrameRate
# vote, the present2present histogram's non-empty buckets (ms:count) and its p99 bucket. Empty
# without a record. The global block at the top belongs to no layer.
parse_timestats() {
  tr -d '\r' | awk -v layer="$1" '
    /^displayRefreshRate = / { dr = $3 }
    /^renderRate = / { rr = $3 }
    /^layerName = / {
      inrec = (substr($0, 13) == layer)
      if (inrec) {
        found = 1; nrec++; r = dr "/" rr
        if (!(r in rs)) { rs[r] = 1; rates = rates (rates == "" ? "" : ",") r }
      }
      next
    }
    !inrec { next }
    /^totalFrames = / { total += $3 }
    /^droppedFrames = / { dropped += $3 }
    /^averageFPS = / { fps = $3 }
    /^frameRate = / { vote = $3 }
    grab {
      for (i = 1; i <= NF; i++) {
        split($i, kvp, "=")
        b = kvp[1]; sub(/ms$/, "", b)
        if (!(b in bc)) { nb++; bm[nb] = b; bc[b] = 0 }
        bc[b] += kvp[2]
      }
      grab = 0
    }
    /^present2present histogram/ { grab = 1 }
    END {
      if (!found) exit
      hist = ""; cnt = 0
      for (i = 1; i <= nb; i++) if (bc[bm[i]] > 0) { hist = hist (hist == "" ? "" : ",") bm[i] ":" bc[bm[i]]; cnt += bc[bm[i]] }
      p99 = "NA"
      if (cnt > 0) {
        r = int((cnt * 99 + 99) / 100); c = 0
        for (i = 1; i <= nb; i++) { c += bc[bm[i]]; if (c >= r) { p99 = bm[i]; break } }
      }
      printf "total=%d dropped=%d records=%d rates=%s average_fps=%s vote_hz=%s hist=%s p99_ms=%s\n", total, dropped, nrec, rates, (fps == "" ? "NA" : fps), (vote == "" ? "NA" : vote), hist, p99
    }'
}
# 1 when the frames joined from the polls ($1) and timestats' total ($2) differ by more than 3
# frames or 2%, else 0. NA without a total.
frames_mismatch() {
  awk -v f="$1" -v t="$2" 'BEGIN {
    if (t == "" || f == "") { print "NA"; exit }
    d = f - t; if (d < 0) d = -d; lim = 0.02 * f; if (lim < 3) lim = 3
    print (d > lim) ? 1 : 0 }'
}
# The frame rate layer $1 requests, from `dumpsys SurfaceFlinger`: "<Hz> <compatibility> <category>"
# or "none".
parse_layer_vote() {
  tr -d '\r' | awk -v layer="$1" '
    !f {
      i = index($0, " " layer " requestedFrameRate: {")
      if (i > 0) {
        rest = substr($0, i + length(layer) + 23)
        split(rest, v, " ")
        c = v[3]; sub(/^.*::/, "", c)
        g = v[4]; sub(/^.*::/, "", g); sub(/\}.*$/, "", g)
        print v[1], c, g
        f = 1
      }
    }
    END { if (!f) print "none" }'
}
# The panel's active refresh rate (Hz) from `dumpsys SurfaceFlinger`.
parse_active_hz() {
  tr -d '\r' | awk '!f && /activeMode=\{/ { i = index($0, "vsyncRate="); if (i > 0) { split(substr($0, i + 10), v, " "); print v[1]; f = 1 } }'
}

# utime + stime in ticks (fields 14 and 15) from `cat /proc/uptime /proc/<pid>/stat`. The command
# name in field 2 may hold spaces and parentheses, so fields count from its last ")".
parse_ticks() {
  tr -d '\r' | awk '!f && /\) / { line = $0; sub(/.*\) /, "", line); split(line, a, " "); print a[12] + a[13]; f = 1 }'
}
# The same output's first line: seconds since boot, in hundredths.
parse_uptime_cs() {
  tr -d '\r' | awk 'NR == 1 { printf "%.0f\n", $1 * 100 }'
}
# "TotalTime WaitTime" in ms from `am start -W`, empty when either is missing.
parse_am_start() {
  tr -d '\r' | awk '/^TotalTime:/ { t = $2 } /^WaitTime:/ { w = $2 } END { if (t != "" && w != "") print t, w }'
}
# The LaunchState word of `am start -W` (COLD, WARM, HOT), or nothing.
parse_launch_state() {
  tr -d '\r' | awk '/^LaunchState:/ { s = $2 } END { print s }'
}
# The thermal status in `dumpsys thermalservice` (0 = none).
parse_thermal() {
  tr -d '\r' | awk '!f && /^Thermal Status:/ { print $3; f = 1 }'
}
# The compile status of package $1 in `dumpsys package dexopt` (its first ABI line).
parse_compile_filter() {
  tr -d '\r' | awk -v p="[$1]" '
    { l = $0; sub(/^[ \t]+/, "", l) }
    l == p { inpkg = 1; next }
    l ~ /^\[/ { inpkg = 0 }
    inpkg && !f {
      i = index(l, "[status=")
      if (i > 0) { s = substr(l, i + 8); print substr(s, 1, index(s, "]") - 1); f = 1 }
    }'
}
# "<total mAh> <cpu mAh>" of UID $1 (as u0a539) from `dumpsys batterystats --charged <pkg>`. On
# Android 16 the CPU share is the "cpu=" that starts the line after the UID's; NA when it is not
# there.
parse_battery_mah() {
  tr -d '\r' | awk -v uid="$1" '
    want { want = 0; l = $0; sub(/^[ \t]+/, "", l); if (index(l, "cpu=") == 1) { split(substr(l, 5), v, " "); cpu = v[1] } }
    !f && $1 == "UID" && $2 == uid ":" { tot = $3; f = 1; want = 1; cpu = "NA" }
    END { if (f) print tot, cpu }'
}
# The app's user id as batterystats names it (10539 -> u0a539), from appId= (Android 16) or userId=
# (older) in `dumpsys package <pkg>`.
parse_uid() {
  tr -d '\r' | awk '!f && match($0, /(appId|userId)=[0-9]+/) {
    s = substr($0, RSTART, RLENGTH); sub(/.*=/, "", s); n = s + 0
    if (n >= 10000) print "u0a" (n - 10000); else print n
    f = 1 }'
}
parse_version_name() {
  tr -d '\r' | awk '!f && match($0, /versionName=[^ ]+/) { print substr($0, RSTART + 12, RLENGTH - 12); f = 1 }'
}
# "level=<n> powered=<ac|usb|wireless|none>" from `dumpsys battery`.
parse_battery_state() {
  tr -d '\r' | awk '
    /AC powered: true/ { p = p (p == "" ? "" : "+") "ac" }
    /USB powered: true/ { p = p (p == "" ? "" : "+") "usb" }
    /Wireless powered: true/ { p = p (p == "" ? "" : "+") "wireless" }
    !l && /^ *level:/ { l = $2 }
    END { print "level=" l, "powered=" (p == "" ? "none" : p) }'
}
# Touch exploration and the number of bound services in `dumpsys accessibility`.
parse_a11y() {
  tr -d '\r' | awk '
    !t && match($0, /touchExplorationEnabled=[a-z]+/) { t = substr($0, RSTART + 24, RLENGTH - 24) }
    !b && /Bound services:/ { line = $0; b = 1; n = gsub(/Service\[/, "", line) }
    END { print "touch=" t, "bound=" n + 0 }'
}
# The Pss of App Summary row $1 ("Java Heap") in KB from `dumpsys meminfo <pkg>`, or nothing.
parse_meminfo_row() {
  tr -d '\r' | awk -v row="$1" '
    { l = $0; sub(/^ +/, "", l) }
    !f && index(l, row ":") == 1 { split(substr(l, length(row) + 2), a, " "); if (a[1] ~ /^[0-9]+$/) { print a[1]; f = 1 } }'
}
# The Pss Total of table row $1 ("EGL mtrack") in KB. Nothing when it is missing, since a 0 would be
# judged.
meminfo_table_kb() {
  tr -d '\r' | awk -v row="$1" '
    { l = $0; sub(/^ +/, "", l) }
    !f && index(l, row " ") == 1 { split(substr(l, length(row) + 1), a, " "); if (a[1] ~ /^[0-9]+$/) { print a[1]; f = 1 } }'
}
# Whether `dumpsys meminfo <pkg>` found the process. It exits 0 either way.
meminfo_has_process() {
  tr -d '\r' | awk '/^ *TOTAL( PSS:)? +[0-9]/ { f = 1 } END { exit !f }'
}
# The APK's size for ABI $2 from `unzip -lv`, given its bytes $1: the file minus the entries of
# other ABIs, and within it the native library (compressed and not), the dex files and the
# resources.
apk_one_abi_bytes() {
  tr -d '\r' | awk -v bytes="$1" -v abi="$2" '
    NF >= 8 && $1 ~ /^[0-9]+$/ && $3 ~ /^[0-9]+$/ {
      name = $8
      if (name ~ /^lib\//) {
        if (index(name, "lib/" abi "/") == 1) { lib += $3; libu += $1 } else other += $3
      } else if (name ~ /\.dex$/) dex += $3
      else if (name == "resources.arsc" || name ~ /^res\//) res += $3
    }
    END { printf "total=%d lib=%d lib_uncompressed=%d dex=%d res=%d\n", bytes - other, lib, libu, dex, res }'
}
# The gallery's frames= lines: their number, the smallest frames= (120 when every line covers a full
# window), the median ui_avg_us and render_avg_us, the highest ui_p99_us and render_p99_us.
parse_host_stats() {
  tr -d '\r' | awk '
    function val(k,   i, s) { i = index($0, " " k "="); if (i == 0) return ""; s = substr($0, i + length(k) + 2); sub(/ .*$/, "", s); return s + 0 }
    function median(a, n,   i, j, t) {
      for (i = 2; i <= n; i++) { t = a[i]; for (j = i - 1; j >= 1 && a[j] > t; j--) a[j + 1] = a[j]; a[j + 1] = t }
      return (n % 2) ? a[(n + 1) / 2] : (a[n / 2] + a[n / 2 + 1]) / 2
    }
    / frames=[0-9]/ {
      n++; ua[n] = val("ui_avg_us"); ra[n] = val("render_avg_us")
      fr = val("frames"); if (n == 1 || fr < fmin) fmin = fr
      u = val("ui_p99_us"); r = val("render_p99_us")
      if (n == 1 || u > up) up = u
      if (n == 1 || r > rp) rp = r
    }
    END {
      if (n == 0) { print "lines=0"; exit }
      printf "lines=%d frames_min=%d ui_avg_us=%d ui_p99_us=%d render_avg_us=%d render_p99_us=%d\n", n, fmin, median(ua, n), up, median(ra, n), rp
    }'
}
# The `images=<decodes> decode_p50_us=<n> decode_p95_us=<n> bytes_held=<n> evictions=<n>` log lines:
# their number, the last line's counts since the app started and percentiles of the last 64 decodes,
# and the largest bytes_held. The lab's `retention images=` lines do not count.
parse_images_stats() {
  tr -d '\r' | awk '
    function val(k,   i, s) { i = index($0, " " k "="); if (i == 0) return ""; s = substr($0, i + length(k) + 2); sub(/ .*$/, "", s); return s + 0 }
    /(^|: )images=[0-9]/ {
      n++
      s = $0; sub(/^.*images=/, "", s); sub(/ .*$/, "", s); decodes = s + 0
      p50 = val("decode_p50_us"); p95 = val("decode_p95_us"); evictions = val("evictions")
      held = val("bytes_held"); if (n == 1 || held > held_max) held_max = held
    }
    END {
      if (n == 0) exit
      printf "lines=%d decodes=%d decode_p50_us=%d decode_p95_us=%d bytes_held_max=%d evictions=%d\n", n, decodes, p50, p95, held_max, evictions
    }'
}
# The first 50th, 90th and 99th percentiles of HWUI's frames in ms, from `dumpsys gfxinfo <pkg>`.
parse_gfxinfo() {
  tr -d '\r' | awk '
    !a && /^50th percentile:/ { a = $3 } !b && /^90th percentile:/ { b = $3 } !c && /^99th percentile:/ { c = $3 }
    END { if (a != "") { sub(/ms$/, "", a); sub(/ms$/, "", b); sub(/ms$/, "", c); print "p50=" a, "p90=" b, "p99=" c } }'
}
# HWUI's GPU time per frame from the same dump, lines "<N>th gpu percentile: <M>ms", as "gpu_p50=..
# gpu_p90=.. gpu_p99=..". Nothing when the dump has none.
parse_gfxinfo_gpu() {
  tr -d '\r' | awk '
    { sub(/^[ \t]+/, "") }
    !a && /^50th gpu percentile:/ { a = $4 } !b && /^90th gpu percentile:/ { b = $4 } !c && /^99th gpu percentile:/ { c = $4 }
    END {
      if (a == "" && b == "" && c == "") exit
      sub(/ms$/, "", a); sub(/ms$/, "", b); sub(/ms$/, "", c)
      print "gpu_p50=" a, "gpu_p90=" b, "gpu_p99=" c
    }'
}
# The GPU time in the gallery's `report ... gpu_ns=..` log lines: the number of samples and the
# nearest-rank 50th, 90th and 99th percentile in ms. Each line is one frame a second, so the samples
# are sparse, and p99 (under 20 samples p90 too) is the largest.
parse_report_gpu() {
  tr -d '\r' | awk '
    function ms(x,   s) { s = sprintf("%.3f", x / 1e6); sub(/0+$/, "", s); sub(/\.$/, "", s); return s }
    function rank(p) { return int((n * p + 99) / 100) }
    / report ui_ns=/ {
      i = index($0, " gpu_ns=")
      if (i == 0) next
      s = substr($0, i + 8); sub(/ .*$/, "", s)
      if (s !~ /^[0-9]+$/) next
      n++; v[n] = s + 0
    }
    END {
      if (n == 0) { print "samples=0"; exit }
      for (i = 2; i <= n; i++) { t = v[i]; for (j = i - 1; j >= 1 && v[j] > t; j--) v[j + 1] = v[j]; v[j + 1] = t }
      printf "samples=%d gpu_p50=%s gpu_p90=%s gpu_p99=%s\n", n, ms(v[rank(50)]), ms(v[rank(90)]), ms(v[rank(99)])
    }'
}
# The same on a page with glass: `gpu_ns` plus `glass_gpu_ns`, and the glass pass alone. Only lines
# that hold both count, since a sum with one missing would read too low.
parse_report_glass_gpu() {
  tr -d '\r' | awk '
    function ms(x,   s) { s = sprintf("%.3f", x / 1e6); sub(/0+$/, "", s); sub(/\.$/, "", s); return s }
    function rank(p) { return int((n * p + 99) / 100) }
    function field(k,   i, s) { i = index($0, " " k "="); if (i == 0) return ""; s = substr($0, i + length(k) + 2); sub(/ .*$/, "", s); return s }
    function sort(a,   i, j, t) { for (i = 2; i <= n; i++) { t = a[i]; for (j = i - 1; j >= 1 && a[j] > t; j--) a[j + 1] = a[j]; a[j + 1] = t } }
    / report ui_ns=/ {
      g = field("gpu_ns"); q = field("glass_gpu_ns")
      if (g !~ /^[0-9]+$/ || q !~ /^[0-9]+$/) next
      n++; all[n] = g + q; glass[n] = q + 0
    }
    END {
      if (n == 0) { print "samples=0"; exit }
      sort(all); sort(glass)
      printf "samples=%d gpu_p50=%s gpu_p90=%s gpu_p99=%s", n, ms(all[rank(50)]), ms(all[rank(90)]), ms(all[rank(99)])
      printf " glass_gpu_p50=%s glass_gpu_p90=%s glass_gpu_p99=%s\n", ms(glass[rank(50)]), ms(glass[rank(90)]), ms(glass[rank(99)])
    }'
}
# Fails when the gallery's log on stdin has a glass warning: glass was then drawn as its solid
# fallback.
glass_is_live() {
  ! grep -q 'warning=Glass' <<<"$(tr -d '\r')"
}
# The size and density in use, from `wm size` ($1) and `wm density` ($2), and whether both are the
# panel's own.
display_state() {
  printf '%s\n%s\n' "$1" "$2" | tr -d '\r' | awk '
    /^Physical size:/ { ps = $3 } /^Override size:/ { os = $3 }
    /^Physical density:/ { pd = $3 } /^Override density:/ { od = $3 }
    END { printf "size=%s density=%s default=%s\n", (os != "" ? os : ps), (od != "" ? od : pd), (os == "" && od == "" ? "yes" : "no") }'
}
# Before the run: 1 when `--timestats -dump` shows that timestats was never enabled since boot, else
# 0. With data in it the dump cannot tell on from off.
timestats_off() {
  tr -d '\r' | awk '/^statsStart = / && $3 != "0" { f = 1 } END { print f ? 0 : 1 }'
}

# The floors, the measures without a verdict, the verdict and the number format.
RULES_AWK='
  function base(m) { sub(/^w2_/, "", m); return m }
  function floor_of(m) {
    m = base(m)
    if (m ~ /_kb$/) return 1024
    if (m ~ /^gpu.*bytes$/) return 1048576
    if (m == "present_avg_ms" || m == "present_p99_ms") return 0.1
    if (m == "missed_refreshes" || m == "missed_vsyncs" || m == "stalls") return 1
    if (m == "cpu_ticks") return 2
    if (m ~ /^startup_.*_ms$/) return 5
    if (m == "return_first_frame_ms") return 10
    if (m ~ /^return_.*_ms$/) return 5
    if (m ~ /^battery.*_mah$/) return 0.02
    if (m ~ /^size_.*bytes$/) return 1024
    return 0
  }
  # Recorded beside the verdicts and not judged. The heaps are among them, because the gallery works
  # in its native heap and a twin in its Java heap; total PSS, graphics and GPU memory are judged.
  function info(m) {
    m = base(m)
    return m ~ /^(frames|intervals|bursts|present_max_ms|period_min_ns|period_max_ns|cpu_tick_ms|window_cs|frames_suspect|frames_mismatch|layer_vote|thermal_after|rest_gaps|rest_ms_total|rest_ms_max|input_paced|gaps_unexplained|input_clock|motion_ms|render_hz|slow_at_burst_start|java_heap_kb|native_heap_kb|gpu_samples|invalid|self_paced|fling_window|input_clock_err_ms|input_text_err_ms|hold_timed|return_command_ms)$/ || m ~ /^glass_gpu_/ || m ~ /^(ts_|ui_|render_|host_|gfx_)/ || m ~ /^https_.*_(requests|body_bytes|min_us|max_us)$/
  }
  # Rows of the frame source, left out of a run whose timestats total disagrees.
  function frame_row(m) {
    m = base(m)
    return m ~ /^(frames|intervals|bursts|present_|missed_|stalls|rest_|input_paced|motion_ms|render_hz|slow_at_burst_start|cpu_ms_per_frame)/
  }
  function verdict_of(nm, ns, fm, fs, fl,   d, tol, ad, eps) {
    d = fm - nm
    tol = ns; if (fs > tol) tol = fs; if (fl > tol) tol = fl
    ad = d < 0 ? -d : d
    eps = 1e-9 * (tol > 1 ? tol : 1)
    if (ad <= tol + eps) return "level"
    return d < 0 ? "ahead" : "behind"
  }
  function fmt(v,   s) {
    if (v == int(v)) return sprintf("%d", v)
    s = sprintf("%.3f", v); sub(/0+$/, "", s); return s
  }'
floor_for() {
  awk -v m="$1" "$RULES_AWK"' BEGIN { print floor_of(m) }'
}
# verdict <native median> <native spread> <Framebind median> <Framebind spread> <floor>. Lower is
# better for every judged measure: "level" when the medians differ by at most the larger spread or
# the floor, else "ahead" (Framebind lower) or "behind".
verdict() {
  awk -v nm="$1" -v ns="$2" -v fm="$3" -v fs="$4" -v fl="$5" "$RULES_AWK"' BEGIN { print verdict_of(nm, ns, fm, fs, fl) }'
}
# Numbers on stdin to "<median> <range>".
median_range() {
  awk 'NF { print $1 }' | sort -n | awk "$RULES_AWK"'
    { a[NR] = $1 }
    END { m = (NR % 2) ? a[(NR + 1) / 2] : (a[NR / 2] + a[NR / 2 + 1]) / 2; print fmt(m), fmt(a[NR] - a[1]) }'
}
# Turns raw rows into one Markdown table per scenario, variant and invocation, with medians,
# spreads, run counts and the verdict.
# - Runs pair up by run number. A pair with an invalid run is left out. With a timestats mismatch
#   only its frame rows are. The heading counts the pairs dropped.
# - No verdict below 3 pairs, with unequal counts, mixed app versions, different font scales or
#   display sizes, or more than one OS build.
# - At rest and in the background the interval rows and cpu_ms_per_frame are information, and the
#   frames presented (floor 1) and the CPU rows are judged. On pages the frames are information.
# - "design differs" replaces the verdict, in this order: the widgets pages' frame rows (the
#   dialog's layer is not polled) and page:refresh's; the interval rows of self-paced pages; the
#   interval rows when input_clock differs or a run has unexplained gaps; the interval and per-frame
#   rows when the render rates differ by more than 10%; missed and p99 rows when slow_at_burst_start
#   differs or input_paced differs by more than 10% and at least 3; CPU over a page window when the
#   frames drawn differ by more than 10% or the window flings.
# - cpu_ms_per_frame's floor is 2 ticks over the smaller frame count, cpu_pct's 2 ticks over the
#   window.
summarise() {
  tr -d '\r' | awk -F '\t' "$RULES_AWK"'
    function get(name) { return (name in col) ? $(col[name]) : "" }
    function med_of(k,   n, i, j, t, a) {
      n = cnt[k]
      for (i = 1; i <= n; i++) a[i] = val[k, i] + 0
      for (i = 2; i <= n; i++) { t = a[i]; for (j = i - 1; j >= 1 && a[j] > t; j--) a[j + 1] = a[j]; a[j + 1] = t }
      MED = (n % 2) ? a[(n + 1) / 2] : (a[n / 2] + a[n / 2 + 1]) / 2
      SPR = a[n] - a[1]
    }
    function numeric(k,   i) { for (i = 1; i <= cnt[k]; i++) if (val[k, i] !~ /^-?[0-9]+(\.[0-9]+)?$/) return 0; return 1 }
    function texts(k,   i, out, seen) {
      out = ""; split("", seen)
      for (i = 1; i <= cnt[k]; i++) if (!(val[k, i] in seen)) { seen[val[k, i]] = 1; out = out (out == "" ? "" : ", ") val[k, i] }
      return out
    }
    function differs(a, b,   hi) { hi = (a > b) ? a : b; if (hi <= 0) return 0; return ((a > b ? a - b : b - a) > 0.1 * hi) }
    # A "|"-separated list, sorted, so that the order of the values does not matter.
    function sorted_list(s,   n, i, j, t, a, out) {
      n = split(s, a, "|")
      for (i = 2; i <= n; i++) { t = a[i]; for (j = i - 1; j >= 1 && a[j] > t; j--) a[j + 1] = a[j]; a[j + 1] = t }
      out = ""; for (i = 1; i <= n; i++) out = out "|" a[i]
      return out
    }
    function both(set, pre, m) { return ((set SUBSEP pre m SUBSEP "native") in medv) && ((set SUBSEP pre m SUBSEP "fb") in medv) }
    function mv_(set, pre, m, side) { return medv[set SUBSEP pre m SUBSEP side] }
    NR == 1 && $1 == "date" { for (i = 1; i <= NF; i++) col[$i] = i; next }
    NF >= 8 {
      n++
      R_app[n] = $2; R_var[n] = $3; R_run[n] = $4; R_sc[n] = $5; R_m[n] = $6; R_v[n] = $7; R_u[n] = $8
      R_commit[n] = get("commit"); R_ver[n] = get("app_version"); R_font[n] = get("font_scale"); R_disp[n] = get("display")
      R_inv[n] = get("invocation"); R_os[n] = get("os_build")
      set = $5 SUBSEP $3 SUBSEP R_inv[n]; R_set[n] = set
      pre = ($6 ~ /^w2_/) ? "w2_" : ""
      if (base($6) == "invalid") bad[set, $4] = 1
      if (base($6) == "frames_mismatch" && $7 == "1") mism[set, $4, pre] = 1
    }
    END {
      for (r = 1; r <= n; r++) {
        set = R_set[r]; app = R_app[r]; m = R_m[r]; pre = (m ~ /^w2_/) ? "w2_" : ""; run = R_run[r]
        if (app == "compose") composed[set] = 1
        if (app == "flutter") fluttered[set] = 1
        if (!(set in seen_set)) { seen_set[set] = 1; nset++; sets[nset] = set; sc_of[set] = R_sc[r]; var_of[set] = R_var[r]; com_of[set] = R_commit[r]; inv_of[set] = R_inv[r] }
        if ((set, run) in bad) { if (!((set, run) in counted)) { counted[set, run] = 1; left[set]++ }; continue }
        if (((set, run, pre) in mism) && frame_row(m)) continue
        side = (app == "gallery") ? "fb" : "native"
        bm_ = base(m)
        if (bm_ == "self_paced" && R_v[r] == "1") selfp[set] = 1
        if (bm_ == "fling_window" && R_v[r] == "1") flingw[set, pre] = 1
        if (bm_ == "input_clock" && !((set, pre, R_v[r]) in cv)) { cv[set, pre, R_v[r]] = 1; nclock[set, pre]++ }
        if (bm_ == "gaps_unexplained" && R_v[r] + 0 > 0) gaps[set, pre] = 1
        if (!((set, m) in seen_m)) { seen_m[set, m] = 1; nm[set]++; ms[set, nm[set]] = m; unit[set, m] = R_u[r] }
        k = set SUBSEP m SUBSEP side
        cnt[k]++; val[k, cnt[k]] = R_v[r]
        if (!((set, side, R_ver[r]) in vers)) { vers[set, side, R_ver[r]] = 1; nver[set, side]++; verl[set, side] = verl[set, side] (verl[set, side] == "" ? "" : ", ") R_ver[r] }
        if (!((set, side, "f", R_font[r]) in sidec)) { sidec[set, side, "f", R_font[r]] = 1; sf[set, side] = sf[set, side] (sf[set, side] == "" ? "" : "|") R_font[r] }
        if (!((set, side, "d", R_disp[r]) in sidec)) { sidec[set, side, "d", R_disp[r]] = 1; sd[set, side] = sd[set, side] (sd[set, side] == "" ? "" : "|") R_disp[r] }
        if (R_font[r] != "" && !((set, "f", R_font[r]) in cond)) { cond[set, "f", R_font[r]] = 1; fonts[set] = fonts[set] (fonts[set] == "" ? "" : ", ") R_font[r] }
        if (!((set, "o", R_os[r]) in cond)) { cond[set, "o", R_os[r]] = 1; nos[set]++; if (R_os[r] != "") oses[set] = oses[set] (oses[set] == "" ? "" : ", ") R_os[r] }
        if (R_disp[r] != "" && !((set, "d", R_disp[r]) in cond)) { cond[set, "d", R_disp[r]] = 1; disps[set] = disps[set] (disps[set] == "" ? "" : ", ") R_disp[r] }
      }
      for (key in cnt) {
        if (numeric(key)) { med_of(key); medv[key] = MED; sprv[key] = SPR }
      }
      for (a = 1; a <= nset; a++) {
        set = sets[a]; sc = sc_of[set]
        printf "### %s (%s%s%s)\n\n", sc, var_of[set], (com_of[set] == "" ? "" : ", commit " com_of[set]), (inv_of[set] == "" ? "" : ", invocation " inv_of[set])
        line = "Gallery " (verl[set, "fb"] == "" ? "—" : verl[set, "fb"]) "; " ((set in composed) ? "Compose twin" : (set in fluttered) ? "Flutter twin" : "twin") " " (verl[set, "native"] == "" ? "—" : verl[set, "native"]) "."
        if (fonts[set] != "") line = line " Conditions: font scale " fonts[set] "; display " disps[set] "."
        if (oses[set] != "") line = line " OS build " oses[set] "."
        if (left[set] > 0) line = line " Pairs left out (a run invalid): " left[set] "."
        print line
        if (sc == "page:list-gpu" || sc == "page:glass-gpu") {
          print ""
          print "GPU time per frame is measured differently on the two sides, so it gets no verdict; both numbers are shown. HWUI'"'"'s percentiles are its GPU draw time (from the swap call to the GPU fence, so they include queue wait and clock ramp-up) over every frame, in 1 ms buckets. The gallery'"'"'s are GPU execution time between timestamps in its own command buffer (the frame report), from about one sampled frame a second: a window gives about 10 to 20 samples (gpu_samples), so p99 is the largest of them, and p90 too under 20. The bias favours the gallery: its number leaves out the wait that HWUI'"'"'s includes."
          if (sc == "page:glass-gpu") print "The gallery'"'"'s gpu rows are the whole frame, the glass pass included; glass_gpu rows are the glass pass alone, for which HWUI has no figure."
        }
        print ""
        print "| Measure | Unit | Native (median) | Native spread | Framebind (median) | Framebind spread | Runs | Verdict |"
        print "| --- | --- | --- | --- | --- | --- | --- | --- |"
        same_cond = (sorted_list(sf[set, "native"]) == sorted_list(sf[set, "fb"]) && sorted_list(sd[set, "native"]) == sorted_list(sd[set, "fb"]))
        quiet = (sc == "rest" || sc == "background")
        for (b = 1; b <= nm[set]; b++) {
          m = ms[set, b]; bm_ = base(m); pre = (m ~ /^w2_/) ? "w2_" : ""
          kn = set SUBSEP m SUBSEP "native"; kf = set SUBSEP m SUBSEP "fb"
          nn = cnt[kn] + 0; nf = cnt[kf] + 0; text = 0
          for (q = 1; q <= 2; q++) {
            k = (q == 1) ? kn : kf; side = (q == 1) ? "native" : "fb"
            if (cnt[k] + 0 == 0) { med[side] = "—"; spr[side] = "—"; continue }
            if (!(k in medv)) { med[side] = texts(k); spr[side] = "—"; text = 1; continue }
            med[side] = fmt(medv[k]); spr[side] = fmt(sprv[k])
          }
          interval = (bm_ ~ /^(present_avg_ms|present_p99_ms|missed_refreshes|missed_vsyncs|stalls)$/)
          judged_frames = (bm_ == "frames" && quiet)
          judged = !text && (!info(m) || judged_frames) && !(quiet && (interval || bm_ == "cpu_ms_per_frame"))
          v = "—"
          if (judged && nn > 0 && nf > 0) {
            if (sc != "size" && (nn < 3 || nf < 3)) v = "— (fewer than 3 runs a side)"
            else if (sc != "size" && nn != nf) v = "— (unequal runs)"
            else if (nver[set, "native"] > 1 || nver[set, "fb"] > 1) v = "— (mixed app versions)"
            else if (!same_cond) v = "— (conditions differ between apps)"
            else if (nos[set] > 1) v = "— (OS builds differ)"
            else if (sc ~ /^page:widgets/ && frame_row(m)) v = "design differs: dialog layer"
            else if (sc == "page:refresh" && frame_row(m)) v = "design differs: stepped against every frame"
            else if (bm_ ~ /^gpu_p[0-9]+_ms$/) v = "design differs: measured differently"
            else if (selfp[set] && interval) v = "design differs: self-paced content"
            else if (interval && (nclock[set, pre] > 1 || gaps[set, pre] || ((set, pre, "0") in cv))) v = "design differs: clock differs"
            else if (both(set, pre, "render_hz") && differs(mv_(set, pre, "render_hz", "native"), mv_(set, pre, "render_hz", "fb")) && (interval || bm_ == "cpu_ms_per_frame")) v = "design differs: refresh rate"
            else if (bm_ ~ /^(missed_refreshes|missed_vsyncs|present_p99_ms)$/ && both(set, pre, "slow_at_burst_start") && mv_(set, pre, "slow_at_burst_start", "native") != mv_(set, pre, "slow_at_burst_start", "fb")) v = "design differs: rest length"
            else if (bm_ ~ /^(missed_refreshes|missed_vsyncs|present_p99_ms)$/ && both(set, pre, "input_paced") && differs(mv_(set, pre, "input_paced", "native"), mv_(set, pre, "input_paced", "fb")) && (mv_(set, pre, "input_paced", "native") - mv_(set, pre, "input_paced", "fb") >= 3 || mv_(set, pre, "input_paced", "fb") - mv_(set, pre, "input_paced", "native") >= 3)) v = "design differs: input pacing"
            else if (sc ~ /^page:/ && bm_ ~ /^(cpu_pct|cpu_ticks)$/ && (flingw[set, pre] || (both(set, pre, "frames") && differs(mv_(set, pre, "frames", "native"), mv_(set, pre, "frames", "fb"))))) v = "design differs: frames drawn"
            else {
              fl = floor_of(m)
              tk = set SUBSEP pre "cpu_tick_ms" SUBSEP "native"; if (!(tk in medv)) tk = set SUBSEP pre "cpu_tick_ms" SUBSEP "fb"
              tick = (tk in medv) ? medv[tk] : 10
              if (judged_frames) fl = 1
              if (bm_ == "cpu_ms_per_frame") {
                fl = 0
                if (both(set, pre, "frames")) { fmin = mv_(set, pre, "frames", "native"); if (mv_(set, pre, "frames", "fb") < fmin) fmin = mv_(set, pre, "frames", "fb"); if (fmin > 0) fl = 2 * tick / fmin }
              }
              if (bm_ == "cpu_pct") {
                wk = set SUBSEP pre "window_cs" SUBSEP "native"; if (!(wk in medv)) wk = set SUBSEP pre "window_cs" SUBSEP "fb"
                fl = (wk in medv && medv[wk] > 0) ? 20 * tick / medv[wk] : 0
              }
              v = verdict_of(medv[kn], sprv[kn], medv[kf], sprv[kf], fl)
              if (bm_ ~ /^(pss_kb|egl_mtrack_kb|gl_mtrack_kb|gpu_bytes)$/) v = v "; hardware acceleration differs"
              if (sc == "page:plugins") v = v "; plugin channel against direct calls"
              if ((sc == "page:widgets" || sc == "page:refresh") && bm_ ~ /^cpu_/) v = v "; design differs: stepped against every frame"
              if ((sc == "page:gestures" || (sc == "page:list" && pre == "w2_")) && (frame_row(m) || bm_ ~ /^cpu_/)) v = v "; pressed state differs"
            }
          }
          printf "| %s | %s | %s | %s | %s | %s | %d / %d | %s |\n", m, unit[set, m], med["native"], spr["native"], med["fb"], spr["fb"], nn, nf, v
        }
        print ""
      }
    }'
}

# Whether the focused window (`dumpsys window` on stdin) is package $1's: "Window{<id> u<n>
# <package>/<activity>}" or the app's own dialog "Window{<id> u<n> <package>}". A system window
# about the app ("Application Not Responding: <package>") is not.
focus_ok() {
  local line
  line="$(parse_focus)"
  if [ -z "$line" ]; then return 1; fi
  awk -v pkg="$1" '{
    i = index($0, "Window{"); if (i == 0) exit 1
    s = substr($0, i + 7); sub(/\}[^}]*$/, "", s)
    if (split(s, w, " ") != 3) exit 1
    if (w[2] !~ /^u[0-9]+$/) exit 1
    if (w[3] == pkg || index(w[3], pkg "/") == 1) exit 0
    exit 1
  }' <<<"$line"
}
# Input sent to another app would tap whatever it shows. That app's window name is never printed.
require_app_focus() {
  local out
  if ! out="$(adb shell dumpsys window)"; then
    echo "error: could not read the focused window" >&2
    exit 1
  fi
  if focus_ok "$pkg" <<<"$out"; then return 0; fi
  echo "error: another window has focus, not $pkg; stopped before sending input." >&2
  exit 1
}
# The same check, run by the phone in the command that sends the input, so nothing can take the
# focus in between.
focus_guard() {
  printf '%s' "dumpsys window | grep -m 1 mCurrentFocus= | grep -qE 'Window[{][0-9a-f]+ u[0-9]+ ${pkg//./\\.}(/[^ }]+)?[}]'"
}
# send_input <kind> <duration ms> <input args>, the kind being move, hold, tap, key or text. With
# INPUT_LOG set the same adb call reads /proc/uptime around the input and the dispatcher's recent
# events, from which parse_input_times places it on SurfaceFlinger's clock.
INPUT_LOG=""
send_input() {
  local kind="$1" dur="$2" out body
  shift 2
  require_app_focus
  if [ -n "$INPUT_LOG" ]; then
    if [ "$kind" = text ]; then
      body="cat /proc/uptime; input $*; cat /proc/uptime"
    else
      body="cat /proc/uptime; input $*; cat /proc/uptime; dumpsys input | grep -A 11 RecentQueue; cat /proc/uptime"
    fi
  else
    body="input $*"
  fi
  if ! out="$(adb shell "if $(focus_guard); then $body; else echo NOFOCUS; fi")"; then
    echo "error: input $1 failed" >&2
    return 1
  fi
  case "$out" in
    *NOFOCUS*)
      echo "error: another window took the focus; stopped before sending input." >&2
      return 1
      ;;
  esac
  if [ -n "$INPUT_LOG" ]; then printf '### input %s %s\n%s\n' "$kind" "$dur" "$out" >>"$INPUT_LOG"; fi
}
do_tap() { send_input tap 0 tap "$1" "$2"; }
# Half the screen upwards in 100 ms, as in measure.sh.
fling() { send_input move 100 swipe "$((SCREEN_W / 2))" "$((SCREEN_H * 3 / 4))" "$((SCREEN_W / 2))" "$((SCREEN_H / 4))" 100; }
# 60% to 40% of the height over 300 ms: shorter and slower than the List's, so one fling stays
# inside the feed.
FEED_FROM_PERCENT=60
FEED_TO_PERCENT=40
FEED_SWIPE_MS=300
fling_feed_from_to() {
  send_input move "$FEED_SWIPE_MS" swipe "$((SCREEN_W / 2))" "$((SCREEN_H * $1 / 100))" "$((SCREEN_W / 2))" "$((SCREEN_H * $2 / 100))" "$FEED_SWIPE_MS"
}
fling_feed() { fling_feed_from_to "$FEED_FROM_PERCENT" "$FEED_TO_PERCENT"; }
fling_feed_back() { fling_feed_from_to "$FEED_TO_PERCENT" "$FEED_FROM_PERCENT"; }
fling_down() { send_input move 100 swipe "$((SCREEN_W / 2))" "$((SCREEN_H / 4))" "$((SCREEN_W / 2))" "$((SCREEN_H * 3 / 4))" 100; }
# A finger held still at x y for $3 ms.
hold() { send_input hold "$3" swipe "$1" "$2" "$1" "$2" "$3"; }
drag() { send_input move "$5" swipe "$1" "$2" "$3" "$4" "$5"; }
# A row swiped right at height $1, from 10% to 80% of the width in 150 ms.
swipe_right() { send_input move 150 swipe "$((SCREEN_W / 10))" "$1" "$((SCREEN_W * 8 / 10))" "$1" 150; }
key_back() { send_input key 0 keyevent KEYCODE_BACK; }
key_enter() { send_input key 0 keyevent KEYCODE_ENTER; }
key_home() { send_input key 0 keyevent KEYCODE_HOME; }
# The samples are fixed strings with no quote in them.
type_text() { send_input text 0 text "'$1'"; }

# The dump goes through a file on the phone, deleted at once. Its text is never printed.
ui_dump() {
  local xml
  require_app_focus
  if ! adb shell uiautomator dump "$UI_DUMP_PATH" >/dev/null; then
    echo "error: uiautomator dump failed" >&2
    adb shell rm -f "$UI_DUMP_PATH" >/dev/null 2>&1 || true
    return 1
  fi
  if ! xml="$(adb shell cat "$UI_DUMP_PATH")"; then
    echo "error: could not read the UI dump" >&2
    adb shell rm -f "$UI_DUMP_PATH" >/dev/null 2>&1 || true
    return 1
  fi
  if ! adb shell rm -f "$UI_DUMP_PATH" >/dev/null; then
    echo "error: could not delete $UI_DUMP_PATH on the phone" >&2
    return 1
  fi
  printf '%s' "$xml"
}
# Centre of the control labelled $1, from a fresh dump.
find_label() {
  local xml c
  xml="$(ui_dump)" || return 1
  c="$(parse_bounds "$1" <<<"$xml")"
  if [ -z "$c" ]; then
    echo "error: no control labelled '$1' on screen" >&2
    return 1
  fi
  printf '%s\n' "$c"
}
# Resolves every label in one dump, before a window, into LBL_NAMES and LBL_XY.
LBL_NAMES=()
LBL_XY=()
resolve_labels() {
  local xml l c
  xml="$(ui_dump)" || return 1
  LBL_NAMES=()
  LBL_XY=()
  for l in "$@"; do
    c="$(parse_bounds "$l" <<<"$xml")"
    if [ -z "$c" ]; then
      echo "error: no control labelled '$l' on screen" >&2
      return 1
    fi
    LBL_NAMES+=("$l")
    LBL_XY+=("$c")
  done
}
# Coordinates of a label resolved before the window.
label_xy() {
  local i
  for ((i = 0; i < ${#LBL_NAMES[@]}; i++)); do
    if [ "${LBL_NAMES[$i]}" = "$1" ]; then
      printf '%s\n' "${LBL_XY[$i]}"
      return 0
    fi
  done
  echo "error: label '$1' was not resolved before the window" >&2
  return 1
}
# The same into XY_X and XY_Y. Fails when the label was not resolved.
xy_of() {
  local c
  c="$(label_xy "$1")" || return 1
  read -r XY_X XY_Y <<<"$c"
}
tap_label() {
  xy_of "$1" || return 1
  do_tap "$XY_X" "$XY_Y"
}

# One --latency poll of layer $1. The name is quoted for the phone's shell, which parses the command
# line again.
poll_latency() {
  adb shell "cat /proc/uptime; dumpsys SurfaceFlinger --latency '$1'; cat /proc/uptime"
}
# Waits until layer $1 shows no new and no pending frame for QUIET_POLLS polls in a row.
wait_quiet() {
  local layer="$1" out sig last="" still=0 i
  for ((i = 0; i < QUIET_MAX_POLLS; i++)); do
    out="$(poll_latency "$layer")" || { echo "error: --latency poll failed" >&2; return 1; }
    sig="$(latency_signature <<<"$out")"
    if [ "$sig" = "$last" ]; then
      still=$((still + 1))
      if [ "$still" -ge "$QUIET_POLLS" ]; then return 0; fi
    else
      still=0
    fi
    last="$sig"
    sleep "$POLL_S"
  done
  echo "warning: $layer still drew after 30 s" >&2
}
# Taps the control labelled $1 and waits for quiet. A row of Home below the fold is not in the UI
# dump, so when the label is not found one fling scrolls to the end and the dump is read again.
open_page() {
  local c x y
  if ! c="$(find_label "$1" 2>/dev/null)"; then
    fling || return 1
    wait_quiet "$CUR_LAYER" || return 1
    c="$(find_label "$1")" || return 1
  fi
  read -r x y <<<"$c"
  do_tap "$x" "$y" || return 1
  wait_quiet "$CUR_LAYER"
}

# The layer of app $1: the override, else the one candidate, retried for 5 s because the previous
# launch's layer can linger. A name with a single quote could not be quoted for the phone's shell.
app_layer() {
  local over p out i kind
  case "$1" in
    gallery) over="$LAYER_OVERRIDE_GALLERY" ;;
    compose) over="$LAYER_OVERRIDE_COMPOSE" ;;
    flutter) over="$LAYER_OVERRIDE_FLUTTER" ;;
    *) over="$LAYER_OVERRIDE_TWIN" ;;
  esac
  if [ -n "$over" ]; then
    case "$over" in
      *"'"*)
        echo "error: a layer name with a single quote cannot be used" >&2
        return 1
        ;;
    esac
    printf '%s\n' "$over"
    return 0
  fi
  p="$(app_pkg "$1")"
  kind="$(layer_kind "$1")"
  for ((i = 0; i < 10; i++)); do
    out="$(adb shell dumpsys SurfaceFlinger --list)" || out=""
    if pick_layer "$p" "$kind" <<<"$out" 2>/dev/null; then return 0; fi
    sleep "$POLL_S"
  done
  pick_layer "$p" "$kind" <<<"$out"
}
# Whether app $1's frames are HWUI's. HWUI draws none of the gallery's or the Flutter app's.
reads_gfxinfo() {
  case "$1" in gallery | flutter) return 1 ;; esac
  return 0
}
# "surface" for Flutter, which draws in a SurfaceView, and empty for a window.
layer_kind() {
  if [ "$1" = flutter ]; then echo surface; fi
}
# Empty when the app is not running. pidof then fails, which is no error here.
app_pid() {
  local out
  out="$(adb shell pidof "$pkg" || true)"
  awk 'NR == 1 { print $1 }' <<<"$(tr -d '\r' <<<"$out")"
}
now_s() { date +%s; }
# Waits for the next whole second, so a window's length in whole seconds is exact.
align_second() {
  local s
  s="$(now_s)"
  while [ "$(now_s)" = "$s" ]; do sleep 0.05; done
}
# Waits until $1 seconds after WIN_START.
at_offset() {
  local t=$((WIN_START + $1))
  while [ "$(now_s)" -lt "$t" ]; do sleep 0.1; done
}
# The offset between SurfaceFlinger's clock and /proc/uptime (ms), from pid 1's meminfo header.
read_clock_offset() {
  local out
  out="$(adb shell 'dumpsys meminfo 1 | head -n 2' || true)"
  parse_clock_offset <<<"$out"
}
# Marks run $2 of app $1 in scenario $3 invalid when the clock offset before it ($4) or after it
# ($5) is unreadable, or when they differ by more than 2 ms: the phone slept.
check_clock() {
  if [ -z "$4" ] || [ -z "$5" ]; then
    emit "$1" "$2" "$3" invalid clock-unreadable text
  elif ! awk -v a="$4" -v b="$5" 'BEGIN { d = a - b; if (d < 0) d = -d; exit !(d <= 2) }'; then
    emit "$1" "$2" "$3" invalid clock-changed text
  fi
}

WINDOW_BG=""
CLOCK_OFFSET=""
# Arguments 6 and 7 of present_stats, or empty.
A_BURST_FILE=""
A_BURST_LABELS=""
# Waits for the window's input to end and fails when it did.
finish_window_input() {
  local st=0
  wait "$WINDOW_BG" || st=$?
  WINDOW_BG=""
  if [ "$st" -eq 0 ]; then return 0; fi
  echo "error: the input of the window failed (status $st)" >&2
  rm -f "$INPUT_LOG"
  INPUT_LOG=""
  return 1
}

# frame_window <app> <layer> <seconds> <input function> <bursts> [<frame rows file> <phase words>]:
# measures one window with the input running in the background and sets the W_* globals. CPU comes
# from /proc/<pid>/stat at both ends, frames from --latency polls every 0.5 s after a baseline poll.
# Nothing that runs code in the app (meminfo, gfxinfo, uiautomator) runs inside the window.
frame_window() {
  local app="$1" layer="$2" secs="$3" fn="$4" declared="${5:-0}"
  local p base polls="" out t0="" pid proc0 proc1 deadline log ts records
  case "$layer" in
    *"'"*)
      echo "error: a layer name with a single quote cannot be used" >&2
      return 1
      ;;
  esac
  p="$(app_pkg "$app")"
  W_FRAMES="" W_PERIOD_MIN="" W_PERIOD_MAX="" W_SUSPECT="" W_TICKS="" W_ELAPSED_CS=""
  W_TIMESTATS="" W_VOTE="" W_INTERNAL="" W_MISMATCH="" W_GPU="" W_IMAGES=""
  adb shell dumpsys SurfaceFlinger --timestats -clear >/dev/null
  if [ "$app" = gallery ]; then
    t0="$(adb shell "date '+%m-%d %H:%M:%S.000'" | tr -d '\r')"
  elif reads_gfxinfo "$app"; then
    adb shell dumpsys gfxinfo "$p" reset >/dev/null
    if twin_logs_images "$app"; then t0="$(adb shell "date '+%m-%d %H:%M:%S.000'" | tr -d '\r')"; fi
  fi
  pid="$(app_pid)"
  if [ -z "$pid" ]; then
    echo "error: $p is not running" >&2
    return 1
  fi
  align_second
  proc0="$(adb shell cat /proc/uptime "/proc/$pid/stat")" || { echo "error: could not read /proc/$pid/stat" >&2; return 1; }
  base="$(poll_latency "$layer")" || { echo "error: --latency poll failed" >&2; return 1; }
  INPUT_LOG="$(mktemp "${TMPDIR:-/tmp}/compare-input.XXXXXX")"
  WIN_START="$(now_s)"
  deadline=$((WIN_START + secs))
  ("$fn") &
  WINDOW_BG=$!
  while [ "$(now_s)" -lt "$deadline" ]; do
    out="$(poll_latency "$layer")" || out=""
    polls="$polls$out"$'\n'
    if [ -n "$WINDOW_BG" ] && ! kill -0 "$WINDOW_BG" 2>/dev/null; then
      finish_window_input || return 1
    fi
    sleep "$(poll_sleep <<<"$out")"
  done
  out="$(poll_latency "$layer")" || out=""
  polls="$polls$out"$'\n'
  ts="$(adb shell dumpsys SurfaceFlinger --timestats -dump)" || ts=""
  proc1="$(adb shell cat /proc/uptime "/proc/$pid/stat")" || { echo "error: could not read /proc/$pid/stat" >&2; return 1; }
  if [ -n "$WINDOW_BG" ]; then
    finish_window_input || return 1
    if [ "$(now_s)" -gt $((deadline + 1)) ]; then
      echo "error: the input ran past the ${secs} s window; the window is not fixed length" >&2
      rm -f "$INPUT_LOG"
      INPUT_LOG=""
      return 1
    fi
  fi
  records="$(command cat "$INPUT_LOG")"
  rm -f "$INPUT_LOG"
  INPUT_LOG=""
  A_BASE="$base" A_POLLS="$polls" A_INPUTS="$records" A_PROC0="$proc0" A_PROC1="$proc1"
  A_OFFSET="$CLOCK_OFFSET" A_DECLARED="$declared" A_BURST_FILE="${6:-}" A_BURST_LABELS="${7:-}"
  analyse_window
  W_TIMESTATS="$(parse_timestats "$layer" <<<"$ts")"
  W_MISMATCH="$(frames_mismatch "$(kv frames <<<"$W_FRAMES")" "$(kv total <<<"$W_TIMESTATS")")"
  out="$(adb shell dumpsys SurfaceFlinger)" || out=""
  W_VOTE="$(parse_layer_vote "$layer" <<<"$out")"
  if [ "$app" = gallery ]; then
    log="$(adb logcat -d -T "$t0" -s Framebind:I)" || log=""
    W_INTERNAL="$(parse_host_stats <<<"$log")"
    case "${sc:-}" in
      page:glass*) W_GPU="$(parse_report_glass_gpu <<<"$log")" ;;
      *) W_GPU="$(parse_report_gpu <<<"$log")" ;;
    esac
    W_IMAGES="$(parse_images_stats <<<"$log")"
  elif reads_gfxinfo "$app"; then
    out="$(adb shell dumpsys gfxinfo "$p")" || out=""
    W_INTERNAL="$(parse_gfxinfo <<<"$out")"
    W_GPU="$(parse_gfxinfo_gpu <<<"$out")"
    if [ -n "$t0" ]; then
      log="$(adb logcat -d -T "$t0" -s ComposeTwin:I)" || log=""
      W_IMAGES="$(parse_images_stats <<<"$log")"
    fi
  fi
}
# Whether app $1 logs `images=` lines in this scenario. The Compose twin's Images page logs the
# gallery's line under the tag ComposeTwin.
twin_logs_images() {
  [ "$1" = compose ] && [ "${sc:-}" = page:images ]
}
# The statistics of one window from what frame_window gathered in the A_* globals. Without a clock,
# or for an input that cannot be placed, the 250 ms threshold and the declared bursts take the
# inputs' place.
analyse_window() {
  local base_max from="" to="" placed="" tokens="" unplaced=0 clock=0 periods holds=""
  base_max="$(join_latency <<<"$A_BASE" | awk 'END { print $1 }')"
  W_CLOCK_ERR=""
  W_TEXT_ERR=""
  if [ -n "$A_OFFSET" ]; then
    clock=1
    from="$(uptime_ns "$A_OFFSET" <<<"$A_PROC0")"
    to="$(uptime_ns "$A_OFFSET" <<<"$A_PROC1")"
    placed="$(parse_input_times "$A_OFFSET" <<<"$A_INPUTS")"
    # Inputs that could not be placed fall back one by one, not the whole window.
    tokens="$(awk '$1 != "NA" && NF >= 3 { printf "%s:%s:%s ", $1, $2, $3 }' <<<"$placed")"
    # An unplaced hold may explain two gaps (its DOWN and its UP), any other input one.
    unplaced="$(awk '$1 == "NA" { n += ($2 == "hold") ? 2 : 1 } END { print n + 0 }' <<<"$placed")"
    # Typed text spans its whole command, hundreds of ms for a long one, so its uncertainty has a
    # row of its own and does not judge the window.
    W_CLOCK_ERR="$(awk '$1 != "NA" && NF >= 4 && $3 != "text" && (m == "" || $4 + 0 > m) { m = $4 + 0 } END { print m }' <<<"$placed")"
    W_TEXT_ERR="$(awk '$1 != "NA" && $3 == "text" && (m == "" || $4 + 0 > m) { m = $4 + 0 } END { print m }' <<<"$placed")"
    holds="$(awk '($1 == "NA" && $2 == "hold") || $3 == "hold" { n++ } END { print n + 0 }' <<<"$placed")"
  fi
  periods="$(latency_periods <<<"$A_POLLS")"
  W_PERIOD_MIN="$(awk 'NR == 1' <<<"$periods")"
  W_PERIOD_MAX="$(awk 'END { print }' <<<"$periods")"
  W_SUSPECT="$(latency_suspect <<<"$A_BASE"$'\n'"$A_POLLS")"
  W_FRAMES="$(join_latency "$base_max" "$from" "$to" <<<"$A_POLLS" | present_stats "$tokens" "$A_DECLARED" "$clock" "$unplaced" "$holds" "$A_BURST_FILE" "$A_BURST_LABELS")"
  W_TICKS=$(($(parse_ticks <<<"$A_PROC1") - $(parse_ticks <<<"$A_PROC0")))
  W_ELAPSED_CS=$(($(parse_uptime_cs <<<"$A_PROC1") - $(parse_uptime_cs <<<"$A_PROC0")))
}

COND_HEADER=$'model\tandroid\tapp_version\tcommit\tcompile_filter\tthermal_before\tbattery\tbrightness\tfont_scale\tdisplay\ttheme\taccessibility\ttime\tos_build\tinvocation'
# The conditions of a row with none read (the size scenario): 14 empty fields.
BLANK_COND=$'\t\t\t\t\t\t\t\t\t\t\t\t\t'
# One `compare.sh run`: its start time and the first 12 hex digits of each APK's SHA-256.
INVOCATION=""
RAW=""
COND=""
CLK_TCK=100
VARIANT="release"
one_line() {
  tr -d '\r' | tr '\t\n' '  ' | sed 's/  *$//'
}
raw_header() {
  printf 'date\tapp\tvariant\trun\tscenario\tmeasure\tvalue\tunit\t%s\n' "$COND_HEADER"
}
# Whether rows may be appended to raw file $1: missing, empty, or with the current header. Under
# another header the values would stand below the wrong names.
raw_header_ok() {
  [ ! -s "$1" ] || [ "$(head -n 1 "$1")" = "$(raw_header | tr -d '\n')" ]
}
# The raw file of scenario $1: --raw, or the day's file. A run with the Compose or Flutter app or a
# renderer switch has a file of its own.
raw_file() {
  local part="" stage=""
  if uses_compose; then part="compose-"; fi
  if uses_flutter; then part="flutter-"; fi
  if [ -n "${GALLERY_STAGE:-}" ]; then stage="-${GALLERY_STAGE//=/-}"; fi
  echo "${raw_out:-$framebind_dir/benchmarks/results/android/raw/$(date +%F)-$part${1//:/-}$stage.tsv}"
}
uses_compose() {
  case " $APPS " in *" compose "*) return 0 ;; esac
  return 1
}
uses_flutter() {
  case " $APPS " in *" flutter "*) return 0 ;; esac
  return 1
}
# Refuses a run with the Compose or Flutter app beside the twin or each other (summarise puts every
# app but the gallery on the native side), or in a scenario of $1 it does not have.
check_third_app() {
  local sc name=Compose
  if ! uses_compose && ! uses_flutter; then return 0; fi
  if uses_compose && uses_flutter; then
    echo "error: name one of compose and flutter (--apps gallery,compose or --apps gallery,flutter)" >&2
    return 1
  fi
  if uses_flutter; then name=Flutter; fi
  case " $APPS " in
    *" twin "*)
      echo "error: the $name app runs against the gallery alone (--apps gallery,$(tr '[:upper:]' '[:lower:]' <<<"$name"))" >&2
      return 1
      ;;
  esac
  for sc in $1; do
    case "$sc" in
      launch | settled | rest | background | page:list | return:list | page:feed | page:sheets | page:transition | battery | size) ;;
      page:sheets-island)
        if uses_flutter; then
          echo "error: the Flutter twin has no island dialog page; page:sheets-island runs against Compose (--apps gallery,compose)" >&2
          return 1
        fi
        ;;
      page:https)
        if uses_flutter; then
          echo "error: the Flutter twin has no HTTPS page; page:https runs against Compose (--apps gallery,compose)" >&2
          return 1
        fi
        ;;
      page:images)
        if uses_flutter; then
          echo "error: the Flutter twin has no Images page; page:images runs against Compose (--apps gallery,compose)" >&2
          return 1
        fi
        ;;
      page:mixed | page:refresh | page:grid | page:sections)
        if uses_flutter; then
          echo "error: the Flutter twin has no Lists screens; $sc runs against Compose (--apps gallery,compose)" >&2
          return 1
        fi
        ;;
      page:glass | page:glass-gpu)
        if uses_flutter; then
          echo "error: the Flutter twin has no glass page; $sc runs against Compose (--apps gallery,compose)" >&2
          return 1
        fi
        ;;
      page:list-gpu)
        if uses_flutter; then
          echo "error: Flutter has no gfxinfo (HWUI draws none of its frames), so page:list-gpu has no Flutter side" >&2
          return 1
        fi
        ;;
      *)
        echo "error: the $name app has no '$sc' scenario; its scenarios are launch, settled, rest, background, page:list, return:list, page:feed, page:sheets, page:sheets-island (Compose only), page:transition, page:https (Compose only), page:images (Compose only), page:mixed, page:refresh, page:grid, page:sections, page:glass, page:glass-gpu (Compose only), page:list-gpu (Compose and the platform-views twin, not Flutter), battery, size" >&2
        return 1
        ;;
    esac
  done
}
# Refuses the platform-views twin in a scenario of $1 whose page it does not have.
check_heavy_page_apps() {
  local sc
  for sc in $1; do
    if [ -n "$(lists_row_label "${sc#page:}")" ]; then
      case " $APPS " in
        *" twin "*)
          echo "error: the platform-views twin has no Lists screens; $sc runs against Compose (--apps gallery,compose)" >&2
          return 1
          ;;
      esac
    fi
  done
  for sc in $1; do
    case "$sc: $APPS " in
      "page:glass:"*" twin "* | "page:glass-gpu:"*" twin "*)
        echo "error: the platform-views twin has no glass page; $sc runs against Compose (--apps gallery,compose)" >&2
        return 1
        ;;
    esac
  done
  case " $1 " in
    *" page:images "*)
      case " $APPS " in
        *" twin "*)
          echo "error: the platform-views twin has no Images page; page:images runs against Compose (--apps gallery,compose)" >&2
          return 1
          ;;
      esac
      ;;
  esac
  case " $1 " in
    *" page:https "*)
      case " $APPS " in
        *" twin "*)
          echo "error: the platform-views twin has no HTTPS page; page:https runs against Compose (--apps gallery,compose)" >&2
          return 1
          ;;
      esac
      ;;
  esac
  case " $1 " in *" page:feed "* | *" page:sheets "* | *" page:sheets-island "* | *" page:transition "*) ;; *) return 0 ;; esac
  case " $APPS " in
    *" twin "*)
      echo "error: the platform-views twin has no feed, sheets or transition page; these scenarios run against Compose or Flutter (--apps gallery,compose or --apps gallery,flutter)" >&2
      return 1
      ;;
  esac
}
# emit <app> <run> <scenario> <measure> <value> <unit>: appends one row with the run's conditions
# and the invocation id.
emit() {
  if [ -z "$5" ] || [ "$5" = NA ]; then return 0; fi
  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$(date +%F)" "$1" "$VARIANT" "$2" "$3" "$4" "$5" "$6" "${COND:-$BLANK_COND}" "$INVOCATION" >>"$RAW"
}
# The images rows of one window. Empty, so no row, while the window has no images= line.
emit_images() {
  local app="$1" run="$2" sc="$3" pre="$4" k
  for k in lines decodes evictions; do emit "$app" "$run" "$sc" "${pre}images_$k" "$(kv "$k" <<<"${W_IMAGES:-}")" count; done
  for k in decode_p50_us decode_p95_us; do emit "$app" "$run" "$sc" "${pre}images_$k" "$(kv "$k" <<<"${W_IMAGES:-}")" us; done
  emit "$app" "$run" "$sc" "${pre}images_bytes_held_max" "$(kv bytes_held_max <<<"${W_IMAGES:-}")" bytes
}
emit_window() {
  local app="$1" run="$2" sc="$3" pre="$4" frames pct per_frame tick k
  frames="$(kv frames <<<"$W_FRAMES")"
  emit "$app" "$run" "$sc" "${pre}frames" "$frames" count
  for k in bursts intervals; do emit "$app" "$run" "$sc" "${pre}$k" "$(kv "$k" <<<"$W_FRAMES")" count; done
  emit "$app" "$run" "$sc" "${pre}present_avg_ms" "$(kv avg_ms <<<"$W_FRAMES")" ms
  emit "$app" "$run" "$sc" "${pre}present_p99_ms" "$(kv p99_ms <<<"$W_FRAMES")" ms
  emit "$app" "$run" "$sc" "${pre}present_max_ms" "$(kv max_ms <<<"$W_FRAMES")" ms
  emit "$app" "$run" "$sc" "${pre}missed_refreshes" "$(kv missed <<<"$W_FRAMES")" count
  for k in missed_vsyncs stalls slow_at_burst_start rest_gaps; do emit "$app" "$run" "$sc" "${pre}$k" "$(kv "$k" <<<"$W_FRAMES")" count; done
  emit "$app" "$run" "$sc" "${pre}rest_ms_total" "$(kv rest_ms_total <<<"$W_FRAMES")" ms
  emit "$app" "$run" "$sc" "${pre}rest_ms_max" "$(kv rest_ms_max <<<"$W_FRAMES")" ms
  for k in input_paced hold_timed gaps_unexplained input_clock; do emit "$app" "$run" "$sc" "${pre}$k" "$(kv "$k" <<<"$W_FRAMES")" count; done
  emit "$app" "$run" "$sc" "${pre}input_clock_err_ms" "$W_CLOCK_ERR" ms
  emit "$app" "$run" "$sc" "${pre}input_text_err_ms" "${W_TEXT_ERR:-}" ms
  emit "$app" "$run" "$sc" "${pre}self_paced" "${W_SELF_PACED:-0}" flag
  emit "$app" "$run" "$sc" "${pre}fling_window" "${W_FLINGS:-0}" flag
  emit "$app" "$run" "$sc" "${pre}motion_ms" "$(kv motion_ms <<<"$W_FRAMES")" ms
  emit "$app" "$run" "$sc" "${pre}render_hz" "$(kv render_hz <<<"$W_FRAMES")" Hz
  emit "$app" "$run" "$sc" "${pre}period_min_ns" "$W_PERIOD_MIN" ns
  emit "$app" "$run" "$sc" "${pre}period_max_ns" "$W_PERIOD_MAX" ns
  emit "$app" "$run" "$sc" "${pre}frames_suspect" "$W_SUSPECT" count
  emit "$app" "$run" "$sc" "${pre}window_cs" "$W_ELAPSED_CS" cs
  emit "$app" "$run" "$sc" "${pre}cpu_ticks" "$W_TICKS" ticks
  tick="$(awk -v hz="$CLK_TCK" 'BEGIN { if (hz > 0) { s = sprintf("%.3f", 1000 / hz); sub(/0+$/, "", s); sub(/\.$/, "", s); print s } }')"
  emit "$app" "$run" "$sc" "${pre}cpu_tick_ms" "$tick" ms
  pct="$(awk -v t="$W_TICKS" -v hz="$CLK_TCK" -v cs="$W_ELAPSED_CS" 'BEGIN { if (cs > 0 && hz > 0) printf "%.2f", t / hz / (cs / 100) * 100 }')"
  emit "$app" "$run" "$sc" "${pre}cpu_pct" "$pct" "% of one core"
  per_frame="$(awk -v t="$W_TICKS" -v hz="$CLK_TCK" -v f="$frames" 'BEGIN { if (f > 0 && hz > 0) printf "%.3f", t * 1000 / hz / f }')"
  emit "$app" "$run" "$sc" "${pre}cpu_ms_per_frame" "$per_frame" ms
  emit "$app" "$run" "$sc" "${pre}ts_total_frames" "$(kv total <<<"$W_TIMESTATS")" count
  emit "$app" "$run" "$sc" "${pre}ts_dropped" "$(kv dropped <<<"$W_TIMESTATS")" count
  emit "$app" "$run" "$sc" "${pre}ts_p99_ms" "$(kv p99_ms <<<"$W_TIMESTATS")" ms
  emit "$app" "$run" "$sc" "${pre}ts_rates" "$(kv rates <<<"$W_TIMESTATS")" text
  emit "$app" "$run" "$sc" "${pre}frames_mismatch" "$W_MISMATCH" flag
  emit "$app" "$run" "$sc" "${pre}layer_vote" "$W_VOTE" text
  if [ "$app" = gallery ]; then
    emit "$app" "$run" "$sc" "${pre}host_lines" "$(kv lines <<<"$W_INTERNAL")" count
    emit "$app" "$run" "$sc" "${pre}host_frames_min" "$(kv frames_min <<<"$W_INTERNAL")" count
    for k in ui_avg_us ui_p99_us render_avg_us render_p99_us; do emit "$app" "$run" "$sc" "${pre}$k" "$(kv "$k" <<<"$W_INTERNAL")" us; done
    emit_images "$app" "$run" "$sc" "$pre"
  elif reads_gfxinfo "$app"; then
    emit_images "$app" "$run" "$sc" "$pre"
    emit "$app" "$run" "$sc" "${pre}gfx_p50_ms" "$(kv p50 <<<"$W_INTERNAL")" ms
    emit "$app" "$run" "$sc" "${pre}gfx_p90_ms" "$(kv p90 <<<"$W_INTERNAL")" ms
    emit "$app" "$run" "$sc" "${pre}gfx_p99_ms" "$(kv p99 <<<"$W_INTERNAL")" ms
  fi
  # Frames may have been lost between two polls. summarise leaves an invalid run out.
  if [ "${W_SUSPECT:-0}" != 0 ]; then emit "$app" "$run" "$sc" "${pre}invalid" lost-frames text; fi
  # More uncertainty than the tolerance of a rest (60 ms) cannot be trusted.
  if [ -n "${W_CLOCK_ERR:-}" ] && awk -v e="$W_CLOCK_ERR" 'BEGIN { exit !(e > 60) }'; then
    emit "$app" "$run" "$sc" "${pre}invalid" clock-uncertain text
  fi
}
# Memory, read between windows only, since meminfo runs code in the app. Fails when the app is gone.
# A missing row is left out, not recorded as 0.
read_memory() {
  local app="$1" run="$2" sc="$3" mem pid gpu
  mem="$(adb shell dumpsys meminfo "$pkg")" || { echo "error: dumpsys meminfo failed" >&2; return 1; }
  if ! meminfo_has_process <<<"$mem"; then
    echo "error: $pkg is not running; no memory reading" >&2
    return 1
  fi
  pid="$(app_pid)"
  gpu=""
  if [ -n "$pid" ]; then
    gpu="$(adb shell dumpsys gpu --gpumem)" || { echo "error: dumpsys gpu failed" >&2; return 1; }
    gpu="$(parse_gpu_mem "$pid" <<<"$gpu")"
  fi
  emit "$app" "$run" "$sc" pss_kb "$(parse_pss <<<"$mem")" kb
  emit "$app" "$run" "$sc" egl_mtrack_kb "$(meminfo_table_kb "EGL mtrack" <<<"$mem")" kb
  emit "$app" "$run" "$sc" gl_mtrack_kb "$(meminfo_table_kb "GL mtrack" <<<"$mem")" kb
  emit "$app" "$run" "$sc" native_heap_kb "$(meminfo_table_kb "Native Heap" <<<"$mem")" kb
  emit "$app" "$run" "$sc" java_heap_kb "$(parse_meminfo_row "Java Heap" <<<"$mem")" kb
  emit "$app" "$run" "$sc" gpu_bytes "$gpu" bytes
}
read_thermal() {
  local out
  out="$(adb shell dumpsys thermalservice)" || out=""
  parse_thermal <<<"$out"
}
read_display() {
  local size density
  size="$(adb shell wm size)" || size=""
  density="$(adb shell wm density)" || density=""
  display_state "$size" "$density"
}
# Reads the run's conditions for the current app into COND, one TSV fragment.
read_conditions() {
  local commit out
  # A downloaded archive has no repository and so no commit to name.
  if commit="$(git -C "$framebind_dir" rev-parse --short HEAD 2>/dev/null)"; then
    if [ -n "$(git -C "$framebind_dir" status --porcelain -- .)" ]; then commit="$commit-dirty"; fi
  else
    commit="no-repository"
  fi
  local model android version filter thermal battery brightness font display theme a11y os_build
  model="$(adb shell getprop ro.product.model | one_line)"
  android="$(adb shell getprop ro.build.version.release | one_line)"
  out="$(adb shell dumpsys package "$pkg")"
  version="$(parse_version_name <<<"$out")"
  out="$(adb shell dumpsys package dexopt)"
  filter="$(parse_compile_filter "$pkg" <<<"$out")"
  thermal="$(read_thermal)"
  out="$(adb shell dumpsys battery)"
  battery="$(parse_battery_state <<<"$out")"
  brightness="mode=$(adb shell settings get system screen_brightness_mode | one_line) value=$(adb shell settings get system screen_brightness | one_line)"
  font="$(adb shell settings get system font_scale | one_line)"
  display="$(read_display)"
  theme="$(adb shell cmd uimode night | one_line)"
  out="$(adb shell dumpsys accessibility)"
  a11y="$(parse_a11y <<<"$out")"
  # A run on another OS build is never judged against this one.
  os_build="$(adb shell getprop ro.build.fingerprint | one_line)"
  COND="$model"$'\t'"$android"$'\t'"$version"$'\t'"$commit"$'\t'"$filter"$'\t'"$thermal"$'\t'"$battery"$'\t'"$brightness"$'\t'"$font"$'\t'"$display"$'\t'"$theme"$'\t'"$a11y"$'\t'"$(date '+%H:%M')"$'\t'"$os_build"
}
# Battery saver slows the phone and turns on by itself at a low level.
check_conditions() {
  local out level saver
  out="$(adb shell dumpsys battery)" || out=""
  level="$(kv level <<<"$(parse_battery_state <<<"$out")")"
  if [ -z "$level" ] || [ "$level" -le 20 ]; then
    echo "error: battery at ${level:-unknown}%; runs need more than 20%" >&2
    return 1
  fi
  saver="$(adb shell settings get global low_power | one_line)" || saver=""
  if [ "$saver" != 0 ]; then
    echo "error: battery saver is on or unreadable (low_power=${saver:-unknown}); runs need it off" >&2
    return 1
  fi
}
# Waits up to 5 minutes for thermal status 0.
wait_cool() {
  local i t
  for ((i = 0; i < 21; i++)); do
    t="$(read_thermal)"
    if [ -z "$t" ]; then
      echo "error: could not read the thermal status (dumpsys thermalservice)" >&2
      exit 1
    fi
    if [ "$t" = 0 ]; then return 0; fi
    echo "thermal status $t; waiting for it to fall" >&2
    sleep 15
  done
  echo "error: the phone stayed above thermal status 0 for 5 minutes" >&2
  exit 1
}

use_app() {
  CUR_APP="$1"
  pkg="$(app_pkg "$1")"
}
# Cold start. Sets LAUNCH ("TotalTime WaitTime") and CUR_LAYER. Extra arguments go to am start.
launch_app() {
  local out t0=""
  adb shell am force-stop "$pkg"
  sleep 2
  if [ "$CUR_APP" = gallery ] && [ -n "$GALLERY_STAGE" ]; then
    t0="$(adb shell "date '+%m-%d %H:%M:%S.000'" | tr -d '\r')"
  fi
  out="$(adb shell am start -W -n "$pkg/$(app_activity "$CUR_APP")" "$@")" || { echo "error: am start failed" >&2; return 1; }
  check_stage_applied "$t0" || return 1
  LAUNCH="$(parse_am_start <<<"$out")"
  CUR_LAYER="$(app_layer "$CUR_APP")" || return 1
}
# Stops a gallery arm whose renderer switch the host ignored (`warning=RendererProp` in the log
# since $1), so that it records no rows as if the switch had applied.
check_stage_applied() {
  local log
  if [ "$CUR_APP" != gallery ] || [ -z "$GALLERY_STAGE" ]; then return 0; fi
  log="$(adb logcat -d -T "$1" -s Framebind:I)" || log=""
  if grep -q 'warning=RendererProp' <<<"$log"; then
    echo "error: the gallery ignored its renderer switch $GALLERY_STAGE (warning=RendererProp); this arm records no rows" >&2
    return 1
  fi
}
# Launch, List, three flings, Back: the app on its home screen with the List page freed.
reach_settled() {
  launch_app || return 1
  wait_quiet "$CUR_LAYER" || return 1
  open_page List || return 1
  fling || return 1
  sleep 3
  fling || return 1
  sleep 3
  fling || return 1
  wait_quiet "$CUR_LAYER" || return 1
  key_back || return 1
  wait_quiet "$CUR_LAYER" || return 1
  sleep 3
}
no_input() { :; }
scenario_launch() {
  local app="$1" run="$2"
  launch_app || return 1
  emit "$app" "$run" launch startup_total_ms "${LAUNCH% *}" ms
  emit "$app" "$run" launch startup_wait_ms "${LAUNCH#* }" ms
  sleep 2
  read_memory "$app" "$run" launch || return 1
}
scenario_settled() {
  reach_settled || return 1
  read_memory "$1" "$2" settled || return 1
}
scenario_rest() {
  reach_settled || return 1
  frame_window "$1" "$CUR_LAYER" 60 no_input 0 || return 1
  emit_window "$1" "$2" rest ""
  read_memory "$1" "$2" rest || return 1
}
scenario_background() {
  reach_settled || return 1
  key_home || return 1
  sleep 10
  read_memory "$1" "$2" background || return 1
  # meminfo ran code in the app: let it go quiet before the CPU window.
  sleep 5
  frame_window "$1" "$CUR_LAYER" 30 no_input 0 || return 1
  emit_window "$1" "$2" background ""
}

# The wait is past the gallery's own clean-up after a move to the background.
RETURN_AWAY_S=10
RETURN_POLLS=10
# Finds the first frame the running app presented at or after $1 (ns on SurfaceFlinger's clock) and
# sets CUR_LAYER and RETURN_INFO. A new surface can have a new layer id, so it is looked up again.
# Not for a command substitution, which would lose CUR_LAYER.
RETURN_INFO=""
return_first_frame() {
  local i layer out info
  for ((i = 0; i < RETURN_POLLS; i++)); do
    layer="$(app_layer "$CUR_APP")" || return 1
    out="$(poll_latency "$layer")" || { echo "error: --latency poll failed" >&2; return 1; }
    info="$(first_frame_after "$1" <<<"$out")"
    if [ "$(kv first <<<"$info")" != NA ]; then
      CUR_LAYER="$layer"
      RETURN_INFO="$info"
      return 0
    fi
    sleep "$POLL_S"
  done
  echo "error: no frame was presented in $RETURN_POLLS polls after the return" >&2
  return 1
}
# The rows of one return. A start that is not HOT, or a rolled ring, makes the run invalid.
emit_return() {
  local app="$1" run="$2" sc="$3" total="$4" state="$5" cmd_ms="$6" first_ms="$7" rolled="$8"
  emit "$app" "$run" "$sc" return_first_frame_ms "$first_ms" ms
  emit "$app" "$run" "$sc" return_total_ms "$total" ms
  emit "$app" "$run" "$sc" return_command_ms "$cmd_ms" ms
  emit "$app" "$run" "$sc" return_launch_state "$state" text
  if [ "$state" != HOT ]; then emit "$app" "$run" "$sc" invalid return-not-hot text; fi
  if [ "$rolled" = 1 ]; then emit "$app" "$run" "$sc" invalid return-ring-full text; fi
}
# One adb call reads /proc/uptime on both sides of the start, so the adb round trip stays outside
# the measure.
scenario_return() {
  local app="$1" run="$2" page="$3" out parsed total state t0 t1 first_ms="" cmd_ms="" rolled=0
  if [ "$page" != list ]; then
    echo "error: return:$page is not a return page (return:list)" >&2
    return 1
  fi
  launch_app || return 1
  wait_quiet "$CUR_LAYER" || return 1
  open_page List || return 1
  key_home || return 1
  sleep "$RETURN_AWAY_S"
  out="$(adb shell "cat /proc/uptime; am start -W -n $pkg/$(app_activity "$CUR_APP"); cat /proc/uptime")" || { echo "error: the return start failed" >&2; return 1; }
  parsed="$(parse_am_start <<<"$out")"
  if [ -z "$parsed" ]; then
    echo "error: am start printed no TotalTime or WaitTime for the return" >&2
    return 1
  fi
  total="${parsed%% *}"
  state="$(parse_launch_state <<<"$out")"
  if [ -n "$CLOCK_OFFSET" ]; then
    t0="$(uptime_ns "$CLOCK_OFFSET" <<<"$out")"
    t1="$(uptime_ns_last "$CLOCK_OFFSET" <<<"$out")"
    return_first_frame "$t0" || return 1
    first_ms="$(return_ms "$(kv first <<<"$RETURN_INFO")" "$t0")"
    cmd_ms="$(return_ms "$t1" "$t0")"
    rolled="$(kv rolled <<<"$RETURN_INFO")"
  else
    echo "warning: no clock offset; the first frame after the return is not placed" >&2
  fi
  emit_return "$app" "$run" "return:$page" "$total" "$state" "$cmd_ms" "$first_ms" "$rolled"
  wait_quiet "$CUR_LAYER" || return 1
  check_shown "List page after the return" "Row 3" || return 1
}

# Ten flings 4 s apart. A twin's fling runs up to about 2.8 s and needs a rest after it.
input_list() {
  local i
  for ((i = 0; i < 10; i++)); do
    at_offset $((i * 4))
    fling || return 1
  done
}
# Forward on the even ones, back on the odd, so the feed stays in range.
input_feed() {
  local i
  for ((i = 0; i < 10; i++)); do
    at_offset $((i * 4))
    if [ $((i % 2)) -eq 0 ]; then fling_feed || return 1; else fling_feed_back || return 1; fi
  done
}
# The List's swipe forward on the even ones, its reverse on the odd, so the photos stay in range.
input_images() {
  local i
  for ((i = 0; i < 10; i++)); do
    at_offset $((i * 4))
    if [ $((i % 2)) -eq 0 ]; then fling || return 1; else fling_down || return 1; fi
  done
}
# Pulls at the top of the list, from 30% to 70% of the height over 400 ms, more than twice what
# starts a refresh.
REFRESH_FROM_PERCENT=30
REFRESH_TO_PERCENT=70
REFRESH_PULL_MS=400
input_refresh() {
  local i x="$((SCREEN_W / 2))"
  for ((i = 0; i < 10; i++)); do
    at_offset $((i * 4))
    drag "$x" "$((SCREEN_H * REFRESH_FROM_PERCENT / 100))" "$x" "$((SCREEN_H * REFRESH_TO_PERCENT / 100))" "$REFRESH_PULL_MS" || return 1
  done
}
input_list_second() {
  at_offset 0
  tap_label "Row 3" || return 1
  at_offset 2
  xy_of "Row 4" || return 1
  swipe_right "$XY_Y"
}
input_gestures() {
  local i x y
  for ((i = 0; i < 5; i++)); do
    at_offset "$i"
    tap_label Tap || return 1
  done
  at_offset 5
  xy_of "press and hold here" || return 1
  hold "$XY_X" "$XY_Y" 1000 || return 1
  xy_of "Drag me anywhere" || return 1
  x="$XY_X" y="$XY_Y"
  for i in 8 11 14; do
    at_offset "$i"
    drag "$x" "$y" $((x + 300)) $((y + 300)) 300 || return 1
  done
}
input_motion() {
  local i
  for i in 0 2 4 6 8; do
    at_offset "$i"
    tap_label Toggle || return 1
  done
  for i in 10 12 14 16 18; do
    at_offset "$i"
    tap_label Run || return 1
  done
}
# The push is inside the window, since opening the page shapes every script.
input_text() {
  at_offset 0
  tap_label Text || return 1
  at_offset 3
  fling || return 1
  at_offset 6
  fling || return 1
  at_offset 9
  fling_down || return 1
  at_offset 12
  fling_down
}
# A single-line field runs its IME action (Next, Done) on Enter.
input_fields() {
  at_offset 0
  tap_label "$FIELDS_NAME" || return 1
  sleep 1
  type_text "$SAMPLE_NAME" || return 1
  key_enter || return 1
  type_text "$SAMPLE_EMAIL" || return 1
  key_enter || return 1
  type_text "$SAMPLE_PASSWORD" || return 1
  key_enter || return 1
  at_offset 12
  tap_label "$FIELDS_NOTE" || return 1
  sleep 1
  type_text "$SAMPLE_NOTE"
}
input_plugins() {
  at_offset 0
  tap_label "Device info" || return 1
  at_offset 2
  tap_label Fail || return 1
  at_offset 4
  tap_label "Slow (5 s)" || return 1
  at_offset 6
  tap_label Cancel
}
input_drawing() {
  local i
  for i in 0 2 4 6 8; do
    at_offset "$i"
    tap_label "New data" || return 1
  done
  at_offset 10
  fling
}
input_widgets() {
  local i x y
  at_offset 0
  tap_label Add || return 1
  at_offset 1
  tap_label Edit || return 1
  at_offset 2
  tap_label Delete || return 1
  for i in 3 4 5 6; do
    at_offset "$i"
    tap_label Step || return 1
  done
  at_offset 7
  tap_label Spinner || return 1
  at_offset 12
  tap_label Spinner || return 1
  at_offset 13
  tap_label Unknown || return 1
  at_offset 18
  tap_label Step || return 1
  at_offset 19
  tap_label "Open dialog" || return 1
  at_offset 20
  read -r x y <<<"$DIALOG_DELETE_XY"
  do_tap "$x" "$y" || return 1
  at_offset 25
  tap_label "Show snackbar"
}
# Finds the dialog's Delete before the window: opens the dialog, takes the Delete that is not the
# page's own icon button, and closes it with Back.
prepare_widgets() {
  local xml page_xy all
  resolve_labels Add Edit Delete Step Spinner Unknown "Open dialog" "Show snackbar" || return 1
  page_xy="$(label_xy Delete)" || return 1
  tap_label "Open dialog" || return 1
  wait_quiet "$CUR_LAYER" || return 1
  xml="$(ui_dump)" || return 1
  all="$(parse_bounds_all Delete <<<"$xml")"
  DIALOG_DELETE_XY="$(awk -v p="$page_xy" '$0 != p { print; exit }' <<<"$all")"
  if [ -z "$DIALOG_DELETE_XY" ]; then
    echo "error: the dialog's Delete button was not found" >&2
    return 1
  fi
  key_back || return 1
  wait_quiet "$CUR_LAYER"
}
# check_shown <what> <label>...: stops unless a UI dump holds a node for each label, matched
# exactly.
check_shown() {
  local what="$1" xml label
  shift
  xml="$(ui_dump)" || return 1
  for label in "$@"; do
    if [ -z "$(parse_bounds "$label" <<<"$xml")" ]; then
      echo "error: the $what is not shown (no '$label' in the UI dump); the app did not open on it" >&2
      return 1
    fi
  done
}
# The lab key that opens the gallery on heavy page $1, or nothing. The twins take `--es open
# <page>`.
page_lab_key() {
  case "$1" in
    feed) echo s2 ;;
    sheets) echo s3 ;;
    sheets-island) echo s9 ;;
    transition) echo s7 ;;
    https) echo https ;;
    images) echo images ;;
  esac
}
# The label of the Lists page's row for page $1 (the `LABEL` of
# crates/framebind-gallery/src/lists/<name>.rs), or nothing.
lists_row_label() {
  case "$1" in
    mixed) echo "Mixed heights" ;;
    refresh) echo "Pull to refresh" ;;
    grid) echo "Grid" ;;
    sections) echo "Sections" ;;
  esac
}
# Launches app $1 on page $2. A twin gets an intent extra, read once at activity start. The
# gallery's heavy pages open through the renderer property and its Lists screens by their labels.
launch_page() {
  if [ "$2" = widgets-stepped ] && [ "$1" = twin ]; then
    launch_app --ez stepped true
  elif { [ "$2" = glass ] || [ -n "$(page_lab_key "$2")$(lists_row_label "$2")" ]; } && [ "$1" != gallery ]; then
    launch_app --es open "$2"
  else
    launch_app
  fi
}
# Opens the Lists page from Home, then the row of page $1.
open_lists_screen() {
  open_page Lists || return 1
  open_page "$(lists_row_label "$1")"
}
# In seconds, after the window and before memory is read.
GLASS_SETTLE_S=5
# The phone's clock before the app started, empty for a twin.
GLASS_SINCE=""
# Launches app $1 on the glass page. The gallery starts in the Soft look, so it is switched to Glass
# on the Lab tab first.
open_glass_page() {
  GLASS_SINCE=""
  if [ "$1" = gallery ]; then GLASS_SINCE="$(adb shell "date '+%m-%d %H:%M:%S.000'" | tr -d '\r')"; fi
  launch_page "$1" glass || return 1
  wait_quiet "$CUR_LAYER" || return 1
  if [ "$1" = gallery ]; then
    open_page Lab || return 1
    open_page Glass || return 1
    open_page Home || return 1
    open_page List || return 1
  fi
  check_page_shown glass
}
# Stops a gallery run that drew solid bars in place of glass. The renderer warns once, so the log is
# read from the app's start.
require_live_glass() {
  local log
  if [ -z "$GLASS_SINCE" ]; then return 0; fi
  log="$(adb logcat -d -T "$GLASS_SINCE" -s Framebind:I)" || { echo "error: could not read the gallery's log" >&2; return 1; }
  if glass_is_live <<<"$log"; then return 0; fi
  echo "error: the gallery drew its glass solid (a warning=Glass line in its log); this run records no rows" >&2
  return 1
}
# Stops unless the screen shows heavy page or Lists screen $1.
check_page_shown() {
  case "$1" in
    feed) check_shown feed "Card 1" ;;
    sheets) check_shown "sheets page" Done ;;
    sheets-island) check_shown "island sheets page" Done ;;
    transition) check_shown feed "Card 1" Open ;;
    images) check_shown "Images page" "$IMAGES_HERO" ;;
    mixed) check_shown "Mixed heights screen" "Note 1" ;;
    refresh) check_shown "Pull to refresh screen" "Row 1" ;;
    # Not "Tile 1" alone: the grid on the Lists page holds tiles 1 to 6.
    grid) check_shown "Grid screen" "Tile 1" "Tile 9" ;;
    sections) check_shown "Sections screen" "Today, 09:00" ;;
    glass) check_shown "glass page" "Row 1" "Earlier today" ;;
  esac
}
# Finds "Done" and, in a second dump with the dialog open, its "Close", which is in another window.
# Taps "Close" to put the page back.
SHEETS_CLOSE_XY=""
prepare_sheets() {
  local xml x y
  resolve_labels Done || return 1
  tap_label Done || return 1
  wait_quiet "$CUR_LAYER" || return 1
  xml="$(ui_dump)" || return 1
  SHEETS_CLOSE_XY="$(parse_bounds Close <<<"$xml")"
  if [ -z "$SHEETS_CLOSE_XY" ]; then
    echo "error: the dialog's Close button was not found" >&2
    return 1
  fi
  read -r x y <<<"$SHEETS_CLOSE_XY"
  do_tap "$x" "$y" || return 1
  wait_quiet "$CUR_LAYER"
}
# Ten cycles 4 s apart: Done, 2 s, Close, 2 s.
input_sheets() {
  local i x y
  read -r x y <<<"$SHEETS_CLOSE_XY"
  for ((i = 0; i < 10; i++)); do
    at_offset $((i * 4))
    tap_label Done || return 1
    at_offset $((i * 4 + 2))
    do_tap "$x" "$y" || return 1
  done
}
# Finds the first "Open" and runs one cycle before the window, to check that Back returns to the
# feed. Inside the window only the focus can be checked.
prepare_transition() {
  resolve_labels Open || return 1
  tap_label Open || return 1
  wait_quiet "$CUR_LAYER" || return 1
  key_back || return 1
  wait_quiet "$CUR_LAYER" || return 1
  check_shown feed "Card 1"
}
# Ten cycles 4 s apart: the first "Open", 2 s, Back, 2 s.
input_transition() {
  local i
  for ((i = 0; i < 10; i++)); do
    at_offset $((i * 4))
    tap_label Open || return 1
    at_offset $((i * 4 + 2))
    key_back || return 1
  done
}
# One line per page: the label that opens it, the window in seconds, the input, the bursts it
# starts, whether the page draws on its own (self-paced: a tick, a caret, a stepped spinner) and
# whether the window flings.
page_attrs() {
  case "$1" in
    list) echo "List 40 input_list 10 0 1" ;;
    feed) echo "Feed 40 input_feed 10 0 1" ;;
    images) echo "Images 40 input_images 10 0 1" ;;
    mixed) echo "Mixed 40 input_list 10 0 1" ;;
    refresh) echo "Refresh 40 input_refresh 10 1 0" ;;
    grid) echo "Grid 40 input_list 10 0 1" ;;
    sections) echo "Sections 40 input_list 10 0 1" ;;
    glass) echo "Glass 40 input_list 10 0 1" ;;
    sheets) echo "Sheets 40 input_sheets 20 0 0" ;;
    sheets-island) echo "Sheets 40 input_sheets 20 0 0" ;;
    transition) echo "Transition 40 input_transition 20 0 0" ;;
    gestures) echo "Gestures 20 input_gestures 9 0 0" ;;
    motion) echo "Motion 20 input_motion 10 0 0" ;;
    text) echo "Text 15 input_text 5 0 1" ;;
    fields) echo "Fields 25 input_fields 0 1 0" ;;
    plugins) echo "Plugins 20 input_plugins 4 1 0" ;;
    drawing) echo "Drawing 15 input_drawing 6 0 1" ;;
    widgets) echo "Widgets 30 input_widgets 0 0 0" ;;
    widgets-stepped) echo "Widgets 30 input_widgets 0 1 0" ;;
    *)
      echo "error: unknown page '$1'" >&2
      return 1
      ;;
  esac
}
# Launches the app, opens page $3, resolves the labels its input taps and measures one window. The
# List page has a second window, on a fresh page.
scenario_page() {
  local app="$1" run="$2" name="$3" label secs fn bursts selfp flings burst_file
  local attrs
  attrs="$(page_attrs "$name")" || exit 2
  read -r label secs fn bursts selfp flings <<<"$attrs"
  if [ "$name" = glass ]; then
    open_glass_page "$app" || return 1
  else
    launch_page "$app" "$name" || return 1
    wait_quiet "$CUR_LAYER" || return 1
  fi
  if [ "$name" = glass ]; then
    true
  elif [ "$name" = text ]; then
    resolve_labels Text || return 1
  elif [ -n "$(page_lab_key "$name")" ]; then
    check_page_shown "$name" || return 1
  elif [ -n "$(lists_row_label "$name")" ]; then
    if [ "$app" = gallery ]; then open_lists_screen "$name" || return 1; fi
    check_page_shown "$name" || return 1
  else
    open_page "$label" || return 1
  fi
  case "$name" in
    gestures) resolve_labels Tap "press and hold here" "Drag me anywhere" ;;
    motion) resolve_labels Toggle Run ;;
    fields) resolve_labels "$FIELDS_NAME" "$FIELDS_NOTE" ;;
    plugins) resolve_labels "Device info" Fail "Slow (5 s)" Cancel ;;
    drawing) resolve_labels "New data" ;;
    widgets | widgets-stepped) prepare_widgets ;;
    sheets | sheets-island) prepare_sheets ;;
    transition) prepare_transition ;;
    *) true ;;
  esac || return 1
  # Keeps the dump's aftermath out of the window.
  wait_quiet "$CUR_LAYER" || return 1
  W_SELF_PACED="$selfp" W_FLINGS="$flings"
  if [ "$name" = transition ]; then
    burst_file="$(burst_frames_file "$app" "$run")"
    frame_window "$app" "$CUR_LAYER" "$secs" "$fn" "$bursts" "$burst_file" "push pop" || return 1
    # The last Back is checked outside the window. A run that stops here records no rows and keeps
    # no frames file.
    if ! { wait_quiet "$CUR_LAYER" && check_shown feed "Card 1"; }; then
      rm -f "$burst_file"
      return 1
    fi
    save_burst_summary "$app" "$run" "$burst_file"
  else
    frame_window "$app" "$CUR_LAYER" "$secs" "$fn" "$bursts" || return 1
  fi
  if [ "$name" = glass ]; then require_live_glass || return 1; fi
  emit_window "$app" "$run" "page:$name" ""
  if [ "$name" = glass ]; then
    wait_quiet "$CUR_LAYER" || return 1
    sleep "$GLASS_SETTLE_S"
    read_memory "$app" "$run" page:glass || return 1
  fi
  if [ "$name" = list ]; then
    wait_quiet "$CUR_LAYER" || return 1
    key_back || return 1
    wait_quiet "$CUR_LAYER" || return 1
    open_page List || return 1
    resolve_labels "Row 3" "Row 4" || return 1
    wait_quiet "$CUR_LAYER" || return 1
    # Taps a row and swipes one, with no fling.
    W_FLINGS=0
    frame_window "$app" "$CUR_LAYER" 10 input_list_second 2 || return 1
    emit_window "$app" "$run" "page:$name" w2_
  fi
  W_SELF_PACED=0 W_FLINGS=0
}
# The invocation's start time, which keeps the frames of two invocations apart, or nothing.
invocation_stamp() {
  echo "${INVOCATION%%-*}"
}
# The frame rows file of app $1's run $2, beside the raw file.
burst_frames_file() {
  local stamp
  stamp="$(invocation_stamp)"
  echo "${RAW%.tsv}-frames-${stamp:+$stamp-}$1-run$2.tsv"
}
# Prints the summary of the frame rows file $3 and appends it to <raw>-bursts.txt.
save_burst_summary() {
  local line stamp
  stamp="$(invocation_stamp)"
  line="$1 run $2${stamp:+ invocation=$stamp} $(burst_summary "$3" push pop)"
  echo "bursts: $line" >&2
  echo "$line" >>"${RAW%.tsv}-bursts.txt"
}

HTTPS_SIZES="1mib 32mib"
# Both apps wait this long between a tap and the first timed request, so that the press feedback,
# which keeps the CPU clock up, ends first. Samples taken in it would see no request.
HTTPS_START_WAIT_S=1.5
# PSS samples are taken back to back, with a UI dump after every third to see whether the run ended.
HTTPS_MAX_SAMPLES=540
HTTPS_DUMP_EVERY=3
# The wait after the last run, before the settled memory reading.
HTTPS_SETTLE_S=5
# The label of the button that runs size $1.
https_button() {
  case "$1" in
    1mib) echo "Run 1 MiB" ;;
    32mib) echo "Run 32 MiB" ;;
  esac
}
# The run line of size $1 from a UI dump: the first text or content description that starts with
# "https size=<size> ". The gallery puts a text's words in its content description, Compose in its
# text.
parse_https_line() {
  tr '>' '\n' | awk -v size="$1" '
    function attr(line, name,   i, rest, j) {
      i = index(line, " " name "=\"")
      if (i == 0) return ""
      rest = substr(line, i + length(name) + 3)
      j = index(rest, "\"")
      return substr(rest, 1, j - 1)
    }
    {
      for (n = 1; n <= 2; n++) {
        v = attr($0, n == 1 ? "text" : "content-desc")
        if (index(v, "https size=" size " ") == 1) { print v; exit }
      }
    }'
}
# Whether run line $1 is of a finished or a failed run.
https_line_final() {
  case "$1" in *" median_us="* | *" failed="*) return 0 ;; esac
  return 1
}
# https_run_size <app> <size> <run>: taps the size's button, samples PSS until its line holds a
# result and emits the rows. The button's place comes from a fresh dump, since a finished line wraps
# and moves the buttons below it.
https_run_size() {
  local app="$1" size="$2" run="$3" i k mem pss peak="" xml line="" label
  label="$(https_button "$size")"
  resolve_labels "$label" || return 1
  tap_label "$label" || return 1
  sleep "$HTTPS_START_WAIT_S"
  for ((i = 1; i <= HTTPS_MAX_SAMPLES; i++)); do
    mem="$(adb shell dumpsys meminfo "$pkg")" || { echo "error: dumpsys meminfo failed" >&2; return 1; }
    pss="$(parse_pss <<<"$mem")"
    if [ -n "$pss" ] && { [ -z "$peak" ] || [ "$pss" -gt "$peak" ]; }; then peak="$pss"; fi
    if [ $((i % HTTPS_DUMP_EVERY)) -ne 0 ]; then continue; fi
    xml="$(ui_dump)" || return 1
    line="$(parse_https_line "$size" <<<"$xml")"
    if https_line_final "$line"; then break; fi
  done
  case "$line" in
    *" failed="*) echo "error: the $size run failed ($line)" >&2; return 1 ;;
    *" median_us="*) ;;
    *) echo "error: no result for the $size run after $HTTPS_MAX_SAMPLES samples" >&2; return 1 ;;
  esac
  for k in median_us min_us max_us requests body_bytes; do
    emit "$app" "$run" page:https "https_${size}_$k" "$(kv "$k" <<<"$line")" "$(https_unit "$k")"
  done
  emit "$app" "$run" page:https "https_${size}_pss_peak_kb" "$peak" kb
}
# The unit of run line key $1.
https_unit() {
  case "$1" in
    *_us) echo us ;;
    body_bytes) echo bytes ;;
    *) echo count ;;
  esac
}
scenario_https() {
  local app="$1" run="$2" size
  launch_page "$app" https || return 1
  wait_quiet "$CUR_LAYER" || return 1
  resolve_labels "Run 1 MiB" "Run 32 MiB" || return 1
  for size in $HTTPS_SIZES; do
    https_run_size "$app" "$size" "$run" || return 1
  done
  sleep "$HTTPS_SETTLE_S"
  read_memory "$app" "$run" page:https || return 1
}

# The gallery's frame report (report=1) is the only source of its GPU time, and its timestamps cost
# the gallery time that a twin does not pay. So the property is set before every launch of the
# gallery, to report=1 in the -gpu scenarios and to report=0 in all others.
RENDERER_PROP="debug.framebind.renderer"
RENDERER_PROP_SET=0
# Whether a run of the scenarios $1 sets the property: any that drives the phone with the gallery.
uses_renderer_prop() {
  if [ "$1" = size ]; then return 1; fi
  case " $APPS " in *" gallery "*) return 0 ;; esac
  return 1
}
# The renderer value of the gallery in scenario $1: the frame report, and a heavy page's lab key.
gallery_report_value() {
  case "$1" in
    page:list-gpu | page:glass-gpu) echo "report=1${GALLERY_STAGE:+,$GALLERY_STAGE}" ;;
    page:feed | page:sheets | page:sheets-island | page:transition | page:https | page:images) echo "report=0,open=$(page_lab_key "${1#page:}")${GALLERY_STAGE:+,$GALLERY_STAGE}" ;;
    *) echo "report=0${GALLERY_STAGE:+,$GALLERY_STAGE}" ;;
  esac
}
# As MAX_PROP_BYTES in battery-ab-device.sh.
MAX_RENDERER_PROP_BYTES=91
# A value left by an earlier run would change what the gallery runs with, and clearing it would
# erase somebody's setting.
check_renderer_prop_free() {
  local got
  got="$(adb shell getprop "$RENDERER_PROP" | tr -d '\r')" || { echo "error: could not read $RENDERER_PROP" >&2; return 1; }
  if [ -n "$got" ]; then
    echo "error: $RENDERER_PROP holds a value ($got), left by an earlier session; clear it first ($(manual_setprop_command "$RENDERER_PROP" ""))" >&2
    return 1
  fi
}
# Sets the property to $1. The flag goes up first, so an exit before the read-back still clears it.
set_renderer_report() {
  local got
  if [ "${#1}" -gt "$MAX_RENDERER_PROP_BYTES" ]; then
    echo "error: the $RENDERER_PROP value is longer than $MAX_RENDERER_PROP_BYTES bytes" >&2
    return 1
  fi
  RENDERER_PROP_SET=1
  adb shell setprop "$RENDERER_PROP" "$1" || { echo "error: could not set $RENDERER_PROP" >&2; return 1; }
  got="$(adb shell getprop "$RENDERER_PROP" | tr -d '\r')" || got=""
  if [ "$got" != "$1" ]; then
    echo "error: $RENDERER_PROP did not take the value $1" >&2
    return 1
  fi
}
# The flag drops only when the property reads back empty.
clear_renderer_prop() {
  local got
  adb shell setprop "$RENDERER_PROP" "''" || { echo "error: could not clear $RENDERER_PROP" >&2; return 1; }
  got="$(adb shell getprop "$RENDERER_PROP" | tr -d '\r')" || got="?"
  if [ -n "$got" ]; then
    echo "error: $RENDERER_PROP still holds a value after clearing it" >&2
    return 1
  fi
  RENDERER_PROP_SET=0
}
# The GPU rows of a window: its frames and the sample count as information, the percentiles in ms,
# and on the glass page the glass pass alone.
emit_gpu() {
  local app="$1" run="$2" sc="$3" k
  emit "$app" "$run" "$sc" frames "$(kv frames <<<"$W_FRAMES")" count
  emit "$app" "$run" "$sc" gpu_samples "$(kv samples <<<"$W_GPU")" count
  for k in p50 p90 p99; do emit "$app" "$run" "$sc" "gpu_${k}_ms" "$(kv "gpu_$k" <<<"$W_GPU")" ms; done
  for k in p50 p90 p99; do emit "$app" "$run" "$sc" "glass_gpu_${k}_ms" "$(kv "glass_gpu_$k" <<<"$W_GPU")" ms; done
}
# The flings of page $3 (list or glass) with GPU time per frame in place of the CPU and frame rows.
scenario_gpu() {
  local app="$1" run="$2" name="$3" attrs label secs fn bursts
  attrs="$(page_attrs "$name")" || exit 2
  read -r label secs fn bursts _ _ <<<"$attrs"
  if [ "$name" = glass ]; then
    open_glass_page "$app" || return 1
  else
    launch_app || return 1
    wait_quiet "$CUR_LAYER" || return 1
    open_page "$label" || return 1
  fi
  wait_quiet "$CUR_LAYER" || return 1
  frame_window "$app" "$CUR_LAYER" "$secs" "$fn" "$bursts" || return 1
  if [ "$app" = gallery ] && [ "$(kv samples <<<"$W_GPU")" = 0 ]; then
    echo "warning: no report line with a GPU time in the window; the gallery gives no GPU rows (frame_stats is off, or the device gave no GPU time)" >&2
  elif [ -z "$W_GPU" ]; then
    echo "warning: gfxinfo printed no GPU percentile line for $pkg; no GPU rows" >&2
  fi
  if [ "$name" = glass ]; then require_live_glass || return 1; fi
  emit_gpu "$app" "$run" "page:$name-gpu"
}
# "<total mAh> <cpu mAh>" used between two readings of parse_battery_mah: $2 minus $1, which is
# empty when the UID had no line yet. Fails without an after reading, or when a difference is
# negative: the statistics were reset in between.
battery_mah_diff() {
  if [ -z "$2" ]; then
    echo "error: no batterystats line for the app's UID after the window" >&2
    return 1
  fi
  awk -v b="${1:-0 0}" -v a="$2" 'BEGIN {
    split(b, x, " "); split(a, y, " ")
    if (x[2] == "NA") x[2] = 0
    t = y[1] - x[1]; c = (y[2] == "NA") ? "NA" : y[2] - x[2]
    if (t < 0 || (c != "NA" && c < 0)) exit 1
    print t, c }' || {
    echo "error: the battery use fell during the window (before: ${1:-none}, after: $2); the phone's battery statistics were reset in between (for example by a full charge), so this run has no row" >&2
    return 1
  }
}
POWERSTATS_SERVICE="android.hardware.power.stats.IPowerStats/default"
# Whether the phone has the power-sensor service. Reading it changes nothing.
has_powerstats() {
  local out
  out="$(adb shell dumpsys -l)" || return 1
  grep -qF "$POWERSTATS_SERVICE" <<<"$(tr -d '\r' <<<"$out")"
}
# Saves the service's output to file $1 as it is.
save_powerstats() {
  local out
  out="$(adb shell dumpsys "$POWERSTATS_SERVICE")" || return 1
  printf '%s\n' "$out" >"$1"
}
# One minute of List flings and one at rest, then the app's estimated use from batterystats. It
# counts only while the phone believes it is on battery, so the charging state is faked off for the
# window and restored on any exit. On Android 16 the app's lines lack the screen's share.
BATTERY_UNPLUGGED=0
scenario_battery() {
  local app="$1" run="$2" i out uid before after mah ps=""
  out="$(adb shell dumpsys package "$pkg")" || return 1
  uid="$(parse_uid <<<"$out")"
  BATTERY_UNPLUGGED=1
  adb shell dumpsys battery unplug || return 1
  out="$(adb shell dumpsys batterystats --charged "$pkg")" || return 1
  before="$(parse_battery_mah "$uid" <<<"$out")"
  if has_powerstats; then
    ps="$(raw_file battery)"
    ps="${ps%.tsv}-powerstats-$app-run$run"
    save_powerstats "$ps-before.txt" || true # a phone may refuse the dump; the run goes on
  fi
  launch_app || return 1
  wait_quiet "$CUR_LAYER" || return 1
  open_page List || return 1
  WIN_START="$(now_s)"
  for ((i = 0; i < 20; i++)); do
    at_offset $((i * 3))
    fling || return 1
  done
  at_offset 120
  out="$(adb shell dumpsys batterystats --charged "$pkg")" || return 1
  after="$(parse_battery_mah "$uid" <<<"$out")"
  if [ -n "$ps" ]; then save_powerstats "$ps-after.txt" || true; fi
  adb shell dumpsys battery reset || return 1
  BATTERY_UNPLUGGED=0
  mah="$(battery_mah_diff "$before" "$after")" || return 1
  emit "$app" "$run" battery battery_mah "${mah% *}" mAh
  emit "$app" "$run" battery battery_cpu_mah "${mah#* }" mAh
}
# The APK for one phone (arm64-v8a), split by part. Needs no device.
scenario_size() {
  local app="$1" run="$2" apk bytes listing sizes
  apk="$(app_apk "$app" "$VARIANT")"
  bytes="$(wc -c <"$apk" | tr -d ' ')"
  listing="$(unzip -lv "$apk")"
  sizes="$(apk_one_abi_bytes "$bytes" arm64-v8a <<<"$listing")"
  emit "$app" "$run" size size_total_bytes "$(kv total <<<"$sizes")" bytes
  emit "$app" "$run" size size_lib_bytes "$(kv lib <<<"$sizes")" bytes
  emit "$app" "$run" size size_lib_uncompressed_bytes "$(kv lib_uncompressed <<<"$sizes")" bytes
  emit "$app" "$run" size size_dex_bytes "$(kv dex <<<"$sizes")" bytes
  emit "$app" "$run" size size_res_bytes "$(kv res <<<"$sizes")" bytes
}

RUN_STARTED=0
TIMESTATS_ON=0
TIMESTATS_WAS_OFF=1
APPS="gallery twin"
# The renderer switch of the gallery's arm, empty for none.
GALLERY_STAGE=""
# HERO_LABEL of crates/framebind-gallery/src/images/photos.rs.
IMAGES_HERO="Mountain by a lake"
# Whether $1 is a gallery arm's renderer switch: one `<key>=<value>` of lower-case letters, digits
# and `_`, whose key is not open or report, which the script sets itself.
gallery_stage_ok() {
  local key="${1%%=*}" value="${1#*=}"
  case "$1" in *=*=* | *[!a-z0-9_=]* | '') return 1 ;; *=*) ;; *) return 1 ;; esac
  case "$key" in '' | open | report) return 1 ;; esac
  [ -n "$value" ]
}
# Splits the --apps value $1 into APPS and GALLERY_STAGE.
parse_apps() {
  local entry list="" galleries=0
  GALLERY_STAGE=""
  for entry in $(tr ',' ' ' <<<"$1"); do
    case "$entry" in
      gallery:*)
        if ! gallery_stage_ok "${entry#gallery:}"; then
          echo "error: '$entry' is not a gallery arm; write gallery:<key>=<value> with lower-case letters, digits and _ (not open or report)" >&2
          return 1
        fi
        GALLERY_STAGE="${entry#gallery:}"
        entry=gallery
        ;;
    esac
    if [ "$entry" = gallery ]; then galleries=$((galleries + 1)); fi
    list="$list${list:+ }$entry"
  done
  if [ "$galleries" -gt 1 ]; then
    echo "error: name the gallery once in --apps (one arm a run; run the other arm on its own)" >&2
    return 1
  fi
  APPS="$list"
}
# Stops unless the gallery's renderer value of every scenario of $1 fits the property.
check_stage_fits() {
  local sc value
  if [ -z "$GALLERY_STAGE" ]; then return 0; fi
  for sc in $1; do
    value="$(gallery_report_value "$sc")"
    if [ "${#value}" -gt "$MAX_RENDERER_PROP_BYTES" ]; then
      echo "error: the gallery's renderer value for $sc ($value) is longer than $MAX_RENDERER_PROP_BYTES bytes" >&2
      return 1
    fi
  done
}
cleanup() {
  local done_list=""
  if [ "$RUN_STARTED" != 1 ]; then return 0; fi
  RUN_STARTED=0
  if [ -n "$WINDOW_BG" ]; then kill "$WINDOW_BG" 2>/dev/null || true; fi
  if [ -n "$INPUT_LOG" ]; then rm -f "$INPUT_LOG"; fi
  adb shell rm -f "$UI_DUMP_PATH" >/dev/null 2>&1 || true
  done_list="removed $UI_DUMP_PATH"
  if [ "$TIMESTATS_ON" = 1 ]; then
    if [ "$TIMESTATS_WAS_OFF" = 1 ]; then
      adb shell dumpsys SurfaceFlinger --timestats -disable >/dev/null 2>&1 || true
      done_list="$done_list; timestats disabled"
    else
      done_list="$done_list; timestats left enabled (it held data before the run, so it may have been on)"
    fi
  fi
  if [ "$BATTERY_UNPLUGGED" = 1 ]; then
    adb shell dumpsys battery reset >/dev/null 2>&1 || true
    done_list="$done_list; battery state reset"
  fi
  if [ "$RENDERER_PROP_SET" = 1 ]; then
    if clear_renderer_prop 2>/dev/null; then
      done_list="$done_list; renderer property cleared"
    else
      done_list="$done_list; renderer property NOT cleared (run: $(manual_setprop_command "$RENDERER_PROP" ""))"
    fi
  fi
  if [ "$FRAME_STATS_SET" = 1 ]; then
    if restore_frame_stats 2>/dev/null; then
      done_list="$done_list; frame_stats property restored"
    else
      done_list="$done_list; frame_stats property NOT restored (it was '$FRAME_STATS_BEFORE'; run: $(manual_setprop_command "$FRAME_STATS_PROP" "$FRAME_STATS_BEFORE"))"
    fi
  fi
  adb shell am force-stop "$GALLERY_PKG" >/dev/null 2>&1 || true
  adb shell am force-stop "$TWIN_PKG" >/dev/null 2>&1 || true
  if uses_compose; then
    adb shell am force-stop "$COMPOSE_PKG" >/dev/null 2>&1 || true
    echo "restored: $done_list; both apps and the Compose twin force-stopped" >&2
    return 0
  fi
  if uses_flutter; then
    adb shell am force-stop "$FLUTTER_PKG" >/dev/null 2>&1 || true
    echo "restored: $done_list; both apps and the Flutter twin force-stopped" >&2
    return 0
  fi
  echo "restored: $done_list; both apps force-stopped" >&2
}
# adb honours ANDROID_SERIAL. Without it there must be exactly one device.
check_device() {
  local devices
  devices="$(attached_devices)"
  if [ -z "$devices" ]; then
    echo "error: no device connected" >&2
    exit 1
  fi
  if [ -z "${ANDROID_SERIAL:-}" ] && [ "$(grep -c . <<<"$devices")" -gt 1 ]; then
    echo "error: more than one device attached and ANDROID_SERIAL is not set; with more than one device, ANDROID_SERIAL selects the phone (ANDROID_SERIAL=<serial> scripts/compare.sh ...). Attached:" >&2
    printf '%s\n' "$devices" >&2
    exit 1
  fi
}
scenario_list() {
  case "$1" in
    all) echo "launch settled rest background page:list page:gestures page:motion page:text page:fields page:plugins page:drawing page:widgets page:widgets-stepped size" ;;
    launch | settled | rest | background | battery | size | page:* | return:list) echo "$1" ;;
    *)
      echo "error: unknown scenario '$1'" >&2
      exit 2
      ;;
  esac
}
default_runs() {
  case "$1" in
    launch | return:* | page:https) echo 10 ;;
    battery) echo 3 ;;
    size) echo 1 ;;
    *) echo 5 ;;
  esac
}
# The first 12 hex digits of file $1's SHA-256.
file_sha12() {
  local out
  if command -v shasum >/dev/null 2>&1; then out="$(shasum -a 256 "$1")" || return 1; else out="$(sha256sum "$1")" || return 1; fi
  awk 'NR == 1 { print substr($1, 1, 12) }' <<<"$out"
}
# The apps as given on odd runs and reversed on even ones.
run_order() {
  if [ $(($1 % 2)) -eq 1 ]; then
    awk '{ $1 = $1; print }' <<<"$APPS"
  else
    awk '{ for (i = NF; i >= 1; i--) printf "%s%s", $i, (i > 1 ? " " : "\n") }' <<<"$APPS"
  fi
}
# Sets the renderer property before the gallery's scenario and clears it after, whether the scenario
# succeeded or not.
run_scenario() {
  local sc="$1" app="$2" run="$3" st=0
  if [ "$app" = gallery ]; then set_renderer_report "$(gallery_report_value "$sc")" || return 1; fi
  dispatch_scenario "$sc" "$app" "$run" || st=$?
  if [ "$app" = gallery ]; then clear_renderer_prop || return 1; fi
  if [ "$st" -eq 0 ] && [ "$app" = gallery ] && [ -n "$GALLERY_STAGE" ]; then
    emit "$app" "$run" "$sc" renderer_stage "$GALLERY_STAGE" text
  fi
  return "$st"
}
dispatch_scenario() {
  local sc="$1" app="$2" run="$3"
  case "$sc" in
    launch) scenario_launch "$app" "$run" ;;
    settled) scenario_settled "$app" "$run" ;;
    rest) scenario_rest "$app" "$run" ;;
    background) scenario_background "$app" "$run" ;;
    battery) scenario_battery "$app" "$run" ;;
    page:list-gpu) scenario_gpu "$app" "$run" list ;;
    page:glass-gpu) scenario_gpu "$app" "$run" glass ;;
    page:https) scenario_https "$app" "$run" ;;
    return:*) scenario_return "$app" "$run" "${sc#return:}" ;;
    page:*) scenario_page "$app" "$run" "${sc#page:}" ;;
  esac
}
cmd_run() {
  local scenario="" runs="" compile=1 raw_out="" sc app run n size apk out after
  while [ $# -gt 0 ]; do
    case "$1" in
      --runs) runs="$2"; shift 2 ;;
      --apps) parse_apps "$2" || exit 2; shift 2 ;;
      --variant) VARIANT="$2"; shift 2 ;;
      --no-compile) compile=0; shift ;;
      --raw) raw_out="$2"; shift 2 ;;
      --layer)
        case "$2" in
          gallery=*) LAYER_OVERRIDE_GALLERY="${2#gallery=}" ;;
          twin=*) LAYER_OVERRIDE_TWIN="${2#twin=}" ;;
          compose=*) LAYER_OVERRIDE_COMPOSE="${2#compose=}" ;;
          flutter=*) LAYER_OVERRIDE_FLUTTER="${2#flutter=}" ;;
          *) echo "error: --layer takes gallery=<name>, twin=<name>, compose=<name> or flutter=<name>" >&2; exit 2 ;;
        esac
        shift 2
        ;;
      -*) echo "error: unknown option $1" >&2; exit 2 ;;
      *) scenario="$1"; shift ;;
    esac
  done
  if [ -z "$scenario" ]; then echo "error: run needs a scenario" >&2; exit 2; fi
  case "$VARIANT" in release | debug) ;; *) echo "error: --variant is release or debug" >&2; exit 2 ;; esac
  check_third_app "$(scenario_list "$scenario")" || exit 2
  check_heavy_page_apps "$(scenario_list "$scenario")" || exit 2
  check_stage_fits "$(scenario_list "$scenario")" || exit 2
  for app in $APPS; do
    app_pkg "$app" >/dev/null || exit 2
    apk="$(app_apk "$app" "$VARIANT")"
    if [ ! -f "$apk" ]; then echo "error: $apk not found; build it first" >&2; exit 1; fi
  done
  local scenarios
  scenarios="$(scenario_list "$scenario")"
  INVOCATION="$(date +%Y%m%dT%H%M%S)"
  for app in $APPS; do INVOCATION="$INVOCATION-$app:$(file_sha12 "$(app_apk "$app" "$VARIANT")")" || exit 1; done
  for sc in $scenarios; do
    if ! raw_header_ok "$(raw_file "$sc")"; then
      echo "error: $(raw_file "$sc") has another header (an older compare.sh); pass --raw <new file>" >&2
      exit 1
    fi
  done
  if [ "$scenarios" != size ]; then
    check_device
    if uses_renderer_prop "$scenarios"; then check_renderer_prop_free || exit 1; fi
    RUN_STARTED=1
    trap cleanup EXIT
    trap 'exit 130' INT TERM HUP
    out="$(adb shell wm size)" || out=""
    size="$(parse_size <<<"$out")"
    if [ -z "$size" ]; then echo "error: could not read the screen size (wm size)" >&2; exit 1; fi
    read -r SCREEN_W SCREEN_H <<<"$size"
    CLK_TCK="$(adb shell getconf CLK_TCK | tr -d '\r')" || CLK_TCK=""
    case "$CLK_TCK" in '' | *[!0-9]*) echo "error: could not read CLK_TCK" >&2; exit 1 ;; esac
    check_conditions || exit 1
    for app in $APPS; do
      # A phone may ask on screen to confirm an install, so an app is installed again only when the
      # phone holds another build or the run needs a fresh one (--no-compile).
      if [ "$compile" = 0 ] || ! installed_is "$(app_pkg "$app")" "$(app_apk "$app" "$VARIANT")"; then
        adb install -r "$(app_apk "$app" "$VARIANT")" >/dev/null
      fi
      if [ "$compile" = 1 ]; then
        adb shell cmd package compile -m speed -f "$(app_pkg "$app")" >/dev/null
      fi
    done
    out="$(adb shell dumpsys SurfaceFlinger --timestats -dump)" || out=""
    TIMESTATS_WAS_OFF="$(timestats_off <<<"$out")"
    adb shell dumpsys SurfaceFlinger --timestats -enable >/dev/null
    TIMESTATS_ON=1
    enable_frame_stats || exit 1
  fi
  for sc in $scenarios; do
    RAW="$(raw_file "$sc")"
    mkdir -p "$(dirname "$RAW")"
    if [ ! -s "$RAW" ]; then raw_header >"$RAW"; fi
    n="${runs:-$(default_runs "$sc")}"
    if [ "$sc" = size ]; then n=1; fi
    # Alternating, so that drift hits both alike.
    for ((run = 1; run <= n; run++)); do
      for app in $(run_order "$run"); do
        use_app "$app"
        echo "run $run/$n $app $sc" >&2
        if [ "$sc" = size ]; then
          COND=""
          scenario_size "$app" "$run"
          continue
        fi
        wait_cool
        check_conditions || exit 1
        read_conditions
        CLOCK_OFFSET="$(read_clock_offset)"
        if [ -z "$CLOCK_OFFSET" ]; then echo "warning: no clock offset; this run will be marked invalid" >&2; fi
        if ! run_scenario "$sc" "$app" "$run"; then
          echo "error: $sc failed for $app (run $run)" >&2
          exit 1
        fi
        after="$(read_clock_offset)"
        check_clock "$app" "$run" "$sc" "$CLOCK_OFFSET" "$after"
        emit "$app" "$run" "$sc" thermal_after "$(read_thermal)" status
        adb shell am force-stop "$pkg"
      done
    done
    echo "raw rows: $RAW" >&2
  done
}
cmd_build() {
  local variant=release sdk task
  if [ "${1:-}" = --variant ]; then variant="${2:-}"; fi
  case "$variant" in
    release) task=assembleRelease ;;
    debug) task=assembleDebug ;;
    *) echo "error: --variant is release or debug" >&2; exit 2 ;;
  esac
  if [ -z "${ANDROID_HOME:-}" ] && [ -f "$framebind_dir/android/local.properties" ]; then
    sdk="$(sed -n 's/^sdk\.dir=//p' "$framebind_dir/android/local.properties")"
    if [ -n "$sdk" ]; then export ANDROID_HOME="$sdk"; fi
  fi
  (cd "$framebind_dir/android" && ./gradlew -p ../benchmarks/android-views ":app:$task")
}
# Prints each app's candidate layers and the one the script would read.
cmd_layers() {
  local app out p
  if [ "${1:-}" = --apps ]; then parse_apps "${2:-}" || exit 2; fi
  check_device
  out="$(adb shell dumpsys SurfaceFlinger --list)"
  for app in $APPS; do
    p="$(app_pkg "$app")"
    echo "$app ($p):"
    if [ "$(layer_kind "$app")" = surface ]; then
      parse_surface_layers "$p" <<<"$out" | sed 's/^/  candidate: /'
    else
      parse_layers "$p" <<<"$out" | sed 's/^/  candidate: /'
    fi
    if pick_layer "$p" "$(layer_kind "$app")" <<<"$out" >/dev/null 2>&1; then
      echo "  picked: $(pick_layer "$p" "$(layer_kind "$app")" <<<"$out")"
    else
      echo "  picked: none (pass --layer $app=<name>)"
    fi
  done
}

# `exit 0` runs only when the script is not sourced and `return` fails.
# shellcheck disable=SC2317
if [ "${COMPARE_SOURCE_ONLY:-}" = "1" ]; then return 0 2>/dev/null || exit 0; fi

usage() {
  awk 'NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "${BASH_SOURCE[0]}" >&2
  exit 2
}
cmd="${1:-}"
if [ -z "$cmd" ]; then usage; fi
shift
case "$cmd" in
  build) cmd_build "$@" ;;
  run) cmd_run "$@" ;;
  summarise)
    if [ $# -ne 1 ] || [ ! -f "$1" ]; then usage; fi
    summarise <"$1"
    ;;
  layers) cmd_layers "$@" ;;
  *) usage ;;
esac
