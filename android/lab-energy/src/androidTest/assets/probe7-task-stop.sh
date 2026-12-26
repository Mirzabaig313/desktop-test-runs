# Probe 7, one arm, right after the window's CPU snapshot: stops the thread-history trace instead
# of waiting for its long duration. SIGINT first (perfetto stops tracing and writes what it holds);
# when the process is still there after 2 s, SIGTERM, and up to 3 s more. The trace is written into
# its file as it runs, so a stop that is cut short loses only the last second. Without a pid the
# trace ends by its duration.
pid="$(tr -dc '0-9' 2> /dev/null < "$D/$PREFIX-task-pid.txt")"
running() { [ -n "$pid" ] && kill -0 "$pid" 2> /dev/null; }
wait_for_exit() { # wait_for_exit SECONDS
  waited=0
  while running && [ "$waited" -lt "$1" ]; do
    sleep 1
    waited=$((waited + 1))
  done
}
term_sent=0
if [ -n "$pid" ]; then
  kill -2 "$pid" 2> /dev/null
  echo "task_kill_exit=$?"
  wait_for_exit 2
  if running; then
    kill -15 "$pid" 2> /dev/null
    term_sent=1
    wait_for_exit 3
  fi
fi
echo "task_term_sent=$term_sent task_still_running=$(running && echo 1 || echo 0)"
