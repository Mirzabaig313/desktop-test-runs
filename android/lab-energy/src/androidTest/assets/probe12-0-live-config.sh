# Perfetto config of one round: scheduling, new tasks, binder transactions and `aidl` slices. A
# trace per round, as 20 rounds would pass the 64 MB cap. The test process is in `atrace_apps` so
# that its `fb_tap_*` markers are recorded. `flush_period_ms` as in probe 10.
live_config() {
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
      ftrace_events: "binder/binder_transaction"
      atrace_categories: "aidl"
      atrace_apps: "dev.framebind.lab.energy"
      compact_sched {
        enabled: false
      }
      buffer_size_kb: 16384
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
flush_period_ms: 1000
max_file_size_bytes: 67108864
duration_ms: ${LIVE_DURATION_MS:-30000}
CONFIG
}
