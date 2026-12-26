# Probe 4: the Perfetto config of the scheduling trace, for $SCHED_DURATION_MS (default 10 s).
# The kernel events are sched_switch, cpu_frequency and cpu_idle with compact_sched off, so each
# switch is a plain event. They go to buffer 0, a ring buffer of 16 MB that keeps the last part of
# the window; the process list (thread names and the process of each thread) goes to buffer 1, so a
# wrap of the ring cannot overwrite it. The field names are those of Perfetto's FtraceConfig,
# ProcessStatsConfig and TraceConfig (checked against its trace-config reference).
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
