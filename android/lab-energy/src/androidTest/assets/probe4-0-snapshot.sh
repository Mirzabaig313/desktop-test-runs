# Probe 4: the raw CPU readings, taken just before and just after a measured window. The caller
# sets PREFIX and PKG. snapshot_cpu WHEN (before or after) writes $D/$PREFIX-cpu-WHEN.txt, in
# sections that scripts/lab-energy-cpu.ts reads:
#   ## uptime            /proc/uptime (the clock of the readings)
#   ## stat              the per-CPU lines of /proc/stat (clock ticks of 10 ms)
#   ## policy <name> related=<cpus>   the time in each frequency of a cpufreq policy (a core cluster)
#   ## proc <name> <pid> /proc/<pid>/task/*/stat of the app, surfaceflinger and system_server
# Thread names are written to the file only. The stdout lines hold sizes and counts.
PROC_DIR="${FRAMEBIND_PROC_DIR:-/proc}"
CPUFREQ_DIR="${FRAMEBIND_CPUFREQ_DIR:-/sys/devices/system/cpu/cpufreq}"

snapshot_cpu() {
  file="$D/$PREFIX-cpu-$1.txt"
  {
    echo "## uptime"
    cat "$PROC_DIR/uptime"
    echo "## stat"
    grep '^cpu' "$PROC_DIR/stat"
    for policy in "$CPUFREQ_DIR"/policy*; do
      echo "## policy ${policy##*/} related=$(cat "$policy/related_cpus")"
      cat "$policy/stats/time_in_state"
    done
    for name in "$PKG" surfaceflinger system_server; do
      for pid in $(pidof "$name"); do
        echo "## proc $name $pid"
        cat "$PROC_DIR/$pid"/task/*/stat
      done
    done
  } > "$file" 2>&1
  echo "cpu_$1_bytes=$(bytes "$file") cpu_$1_processes=$(matches '^## proc' "$file") cpu_$1_policies=$(matches '^## policy' "$file")"
  echo "cpu_$1_stat_lines=$(matches '^cpu[0-9]' "$file") cpu_$1_denied=$(matches 'denied|permission|No such' "$file")"
}
