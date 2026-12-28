# Starts the source trace before the first tap. The trace and pid file have probe 7's names, so
# probe 7's stop and copy scripts work. If it does not start with the input source, it starts again
# without it.
trace="$TRACE_DIR/fb-task-$PREFIX.perfetto-trace"
start_session() { # start_session <1 with the input section | 0 without>
  rm -f "$trace"
  WITH_INPUT="$1"
  source_config | perfetto --background --txt -c - -o "$trace" > "$D/$PREFIX-task-start.txt" 2>&1
}
SOURCE_DURATION_MS="$SOURCE_MS"
attempts=1
with_input=1
start_session 1
code=$?
if [ "$code" -ne 0 ]; then
  cp "$D/$PREFIX-task-start.txt" "$D/$PREFIX-task-start-first.txt"
  attempts=2
  with_input=0
  start_session 0
  code=$?
fi
head -n 1 "$D/$PREFIX-task-start.txt" | tr -dc '0-9' > "$D/$PREFIX-task-pid.txt"
echo "source_start_exit=$code source_start_output_bytes=$(bytes "$D/$PREFIX-task-start.txt")"
echo "source_start_attempts=$attempts"
echo "source_input_section=$with_input"
echo "source_pid_found=$([ -s "$D/$PREFIX-task-pid.txt" ] && echo 1 || echo 0)"
sleep 1
pidof "$PKG" > "$D/$PREFIX-app-pid.txt" 2> /dev/null
echo "app_pid_found=$([ -s "$D/$PREFIX-app-pid.txt" ] && echo 1 || echo 0)"
