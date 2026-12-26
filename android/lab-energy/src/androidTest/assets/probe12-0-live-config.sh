# Probe 12: the Perfetto config of one round's trace, for $LIVE_DURATION_MS. One Start tap and one
# Advance tap fit in about 8 seconds, so each round has a trace of its own: the scheduling events
# of 20 rounds in one file would pass the 64 MB cap, and one lost trace costs one round.
# The measure's four readings need, on the Test Lab Pixel's user build (probe 10's answer):
#  - `sched/sched_switch`, with compact_sched off so each switch is a plain event the reader
#    (lab-energy-cpu.ts) reads, for the CPU time of the app's threads;
#  - `task/task_newtask`, for threads the app makes inside the trace, which the process list taken
#    at the start cannot place;
#  - `binder/binder_transaction`, for the replies that tie a notification service call to the app;
#  - the atrace category `aidl`, for system_server's `INotificationManager` server slices, with
#    the test's own process in `atrace_apps`: the markers the test writes with android.os.Trace
#    (`fb_tap_start`, `fb_tap_advance`) are slices of its process, and an app slice reaches the
#    trace only when its process is named there. The test APK is debuggable. Whether the markers
#    reach the trace is not known before the first run; the reader reports a missing marker as
#    missing.
# The process list (buffer 1) is taken once at the start, as probe 10 does: both apps and
# system_server are running by then. `flush_period_ms` asks every source to commit its data each
# second, as in probe 10 (without it the process list never reached the file). The input source is
# not asked for: it wrote nothing on this phone in probe 10.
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
