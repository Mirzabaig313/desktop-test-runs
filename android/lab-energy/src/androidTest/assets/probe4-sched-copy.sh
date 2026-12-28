# Copies out the scheduling trace, after every perfetto process has ended.
sched_trace="$TRACE_DIR/fb-sched-$PREFIX.perfetto-trace"
cp "$sched_trace" "$D/$PREFIX-sched.perfetto-trace" 2> "$D/$PREFIX-sched-cp-output.txt"
code=$?
echo "sched_cp_exit=$code"
echo "sched_trace_bytes=$(bytes "$D/$PREFIX-sched.perfetto-trace")"
rm -f "$sched_trace"
