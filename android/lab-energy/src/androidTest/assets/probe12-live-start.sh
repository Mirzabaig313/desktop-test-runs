# Probe 12, one round, before the first tap: starts the round's trace in the background the way
# probe 10 starts its source trace (config on stdin, perfetto's own output, which holds its pid, in
# a file on /sdcard). The caller sets PREFIX (the round: `arm-01-r03`), PKG and LIVE_MS (a bound; the
# round stops the trace itself). The trace and the pid file carry probe 7's names
# (`fb-task-$PREFIX.perfetto-trace`, `$PREFIX-task-pid.txt`), so probe7-task-stop.sh and
# probe7-task-copy.sh end it and copy it out as `$PREFIX-task.perfetto-trace`. Waits a second for
# ftrace to start, then records the app's process id in `$PREFIX-app-pid.txt`.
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
