# Perfetto config of the thread history: creations, renames and scheduling. It starts before the
# gallery's process, and writes to the file as it goes, so the start is never overwritten.
task_config() {
  cat <<CONFIG
buffers {
  size_kb: 32768
  fill_policy: DISCARD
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
      ftrace_events: "task/task_newtask"
      ftrace_events: "task/task_rename"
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
write_into_file: true
file_write_period_ms: 1000
max_file_size_bytes: 67108864
duration_ms: ${TASK_DURATION_MS:-10000}
CONFIG
}
