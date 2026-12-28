# Starts the thread-history trace before the apps are stopped, and keeps its pid.
trace="$TRACE_DIR/fb-task-$PREFIX.perfetto-trace"
rm -f "$trace"
TASK_DURATION_MS="$TASK_MS"
task_config | perfetto --background --txt -c - -o "$trace" > "$D/$PREFIX-task-start.txt" 2>&1
code=$?
head -n 1 "$D/$PREFIX-task-start.txt" | tr -dc '0-9' > "$D/$PREFIX-task-pid.txt"
echo "task_start_exit=$code task_start_output_bytes=$(bytes "$D/$PREFIX-task-start.txt")"
echo "task_pid_found=$([ -s "$D/$PREFIX-task-pid.txt" ] && echo 1 || echo 0)"
sleep 1
