# Stops the thread-history trace: SIGINT, so that it writes what it holds, then SIGTERM.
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
