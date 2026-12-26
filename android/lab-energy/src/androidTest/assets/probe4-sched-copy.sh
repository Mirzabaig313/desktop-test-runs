# Probe 4, one arm, the last script after the window (probe3-after-window.sh has waited for every
# perfetto process to end): copies the scheduling trace out and removes it from the trace folder.
sched_trace="$TRACE_DIR/fb-sched-$PREFIX.perfetto-trace"
cp "$sched_trace" "$D/$PREFIX-sched.perfetto-trace" 2> "$D/$PREFIX-sched-cp-output.txt"
code=$?
echo "sched_cp_exit=$code"
echo "sched_trace_bytes=$(bytes "$D/$PREFIX-sched.perfetto-trace")"
rm -f "$sched_trace"
