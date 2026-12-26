# Probe 7: the Perfetto config of the thread-history trace, for $TASK_DURATION_MS. It starts
# before the gallery's process does, so the creation and every rename of its threads are in it:
# `task/task_newtask` (the new thread's name, and as the event's own pid the thread that made it),
# `task/task_rename` (old and new name) and `sched/sched_switch` (CPU time per thread). The events
# are written into the file as they come (`write_into_file`), not kept in a ring, so the start of the
# trace cannot be overwritten; the file is capped at 64 MB. The process list of buffer 1 holds the
# processes that run when the trace starts. The field names are those of Perfetto's FtraceConfig,
# ProcessStatsConfig and TraceConfig (checked against its trace-config reference).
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
