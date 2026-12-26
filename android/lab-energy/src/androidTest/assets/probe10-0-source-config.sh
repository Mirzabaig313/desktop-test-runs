# Probe 10: the Perfetto config of the source probe, for $SOURCE_DURATION_MS. It asks for the three
# sources the Live Updates measure needs and the repository had not used before:
#  1. `android.input.inputevent` (buffer 0). Its default mode uses rules and traces nothing when
#     there is none, so one rule with no matcher is given: it matches every event, at the redacted
#     level (no coordinates, no key codes: the measure needs the time only). Perfetto's own note on
#     this source says input traces can only be taken on debuggable builds; the probe records whether
#     that holds on the Test Lab Pixel's user build.
#  2. the ftrace event `binder/binder_transaction` (buffer 1).
#  3. the atrace category `aidl` (buffer 1), with both apps named in `atrace_apps` so that a missing
#     slice from the app is not the config's fault. The slices are `print` events of ftrace.
#     `task/task_newtask` is in the same ftrace config: the gallery's plugin thread is made at the
#     Start tap, inside the trace, so the process list taken at the start cannot say whose it is;
#     the thread-creation events can.
# The input section is left out when WITH_INPUT is not 1: a `perfetto --txt` that refuses its
# fields (an older Perfetto) would otherwise lose binder and aidl with it, so the start script
# tries again without the section.
# The process list (buffer 2) is taken once at the start: the apps are running by then, and it is
# how the reader tells the app's process and system_server from the others. Each source has its own
# buffer, so the volume of binder events cannot push the input events out. The events are written
# into the file as they come (`write_into_file`), capped at 64 MB. `flush_period_ms` asks every
# source to commit its data each second: the arm ends the trace with SIGINT, and on the Test Lab
# Pixel of 2026-12-06 nothing flushed the sources before the end, so the process list (one packet
# larger than a chunk, written at the start) stayed in its source's last chunk and never reached
# the file (the trace's own stats: 64 KB written to buffer 2, none read). Buffer 0 had nothing
# written, which input events left in an unflushed chunk would also show. The field names are
# those of Perfetto's DataSourceConfig, AndroidInputEventConfig, FtraceConfig, ProcessStatsConfig
# and TraceConfig (checked against its protos on 2026-12-05; `flush_period_ms` on 2026-12-06).
input_section() {
  cat <<CONFIG
data_sources {
  config {
    name: "android.input.inputevent"
    target_buffer: 0
    android_input_event_config {
      mode: TRACE_MODE_USE_RULES
      rules {
        trace_level: TRACE_LEVEL_REDACTED
      }
      trace_dispatcher_input_events: true
    }
  }
}
CONFIG
}

source_config() {
  cat <<CONFIG
buffers {
  size_kb: 4096
  fill_policy: DISCARD
}
buffers {
  size_kb: 32768
  fill_policy: DISCARD
}
buffers {
  size_kb: 2048
  fill_policy: DISCARD
}
CONFIG
  [ "${WITH_INPUT:-1}" != 1 ] || input_section
  cat <<CONFIG
data_sources {
  config {
    name: "linux.ftrace"
    target_buffer: 1
    ftrace_config {
      ftrace_events: "binder/binder_transaction"
      ftrace_events: "task/task_newtask"
      atrace_categories: "aidl"
      atrace_apps: "dev.framebind.gallery"
      atrace_apps: "dev.framebind.composetwin"
      buffer_size_kb: 8192
    }
  }
}
data_sources {
  config {
    name: "linux.process_stats"
    target_buffer: 2
    process_stats_config {
      scan_all_processes_on_start: true
    }
  }
}
write_into_file: true
file_write_period_ms: 1000
flush_period_ms: 1000
max_file_size_bytes: 67108864
duration_ms: ${SOURCE_DURATION_MS:-10000}
CONFIG
}
