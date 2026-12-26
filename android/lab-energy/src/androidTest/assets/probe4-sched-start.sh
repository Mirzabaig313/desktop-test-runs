# Probe 4, one arm, after probe3-before-window.sh (which started the rails trace and waited): the
# caller sets PREFIX, PKG and SCHED_MS (the window plus a margin). Starts the scheduling trace in
# the background the same way as the rails trace (config on stdin, perfetto's own output in a file
# on /sdcard, the trace in the trace folder), waits a second for ftrace to start, and then takes
# the "before" CPU snapshot, the last thing before the window.
sched_trace="$TRACE_DIR/fb-sched-$PREFIX.perfetto-trace"
rm -f "$sched_trace"
SCHED_DURATION_MS="$SCHED_MS"
sched_config | perfetto --background --txt -c - -o "$sched_trace" > "$D/$PREFIX-sched-start.txt" 2>&1
code=$?
echo "sched_start_exit=$code sched_start_output_bytes=$(bytes "$D/$PREFIX-sched-start.txt")"
sleep 1
snapshot_cpu before
