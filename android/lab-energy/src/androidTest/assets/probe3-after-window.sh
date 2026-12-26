# Probe 3, one arm, after the measured window. The caller sets PREFIX, PKG, TRACE_STARTED (1 when
# perfetto started) and MAX_WAIT_S. In order: thermal status, `dumpsys batterystats --checkin`
# kept whole and reduced to the lines of the app's uid, then (only when the trace started) a wait
# for the background trace to end, and the trace copied out and removed.
thermal_status() { grep -m 1 'Thermal Status' "$1" 2>/dev/null | tr -dc '0-9'; }

dumpsys thermalservice 2>&1 | head -n 40 > "$D/$PREFIX-thermal-after.txt"
status="$(thermal_status "$D/$PREFIX-thermal-after.txt")"
echo "thermal_after_found=$([ -n "$status" ] && echo 1 || echo 0)"
[ -z "$status" ] || echo "thermal_after=$status"

# The whole checkin stays in $D, so the filter can be redone on the Mac.
uid="$(tr -dc '0-9' 2> /dev/null < "$D/$PREFIX-uid.txt")"
everything="$D/$PREFIX-bstats-checkin.txt"
dumpsys batterystats --checkin > "$everything" 2>&1
code=$?
echo "bstats_checkin_exit=$code bstats_checkin_bytes=$(bytes "$everything")"
echo "bstats_checkin_refused=$(matches 'denial|denied|not allowed' "$everything")"
: > "$D/$PREFIX-bstats-uid.txt"
if [ -n "$uid" ]; then
  grep -E "^9,$uid,|^9,0,i,uid,$uid," "$everything" > "$D/$PREFIX-bstats-uid.txt" 2> /dev/null
fi
echo "bstats_uid_lines=$(lines "$D/$PREFIX-bstats-uid.txt")"

waited=0
if [ "$TRACE_STARTED" = 1 ]; then
  while pidof perfetto > /dev/null 2>&1 && [ "$waited" -lt "$MAX_WAIT_S" ]; do
    sleep 1
    waited=$((waited + 1))
  done
fi
echo "trace_wait_s=$waited trace_still_running=$(pidof perfetto > /dev/null 2>&1 && echo 1 || echo 0)"
trace="$TRACE_DIR/fb-rails-$PREFIX.perfetto-trace"
cp "$trace" "$D/$PREFIX-rails.perfetto-trace" 2> "$D/$PREFIX-cp-output.txt"
code=$?
echo "cp_exit=$code"
echo "trace_copied_bytes=$(bytes "$D/$PREFIX-rails.perfetto-trace")"
rm -f "$trace"
