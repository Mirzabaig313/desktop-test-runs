# Probe 2 and 3: where the trace and the config file live, and the Perfetto config. The text
# config asks for the `android.power` data source with per-rail measurements, for
# $RAILS_DURATION_MS (default 10 s). The field names are those of Perfetto's AndroidPowerConfig
# (checked against its trace-config reference).
TRACE_DIR="${FRAMEBIND_TRACE_DIR:-/data/misc/perfetto-traces}"
CONFIG_DIR="${FRAMEBIND_CONFIG_DIR:-/data/local/tmp}"

rails_config() {
  cat <<CONFIG
buffers {
  size_kb: 4096
  fill_policy: DISCARD
}
data_sources {
  config {
    name: "android.power"
    android_power_config {
      battery_poll_ms: 1000
      collect_power_rails: true
    }
  }
}
duration_ms: ${RAILS_DURATION_MS:-10000}
CONFIG
}
