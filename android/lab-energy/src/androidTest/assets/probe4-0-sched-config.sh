# Perfetto config of the scheduling trace. The events go to a ring buffer and the process list to
# its own buffer, so a wrap cannot overwrite it.
sched_config() {
  cat <<CONFIG
buffers {
  size_kb: 16384
  fill_policy: RING_BUFFER
}
buffers {
  size_kb: 2048
  fill_policy: DISCARD
}
data_sources {
  config {
    name: "linux.ftrace"
    target_buffer: 0
    ftrace_config {
      ftrace_events: "sched/sched_switch"
      ftrace_events: "power/cpu_frequency"
      ftrace_events: "power/cpu_idle"
      compact_sched {
        enabled: false
      }
      buffer_size_kb: 8192
    }
  }
}
data_sources {
  config {
    name: "linux.process_stats"
    target_buffer: 1
    process_stats_config {
      scan_all_processes_on_start: true
    }
  }
}
duration_ms: ${SCHED_DURATION_MS:-10000}
CONFIG
}
