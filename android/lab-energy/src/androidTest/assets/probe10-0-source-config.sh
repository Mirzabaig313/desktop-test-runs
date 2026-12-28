# Perfetto config of the source probe, for $SOURCE_DURATION_MS: input events, binder transactions
# and the `aidl` atrace category.
# - The input source traces nothing without a rule, so one rule matches every event, without
# coordinates or key codes. The section is left out unless WITH_INPUT is 1: an older Perfetto
# refuses its fields.
# - `task_newtask` places threads made during the trace.
# - Each source has its own buffer, so binder events cannot push out input events.
# - `flush_period_ms` is needed: without it the process list never reaches the file when SIGINT ends
# the trace.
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
