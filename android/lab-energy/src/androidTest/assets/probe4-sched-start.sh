# Starts the scheduling trace, then takes the "before" snapshot, the last thing before the window.
sched_trace="$TRACE_DIR/fb-sched-$PREFIX.perfetto-trace"
rm -f "$sched_trace"
SCHED_DURATION_MS="$SCHED_MS"
sched_config | perfetto --background --txt -c - -o "$sched_trace" > "$D/$PREFIX-sched-start.txt" 2>&1
code=$?
echo "sched_start_exit=$code sched_start_output_bytes=$(bytes "$D/$PREFIX-sched-start.txt")"
sleep 1
snapshot_cpu before
