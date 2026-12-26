# Probe 7, one arm, the last script after the window (every perfetto process has ended): copies the
# thread-history trace to the output folder and removes it from the trace folder.
trace="$TRACE_DIR/fb-task-$PREFIX.perfetto-trace"
cp "$trace" "$D/$PREFIX-task.perfetto-trace" 2> "$D/$PREFIX-task-cp-output.txt"
code=$?
echo "task_cp_exit=$code"
echo "task_trace_bytes=$(bytes "$D/$PREFIX-task.perfetto-trace")"
rm -f "$trace"
