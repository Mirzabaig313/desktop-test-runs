# Probe 10, one arm, after the app's page is open and before the first tap: starts the source trace
# in the background the way probe 7 starts its thread-history trace (config on stdin, perfetto's own
# output, which holds its pid, in a file on /sdcard). The caller sets PREFIX, PKG and SOURCE_MS (a
# bound; the arm stops the trace when its taps are done). The trace and the pid file carry probe
# 7's names (`fb-task-$PREFIX.perfetto-trace`, `$PREFIX-task-pid.txt`), so probe7-task-stop.sh and
# probe7-task-copy.sh end it and copy it out, and the copy is `$PREFIX-task.perfetto-trace`.
# One Perfetto session holds the three sources. When it does not start with the input source's
# section in the config, it is started again without that section, so a refused input config costs
# the input source only; the first attempt's output is kept in `$PREFIX-task-start-first.txt`.
# Waits a second for ftrace to start, then records the app's process id.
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
