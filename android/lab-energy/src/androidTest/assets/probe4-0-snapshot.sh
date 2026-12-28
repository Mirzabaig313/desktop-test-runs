# CPU readings before and after a window. snapshot_cpu WHEN writes $D/$PREFIX-cpu-WHEN.txt, in
# sections that scripts/lab-energy-cpu.ts reads. Thread names go to the file only.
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
