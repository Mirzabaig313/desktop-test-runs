# Starts one round's trace before the first tap, under probe 7's file names, and records the app's
# pid.
trace="$TRACE_DIR/fb-task-$PREFIX.perfetto-trace"
rm -f "$trace"
LIVE_DURATION_MS="$LIVE_MS"
live_config | perfetto --background --txt -c - -o "$trace" > "$D/$PREFIX-task-start.txt" 2>&1
code=$?
head -n 1 "$D/$PREFIX-task-start.txt" | tr -dc '0-9' > "$D/$PREFIX-task-pid.txt"
echo "live_start_exit=$code live_start_output_bytes=$(bytes "$D/$PREFIX-task-start.txt")"
echo "live_pid_found=$([ -s "$D/$PREFIX-task-pid.txt" ] && echo 1 || echo 0)"
sleep 1
pidof "$PKG" > "$D/$PREFIX-app-pid.txt" 2> /dev/null
echo "app_pid_found=$([ -s "$D/$PREFIX-app-pid.txt" ] && echo 1 || echo 0)"
