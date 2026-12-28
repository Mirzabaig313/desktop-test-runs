# Copies out the thread-history trace.
trace="$TRACE_DIR/fb-task-$PREFIX.perfetto-trace"
cp "$trace" "$D/$PREFIX-task.perfetto-trace" 2> "$D/$PREFIX-task-cp-output.txt"
code=$?
echo "task_cp_exit=$code"
echo "task_trace_bytes=$(bytes "$D/$PREFIX-task.perfetto-trace")"
rm -f "$trace"
